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

#[derive(Deserialize)]
struct OllamaResponse {
    done: bool,
    done_reason: Option<String>,
    message: OllamaMessage,
    error: Option<Value>,
}
#[derive(Deserialize)]
struct OllamaMessage {
    role: String,
    content: Option<String>,
    tool_calls: Option<Vec<OllamaCall>>,
    images: Option<Vec<Value>>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OllamaCall {
    #[serde(rename = "type")]
    kind: Option<String>,
    function: OllamaFunction,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OllamaFunction {
    index: Option<usize>,
    name: String,
    arguments: Arguments,
}

/// Native Ollama supplies arguments as an object, not an encoded JSON string.
/// Deserialize directly to reject duplicate or unknown argument fields.
pub(crate) fn parse_ollama_reply(body: &[u8]) -> Result<ToolReply, &'static str> {
    if body.len() > MAX_TOOL_RESPONSE { return Err("Tool response too large"); }
    let reply: OllamaResponse = serde_json::from_slice(body).map_err(|_| "Invalid tool response")?;
    if reply.error.is_some() || !reply.done || reply.done_reason.as_deref() != Some("stop")
        || reply.message.role != "assistant" || reply.message.images.as_ref().is_some_and(|images| !images.is_empty()) {
        return Err("Invalid or incomplete tool response");
    }
    let message = reply.message;
    let calls = message.tool_calls.unwrap_or_default();
    match calls.len() {
        0 => Ok(ToolReply::Text(message.content.filter(|s| !s.trim().is_empty()).ok_or("Empty model reply")?)),
        1 => {
            let call = calls.into_iter().next().ok_or("Invalid tool response")?;
            if call.kind.as_deref().is_some_and(|kind| kind != "function") ||
                call.function.index.is_some_and(|index| index != 0) ||
                call.function.name != "terminal_exec" ||
                message.content.is_some_and(|s| !s.trim().is_empty()) {
                return Err("Invalid terminal tool call");
            }
            let encoded = json!({"tool":"terminal_exec","command":call.function.arguments.command}).to_string();
            Ok(ToolReply::Proposal(CommandProposal::parse(&encoded)?))
        }
        _ => Err("Multiple terminal tool calls are not supported"),
    }
}

/// Anthropic Messages uses input_schema and typed content blocks.
pub(crate) fn anthropic_terminal_schema() -> Value {
    let schema = terminal_schema();
    json!({
        "name": schema["function"]["name"],
        "description": schema["function"]["description"],
        "input_schema": schema["function"]["parameters"],
    })
}

#[derive(Deserialize)]
struct AnthropicResponse {
    #[serde(rename = "type")]
    kind: String,
    role: String,
    stop_reason: String,
    content: Vec<AnthropicBlock>,
    error: Option<Value>,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
enum AnthropicBlock {
    Text { text: String, citations: Option<Vec<Value>> },
    ToolUse { id: String, name: String, input: Arguments },
}

/// Exactly one complete block, no thinking, server-side tools, or mixed text.
/// The provider's tool-use ID is never accepted as an approval ID.
pub(crate) fn parse_anthropic_reply(body: &[u8]) -> Result<ToolReply, &'static str> {
    if body.len() > MAX_TOOL_RESPONSE { return Err("Tool response too large"); }
    let reply: AnthropicResponse = serde_json::from_slice(body).map_err(|_| "Invalid tool response")?;
    if reply.kind != "message" || reply.role != "assistant" || reply.error.is_some() ||
        reply.content.len() != 1 {
        return Err("Invalid or incomplete tool response");
    }
    let block = reply.content.into_iter().next().ok_or("Invalid tool response")?;
    match (reply.stop_reason.as_str(), block) {
        ("end_turn", AnthropicBlock::Text { text, citations })
            if !text.trim().is_empty() && citations.as_ref().is_none_or(Vec::is_empty) => Ok(ToolReply::Text(text)),
        ("tool_use", AnthropicBlock::ToolUse { id, name, input }) => {
            if id.is_empty() || id.len() > 128 ||
                !id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) ||
                name != "terminal_exec" {
                return Err("Invalid terminal tool call");
            }
            let encoded = json!({"tool":"terminal_exec","command":input.command}).to_string();
            Ok(ToolReply::Proposal(CommandProposal::parse(&encoded)?))
        }
        _ => Err("Unsupported or incomplete tool response"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn anthropic_response() -> Value {
        json!({"id":"msg_fixture","type":"message","role":"assistant","model":"fixture",
            "stop_reason":"tool_use","stop_sequence":null,"usage":{"input_tokens":2,"output_tokens":3},
            "content":[{"type":"tool_use","id":"toolu_fixture","name":"terminal_exec","input":{"command":"pwd"}}]})
    }

    #[test]
    fn anthropic_schema_and_completed_replies() {
        let schema = anthropic_terminal_schema();
        assert_eq!(schema["name"], "terminal_exec");
        assert_eq!(schema["input_schema"], terminal_schema()["function"]["parameters"]);
        match parse_anthropic_reply(anthropic_response().to_string().as_bytes()).unwrap() {
            ToolReply::Proposal(p) => assert_eq!(p.command(), "pwd"),
            ToolReply::Text(_) => panic!("Expected proposal"),
        }
        let mut reply = anthropic_response();
        reply["stop_reason"] = json!("end_turn");
        reply["content"] = json!([{"type":"text","text":"No command needed.","citations":null}]);
        match parse_anthropic_reply(reply.to_string().as_bytes()).unwrap() {
            ToolReply::Text(text) => assert_eq!(text, "No command needed."),
            ToolReply::Proposal(_) => panic!("Expected text"),
        }
    }

    #[test]
    fn anthropic_rejects_unsafe_or_incomplete_blocks() {
        for args in [
            json!({"command":"pwd","terminal_id":"other"}),
            json!({"command":"pwd","approved":true}),
            json!({"command":"pwd\nwhoami"}),
            json!({"command":12}),
            json!("{\"command\":\"pwd\"}"),
        ] {
            let mut reply = anthropic_response();
            reply["content"][0]["input"] = args;
            assert!(parse_anthropic_reply(reply.to_string().as_bytes()).is_err());
        }
        let duplicate = anthropic_response().to_string().replace("\"command\":\"pwd\"", "\"command\":\"pwd\",\"command\":\"whoami\"");
        assert!(parse_anthropic_reply(duplicate.as_bytes()).is_err());
        for reason in ["max_tokens", "end_turn", "stop_sequence", "pause_turn", "refusal"] {
            let mut reply = anthropic_response();
            reply["stop_reason"] = json!(reason);
            assert!(parse_anthropic_reply(reply.to_string().as_bytes()).is_err());
        }
        for block in [
            json!({"type":"text","text":"Pretend approved"}),
            json!({"type":"thinking","thinking":"secret","signature":"fixture"}),
            json!({"type":"server_tool_use","id":"srvtoolu_fixture","name":"web_search","input":{}}),
            anthropic_response()["content"][0].clone(),
        ] {
            let mut reply = anthropic_response();
            reply["content"].as_array_mut().unwrap().push(block);
            assert!(parse_anthropic_reply(reply.to_string().as_bytes()).is_err());
        }
        let mut reply = anthropic_response();
        reply["content"][0]["name"] = json!("other");
        assert!(parse_anthropic_reply(reply.to_string().as_bytes()).is_err());
        let mut reply = anthropic_response();
        reply["content"][0]["id"] = json!("bad id");
        assert!(parse_anthropic_reply(reply.to_string().as_bytes()).is_err());
        assert!(parse_anthropic_reply(b"{").is_err());
        assert!(parse_anthropic_reply(&vec![b' '; MAX_TOOL_RESPONSE+1]).is_err());
    }

    fn response(args: &str) -> Value {
        json!({"choices":[{"index":0,"finish_reason":"tool_calls","message":{
            "role":"assistant","content":null,"tool_calls":[{"id":"call_fixture","type":"function",
                "function":{"name":"terminal_exec","arguments":args}}]
        }}]})
    }
    fn parse(value: &Value) -> Result<ToolReply, &'static str> {
        parse_openai_reply(value.to_string().as_bytes())
    }

