//! Transport-independent AI Chat protocol for the Rust migration.
use serde::{Deserialize, Serialize};
use crate::{ai_approval::ExecutionScope, ai_result_analysis::AnalysisSelection};

const MAX_FRAME: usize = 64 * 1024;
const MAX_PROMPT: usize = 32 * 1024;
const MAX_OUTPUT: usize = 1024 * 1024;

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ChatRequest {
    Chat { conv_id: String, content: String, #[serde(default)] expected: Option<ChatExpectation> },
    PreviewTool { mode: String, conv_id: String, content: String,
        #[serde(default)] target: Option<crate::ai_target::TargetSpec>,
        #[serde(default)] scope: ExecutionScope },
    ToolDecision { approval_id: String, approved: bool, #[serde(default)] scope: ExecutionScope },
    AnalyzeResult { selection: AnalysisSelection },
    Stop,
    DeleteConv { conv_id: String },
    SwitchMode { mode: String },
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChatExpectation {
    pub provider: String,
    pub model: String,
    pub revision: String,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ChatEvent {
    Start { conv_id: String },
    ToolPreviewStart { mode: String, conv_id: String, provider: String, model: String },
    ToolPreview { mode: String, conv_id: String, command: String },
    ToolPreviewText { mode: String, conv_id: String, content: String },
    ToolApproval { approval_id: String, mode: String, conv_id: String, terminal_id: String,
        target: crate::ai_target::TargetSpec, tool: &'static str, command: String, expires_in_seconds: u64,
        scope: ExecutionScope, execution_available: bool,
        #[serde(skip_serializing_if = "Option::is_none")] execution_cwd: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")] execution_notice: Option<&'static str> },
    ToolApprovalResult { approval_id: String, status: &'static str },
    ToolExecutionOutput { approval_id: String, stream: &'static str, encoding: &'static str, data: String },
    ToolExecutionResult { approval_id: String, status: &'static str, exit_code: Option<i32>,
        #[serde(skip_serializing_if = "Option::is_none")] message: Option<&'static str> },
    ToolAnalysisStart { approval_id: String, provider: String, model: String },
    ToolAnalysisResult { approval_id: String, status: &'static str,
        #[serde(skip_serializing_if = "Option::is_none")] content: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")] message: Option<&'static str> },
    Token { content: String },
    Thinking { content: String },
    End { content: String },
    ConversationTitle { conv_id: String, title: String },
    Stopped,
    Error { message: &'static str },
    ModeChanged { mode: &'static str },
    ModelChanged { model: String },
    Usage { conv_id: String, input_tokens: u64, output_tokens: u64 },
}

pub(crate) fn valid_conversation_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128 &&
        id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

pub fn parse_request(frame: &str) -> Result<ChatRequest, &'static str> {
    if frame.len() > MAX_FRAME {
        return Err("Chat frame too large");
    }
    let request: ChatRequest = serde_json::from_str(frame).map_err(|_| "Invalid or unsupported chat request")?;
    if let ChatRequest::Chat { conv_id, .. } | ChatRequest::PreviewTool { conv_id, .. } | ChatRequest::DeleteConv { conv_id } = &request {
        if !valid_conversation_id(conv_id) {
            return Err("Invalid conversation ID");
        }
    }
    match &request {
        ChatRequest::Chat { content, .. } | ChatRequest::PreviewTool { content, .. } => {
            if content.trim().is_empty() || content.len() > MAX_PROMPT {
                return Err("Invalid chat content length");
            }
        }
        // Craft and Ask must not silently execute or pretend to support tools.
        ChatRequest::SwitchMode { mode } if mode != "chat" => {
            return Err("Only text chat is available");
        }
        _ => {}
    }
    if let ChatRequest::Chat { expected: Some(expected), .. } = &request {
        if !matches!(expected.provider.as_str(), "openai" | "ollama" | "anthropic") ||
            expected.model.is_empty() || expected.model.len() > 160 ||
            expected.model.chars().any(char::is_control) ||
            expected.revision.is_empty() || expected.revision.len() > 128 ||
            expected.revision.chars().any(char::is_control) {
            return Err("Invalid shared Chat destination");
        }
    }
    if let ChatRequest::PreviewTool { mode, target, scope, .. } = &request {
        if !matches!(mode.as_str(), "craft" | "ask") { return Err("Invalid tool preview mode"); }
        if *scope == ExecutionScope::IndependentLocal &&
            !matches!(target, Some(crate::ai_target::TargetSpec::Local { .. })) {
            return Err("Independent local scope requires an existing local target");
        }
        if *scope == ExecutionScope::IndependentSsh &&
            !matches!(target, Some(crate::ai_target::TargetSpec::Ssh { .. })) {
            return Err("Independent SSH scope requires an existing SSH target");
        }
    }
    match &request {
        ChatRequest::PreviewTool { target: Some(target), .. } => target.validate()?,
        ChatRequest::AnalyzeResult { selection } => { selection.validate()?; }
        ChatRequest::ToolDecision { approval_id, .. } => {
            let id = uuid::Uuid::parse_str(approval_id).map_err(|_| "Invalid approval ID")?;
            if id.is_nil() || id.to_string() != *approval_id { return Err("Invalid approval ID"); }
        }
        _ => {}
    }
    Ok(request)
}

#[derive(Default)]
pub struct ChatStream {
    active: Option<ActiveStream>,
}

struct ActiveStream {
    generation: uuid::Uuid,
    text: String,
    bytes: usize,
}

impl ChatStream {
    pub fn begin(&mut self, conv_id: String) -> Result<(uuid::Uuid, ChatEvent), &'static str> {
        if self.active.is_some() {
            return Err("A chat generation is already running");
        }
        let generation = uuid::Uuid::new_v4();
        self.active = Some(ActiveStream { generation, text: String::new(), bytes: 0 });
        Ok((generation, ChatEvent::Start { conv_id }))
    }

    /// A worker from a cancelled request cannot emit events into its successor.
    /// Count both reasoning and text against one bounded output budget.
    pub fn delta(&mut self, generation: uuid::Uuid, content: String, thinking: bool)
        -> Option<ChatEvent> {
        let active = self.active.as_mut()?;
        if active.generation != generation || content.is_empty() {
            return None;
        }
        if content.len() > MAX_OUTPUT.saturating_sub(active.bytes) {
            self.active = None;
            return Some(ChatEvent::Error { message: "Chat output limit exceeded" });
        }
        active.bytes += content.len();
        if thinking {
            Some(ChatEvent::Thinking { content })
        } else {
            active.text.push_str(&content);
            Some(ChatEvent::Token { content })
        }
    }

    pub fn finish(&mut self, generation: uuid::Uuid) -> Option<ChatEvent> {
        if self.active.as_ref()?.generation != generation {
            return None;
        }
        self.active.take().map(|active| ChatEvent::End { content: active.text })
    }

    pub fn fail(&mut self, generation: uuid::Uuid) -> Option<ChatEvent> {
        if self.active.as_ref()?.generation != generation {
            return None;
        }
        self.active = None;
        Some(ChatEvent::Error { message: "Model generation failed" })
    }

    pub fn stop(&mut self) -> Option<ChatEvent> {
        self.active.take().map(|_| ChatEvent::Stopped)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn analysis_request_requires_explicit_selected_ranges() {
        let mut request = json!({"type":"analyze_result","selection":{
            "approval_id":uuid::Uuid::new_v4().to_string(),"question":"why?",
            "stdout":null,"stderr":{"start":0,"end":3},"consent":true}});
        assert!(matches!(parse_request(&request.to_string()), Ok(ChatRequest::AnalyzeResult { .. })));
        request["selection"]["consent"] = json!(false);
        assert!(parse_request(&request.to_string()).is_err());
        request["selection"]["consent"] = json!(true);
        request["selection"]["provider"] = json!("different");
        assert!(parse_request(&request.to_string()).is_err());
    }

    #[test]
    fn frontend_wire_contract() {
        assert_eq!(parse_request(r#"{"type":"chat","conv_id":"123","content":"你好"}"#),
            Ok(ChatRequest::Chat { conv_id: "123".into(), content: "你好".into(), expected: None }));
        assert_eq!(parse_request(r#"{"type":"stop"}"#), Ok(ChatRequest::Stop));
        assert_eq!(parse_request(r#"{"type":"delete_conv","conv_id":"123"}"#), Ok(ChatRequest::DeleteConv { conv_id: "123".into() }));
        assert!(parse_request(r#"{"type":"delete_conv","conv_id":"../x"}"#).is_err());
        assert_eq!(serde_json::to_value(ChatEvent::Start { conv_id: "123".into() }).unwrap(),
            json!({"type":"start","conv_id":"123"}));
        assert_eq!(serde_json::to_value(ChatEvent::End { content: "你好".into() }).unwrap(),
            json!({"type":"end","content":"你好"}));
    }

    #[test]
    fn shared_chat_requires_valid_destination_and_rejects_extra_authority() {
        let mut frame = json!({"type":"chat","conv_id":"abc","content":"diagnose",
            "expected":{"provider":"openai","model":"local","revision":"fixture:1"}});
        assert!(matches!(parse_request(&frame.to_string()), Ok(ChatRequest::Chat { expected:Some(_), .. })));
        frame["expected"]["provider"] = json!("codex");
        assert!(parse_request(&frame.to_string()).is_err());
        frame["expected"]["provider"] = json!("openai");
        frame["expected"]["model"] = json!("");
        assert!(parse_request(&frame.to_string()).is_err());
        frame["expected"]["model"] = json!("local");
        frame["expected"]["terminal_id"] = json!("other");
        assert!(parse_request(&frame.to_string()).is_err());
    }

    #[test]
    fn preview_is_explicit_and_cannot_select_target_or_approve() {
        assert!(matches!(parse_request(r#"{"type":"preview_tool","mode":"ask","conv_id":"1","content":"pwd?"}"#),
            Ok(ChatRequest::PreviewTool { .. })));
        for frame in [
            r#"{"type":"preview_tool","mode":"chat","conv_id":"1","content":"pwd?"}"#,
            r#"{"type":"preview_tool","mode":"ask","conv_id":"../1","content":"pwd?"}"#,
            r#"{"type":"preview_tool","mode":"craft","conv_id":"1","content":"pwd?","terminal_id":"other"}"#,
            r#"{"type":"preview_tool","mode":"craft","conv_id":"1","content":"pwd?","approved":true}"#,
            r#"{"type":"preview_tool","mode":"ask","conv_id":"1","content":"pwd?","provider":"other"}"#,
        ] { assert!(parse_request(frame).is_err()); }
    }

    #[test]
    fn execution_scope_is_explicit_and_matches_target_kind() {
        assert!(matches!(parse_request(r#"{"type":"preview_tool","mode":"ask","conv_id":"1","content":"pwd?"}"#),
            Ok(ChatRequest::PreviewTool { scope: ExecutionScope::PreviewOnly, .. })));
        assert!(matches!(parse_request(r#"{"type":"preview_tool","mode":"craft","conv_id":"1","content":"pwd?","target":{"type":"local","session_id":"a"},"scope":"independent_local"}"#),
            Ok(ChatRequest::PreviewTool { scope: ExecutionScope::IndependentLocal, .. })));
        assert!(matches!(parse_request(r#"{"type":"preview_tool","mode":"ask","conv_id":"1","content":"pwd?","target":{"type":"ssh","session_id":"a","connection_id":"b"},"scope":"independent_ssh"}"#),
            Ok(ChatRequest::PreviewTool { scope: ExecutionScope::IndependentSsh, .. })));
        for frame in [
            r#"{"type":"preview_tool","mode":"ask","conv_id":"1","content":"pwd?","scope":"independent_ssh"}"#,
            r#"{"type":"preview_tool","mode":"ask","conv_id":"1","content":"pwd?","target":{"type":"local","session_id":"a"},"scope":"independent_ssh"}"#,
            r#"{"type":"preview_tool","mode":"ask","conv_id":"1","content":"pwd?","scope":"independent_local"}"#,
            r#"{"type":"preview_tool","mode":"ask","conv_id":"1","content":"pwd?","target":{"type":"ssh","session_id":"a","connection_id":"b"},"scope":"independent_local"}"#,
            r#"{"type":"preview_tool","mode":"ask","conv_id":"1","content":"pwd?","scope":"interactive_pty"}"#,
            r#"{"type":"preview_tool","mode":"ask","conv_id":"1","content":"pwd?","cwd":"/"}"#,
        ] { assert!(parse_request(frame).is_err(), "{frame}"); }
        let id = uuid::Uuid::new_v4().to_string();
        for (scope, expected) in [(None, ExecutionScope::PreviewOnly),
            (Some("independent_local"), ExecutionScope::IndependentLocal),
            (Some("independent_ssh"), ExecutionScope::IndependentSsh)] {
            let mut frame = json!({"type":"tool_decision","approval_id":id,"approved":true});
            if let Some(scope) = scope { frame["scope"] = json!(scope); }
            assert!(matches!(parse_request(&frame.to_string()),
                Ok(ChatRequest::ToolDecision { scope, .. }) if scope == expected));
        }
    }

    #[test]
    fn rejects_invalid_or_unimplemented_requests() {
        for frame in [
            r#"{"type":"chat","conv_id":"../x","content":"hi"}"#,
            r#"{"type":"chat","conv_id":"1","content":" "}"#,
            r#"{"type":"chat","conv_id":"1","content":"hi","provider":"other"}"#,
            r#"{"type":"switch_mode","mode":"craft"}"#,
            r#"{"type":"switch_mode","mode":"ask"}"#,
            r#"{"type":"tool_decision","approved":true}"#,
            r#"{"type":"switch_model","model":"other"}"#,
            "[]",
        ] {
            assert!(parse_request(frame).is_err(), "{frame}");
        }
        assert!(parse_request(&" ".repeat(MAX_FRAME + 1)).is_err());
        assert!(parse_request(&json!({"type":"chat","conv_id":"1","content":"x".repeat(MAX_PROMPT+1)}).to_string()).is_err());
        assert!(parse_request(r#"{"type":"switch_mode","mode":"chat"}"#).is_ok());
    }

    #[test]
    fn stopped_generation_cannot_contaminate_next() {
        let mut stream = ChatStream::default();
        let (old, _) = stream.begin("1".into()).unwrap();
        assert!(stream.begin("2".into()).is_err());
        assert_eq!(stream.stop(), Some(ChatEvent::Stopped));
        assert_eq!(stream.stop(), None);
        let (new, _) = stream.begin("2".into()).unwrap();
        assert_eq!(stream.delta(old, "stale".into(), false), None);
        assert_eq!(stream.finish(old), None);
        assert_eq!(stream.fail(old), None);
        assert_eq!(stream.delta(new, "think".into(), true), Some(ChatEvent::Thinking { content: "think".into() }));
        assert_eq!(stream.delta(new, "你好".into(), false), Some(ChatEvent::Token { content: "你好".into() }));
        assert_eq!(stream.finish(new), Some(ChatEvent::End { content: "你好".into() }));
        assert_eq!(stream.finish(new), None);
    }

    #[test]
    fn bounded_output_and_terminal_errors() {
        let mut stream = ChatStream::default();
        let (id, _) = stream.begin("1".into()).unwrap();
        assert!(stream.delta(id, "x".repeat(MAX_OUTPUT), true).is_some());
        assert_eq!(stream.delta(id, "x".into(), false),
            Some(ChatEvent::Error { message: "Chat output limit exceeded" }));
        assert_eq!(stream.finish(id), None);
        let (id, _) = stream.begin("2".into()).unwrap();
        assert_eq!(stream.fail(id), Some(ChatEvent::Error { message: "Model generation failed" }));
        assert_eq!(stream.stop(), None);
    }
}
