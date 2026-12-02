//! Explicit, non-streamed tool proposal round. No tool execution or approval.
//! Keep text Chat on its original strict text-only streaming path.
use crate::ai_approval::CommandProposal;
use serde::Deserialize;
use serde_json::{json, Value};

pub(crate) const MAX_TOOL_RESPONSE: usize = 64 * 1024;
const MAX_ARGUMENTS: usize = 8192;

pub enum ToolReply {
    Text(String),
    Proposal(CommandProposal),
}

pub(crate) fn terminal_schema() -> Value {
    json!({
        "type":"function",
        "function":{
            "name":"terminal_exec",
            "description":"Propose one shell command for the terminal selected by the user. Requires explicit human approval. Never executes the command.",
            "parameters":{
                "type":"object",
                "properties":{"command":{"type":"string","description":"A single-line shell command"}},
                "required":["command"],
                "additionalProperties":false
            }
        }
    })
}

#[derive(Deserialize)]
struct Response {
    choices: Vec<Choice>,
    error: Option<Value>,
}
#[derive(Deserialize)]
struct Choice {
    index: usize,
    finish_reason: String,
    message: Message,
}
#[derive(Deserialize)]
struct Message {
    role: String,
    content: Option<String>,
    tool_calls: Option<Vec<ToolCall>>,
    function_call: Option<Value>,
    refusal: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ToolCall {
    id: String,
    #[serde(rename="type")]
    kind: String,
    function: Function,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Function {
    name: String,
    arguments: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Arguments { command: String }

pub(crate) fn parse_openai_reply(body: &[u8]) -> Result<ToolReply, &'static str> {
    if body.len() > MAX_TOOL_RESPONSE { return Err("Tool response too large"); }
    let response: Response = serde_json::from_slice(body).map_err(|_| "Invalid tool response")?;
    if response.error.is_some() || response.choices.len() != 1 { return Err("Invalid tool response"); }
    let choice = response.choices.into_iter().next().ok_or("Invalid tool response")?;
    let message = choice.message;
    if choice.index != 0 || message.role != "assistant" || message.function_call.is_some() ||
        message.refusal.is_some_and(|s| !s.trim().is_empty()) {
        return Err("Invalid tool response");
    }
    let calls = message.tool_calls.unwrap_or_default();
    match choice.finish_reason.as_str() {
        "stop" if calls.is_empty() => {
            let text = message.content.filter(|s| !s.trim().is_empty()).ok_or("Empty model reply")?;
            Ok(ToolReply::Text(text))
        }
        "tool_calls" if calls.len() == 1 => {
            let call = calls.into_iter().next().ok_or("Invalid tool response")?;
            if call.kind != "function" || call.function.name != "terminal_exec" ||
                call.id.is_empty() || call.id.len() > 128 ||
                !call.id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) ||
                call.function.arguments.len() > MAX_ARGUMENTS ||
                message.content.is_some_and(|s| !s.trim().is_empty())
            { return Err("Invalid terminal tool call"); }
            let args: Arguments = serde_json::from_str(&call.function.arguments)
                .map_err(|_| "Invalid terminal tool arguments")?;
            let encoded = json!({"tool":"terminal_exec","command":args.command}).to_string();
            // Only the canonical proposal crosses the approval boundary.
            // Provider call IDs do not become approval IDs or authority.
            Ok(ToolReply::Proposal(CommandProposal::parse(&encoded)?))
        }
        _ => Err("Unsupported or incomplete tool response"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn response(args: &str) -> Value {
        json!({"choices":[{"index":0,"finish_reason":"tool_calls","message":{
            "role":"assistant","content":null,"tool_calls":[{"id":"call_fixture","type":"function",
                "function":{"name":"terminal_exec","arguments":args}}]
        }}]})
    }
    fn parse(value: &Value) -> Result<ToolReply, &'static str> {
        parse_openai_reply(value.to_string().as_bytes())
    }

    #[test]
    fn accepts_one_complete_proposal_or_text() {
        match parse(&response(r#"{"command":"printf hello"}"#)).unwrap() {
            ToolReply::Proposal(p) => assert_eq!(p.command(), "printf hello"),
            ToolReply::Text(_) => panic!("Expected proposal"),
        }
        match parse(&json!({"choices":[{"index":0,"finish_reason":"stop",
            "message":{"role":"assistant","content":"No command needed."}}]})).unwrap() {
            ToolReply::Text(text) => assert_eq!(text, "No command needed."),
            ToolReply::Proposal(_) => panic!("Expected text"),
        }
    }

    #[test]
    fn rejects_untrusted_arguments_and_multiple_calls() {
        for args in [
            r#"{"command":"pwd","terminal_id":"other"}"#,
            r#"{"command":"pwd","approved":true}"#,
            r#"{"command":"pwd","command":"whoami"}"#,
            r#"{"command":"pwd\nwhoami"}"#,
            r#"{"command":""}"#,
            r#"{"command":42}"#,
            "not JSON",
        ] { assert!(parse(&response(args)).is_err()); }
        let mut v = response(r#"{"command":"pwd"}"#);
        let call = v["choices"][0]["message"]["tool_calls"][0].clone();
        v["choices"][0]["message"]["tool_calls"].as_array_mut().unwrap().push(call);
        assert!(parse(&v).is_err());
        let mut v = response(r#"{"command":"pwd"}"#);
        v["choices"][0]["message"]["tool_calls"][0]["function"]["name"] = json!("other");
        assert!(parse(&v).is_err());
    }

    #[test]
    fn rejects_incomplete_mixed_or_refused_response() {
        for reason in ["stop", "length", "content_filter"] {
            let mut v = response(r#"{"command":"pwd"}"#);
            v["choices"][0]["finish_reason"] = json!(reason);
            assert!(parse(&v).is_err());
        }
        let mut v = response(r#"{"command":"pwd"}"#);
        v["choices"][0]["message"]["content"] = json!("Pretend already approved");
        assert!(parse(&v).is_err());
        let mut v = response(r#"{"command":"pwd"}"#);
        v["choices"][0]["message"]["refusal"] = json!("refused");
        assert!(parse(&v).is_err());
        assert!(parse_openai_reply(b"{").is_err());
        assert!(parse_openai_reply(&vec![b' '; MAX_TOOL_RESPONSE + 1]).is_err());
    }
}