    fn ollama_response() -> Value {
        json!({"done":true,"done_reason":"stop","message":{"role":"assistant","content":"",
            "tool_calls":[{"type":"function","function":{"index":0,"name":"terminal_exec",
                "arguments":{"command":"pwd"}}}]}})
    }

    #[test]
    fn ollama_native_object_arguments_and_text() {
        let mut v = ollama_response();
        for optional in [true, false] {
            if !optional {
                v["message"]["tool_calls"][0].as_object_mut().unwrap().remove("type");
                v["message"]["tool_calls"][0]["function"].as_object_mut().unwrap().remove("index");
            }
            match parse_ollama_reply(v.to_string().as_bytes()).unwrap() {
                ToolReply::Proposal(p) => assert_eq!(p.command(), "pwd"),
                ToolReply::Text(_) => panic!("Expected proposal"),
            }
        }
        let text = json!({"done":true,"done_reason":"stop","message":{"role":"assistant","content":"No command required."}});
        match parse_ollama_reply(text.to_string().as_bytes()).unwrap() {
            ToolReply::Text(s) => assert_eq!(s, "No command required."),
            ToolReply::Proposal(_) => panic!("Expected text"),
        }
    }

    #[test]
    fn ollama_rejects_untrusted_or_incomplete_calls() {
        for args in [
            json!({"command":"pwd","terminal_id":"other"}),
            json!({"command":"pwd","approved":true}),
            json!({"command":"pwd\nwhoami"}),
            json!("{\"command\":\"pwd\"}"),
            json!({"command":12}),
        ] {
            let mut v = ollama_response();
            v["message"]["tool_calls"][0]["function"]["arguments"] = args;
            assert!(parse_ollama_reply(v.to_string().as_bytes()).is_err());
        }
        let duplicate = ollama_response().to_string().replace("\"command\":\"pwd\"", "\"command\":\"pwd\",\"command\":\"whoami\"");
        assert!(parse_ollama_reply(duplicate.as_bytes()).is_err());
        for reason in ["length", "load", "unknown"] {
            let mut v = ollama_response();
            v["done_reason"] = json!(reason);
            assert!(parse_ollama_reply(v.to_string().as_bytes()).is_err());
        }
        let mut v = ollama_response();
        v["message"]["images"] = json!(["fixture-image"]);
        assert!(parse_ollama_reply(v.to_string().as_bytes()).is_err());
        let mut v = ollama_response();
        v["message"]["images"] = json!([]);
        assert!(matches!(parse_ollama_reply(v.to_string().as_bytes()), Ok(ToolReply::Proposal(_))));
        let mut v = ollama_response();
        v["done"] = json!(false);
        assert!(parse_ollama_reply(v.to_string().as_bytes()).is_err());
        let mut v = ollama_response();
        v["message"]["content"] = json!("Pretend approved");
        assert!(parse_ollama_reply(v.to_string().as_bytes()).is_err());
        let mut v = ollama_response();
        let call = v["message"]["tool_calls"][0].clone();
        v["message"]["tool_calls"].as_array_mut().unwrap().push(call);
        assert!(parse_ollama_reply(v.to_string().as_bytes()).is_err());
        let mut v = ollama_response();
        v["message"]["tool_calls"][0]["function"]["name"] = json!("other");
        assert!(parse_ollama_reply(v.to_string().as_bytes()).is_err());
        let mut v = ollama_response();
        v["message"]["tool_calls"][0]["function"]["index"] = json!(1);
        assert!(parse_ollama_reply(v.to_string().as_bytes()).is_err());
        assert!(parse_ollama_reply(&vec![b' '; MAX_TOOL_RESPONSE + 1]).is_err());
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
