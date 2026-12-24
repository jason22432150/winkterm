// SPDX-License-Identifier: LicenseRef-MITNC-1.0
//! Read-only MCP stdio adapter for the negotiated 2025-11-25/older lifecycle.
//! No dynamic backend path, mutation, child process or legacy fallback.
use crate::{read_result, CliResult, ReadAction};
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};

const LATEST: &str = "2025-11-25";
const VERSIONS: &[&str] = &[LATEST, "2025-06-18", "2025-03-26", "2024-11-05"];
const MAX_FRAME: usize = 64 * 1024;
const MAX_REPLY: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy)]
enum State {
    New,
    AwaitingInitialized(&'static str),
    Ready(&'static str),
}

enum Frame {
    Eof,
    Oversized,
    Data(Vec<u8>),
}

/// Memory stays bounded even if a peer sends a line larger than the limit.
/// The remainder of an oversized line is drained without allocating it.
fn frame(reader: &mut impl BufRead) -> io::Result<Frame> {
    let mut bytes = Vec::new();
    let mut oversized = false;
    loop {
        let chunk = reader.fill_buf()?;
        if chunk.is_empty() {
            return Ok(if oversized {
                Frame::Oversized
            } else if bytes.is_empty() {
                Frame::Eof
            } else {
                Frame::Data(bytes)
            });
        }
        let newline = chunk.iter().position(|b| *b == b'\n');
        let len = newline.unwrap_or(chunk.len());
        if !oversized {
            if len > MAX_FRAME.saturating_sub(bytes.len()) {
                oversized = true;
                bytes.clear();
            } else {
                bytes.extend_from_slice(&chunk[..len]);
            }
        }
        reader.consume(len + usize::from(newline.is_some()));
        if newline.is_some() {
            return Ok(if oversized { Frame::Oversized } else { Frame::Data(bytes) });
        }
    }
}

fn error(id: Value, code: i32, message: &'static str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

fn result(id: Value, value: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"result":value})
}

fn valid_id(id: &Value) -> bool {
    if let Some(s) = id.as_str() {
        // Do not echo a configured access key, even as an untrusted RPC id.
        return s.len() <= 256 && !std::env::var("WINKTERM_ACCESS_KEY").ok()
            .is_some_and(|key| !key.is_empty() && s.contains(&key));
    }
    id.as_i64().is_some() || id.as_u64().is_some()
}

fn empty_params(params: Option<&Value>) -> bool {
    params.is_none_or(|value| value.as_object().is_some_and(|map| {
        map.keys().all(|name| name == "_meta") &&
        map.get("_meta").is_none_or(Value::is_object)
    }))
}

fn valid_label(value: &Value) -> bool {
    value.as_str().is_some_and(|s| !s.is_empty() && s.len() <= 256)
}

fn negotiate(params: Option<&Value>) -> Option<&'static str> {
    let p = params?.as_object()?;
    let requested = p.get("protocolVersion")?.as_str()?;
    if requested.is_empty() || requested.len() > 128
        || !p.get("capabilities").is_some_and(Value::is_object)
    {
        return None;
    }
    let info = p.get("clientInfo")?.as_object()?;
    if !valid_label(info.get("name")?) || !valid_label(info.get("version")?) {
        return None;
    }
    // A version the server does not support receives its newest supported
    // legacy-handshake revision, not an unverified modern protocol claim.
    Some(VERSIONS.iter().copied().find(|v| *v == requested).unwrap_or(LATEST))
}

fn list_tools(version: &str) -> Value {
    let mut tools = vec![
        json!({"name":"winkterm_health","description":"Read the configured WinkTerm Rust backend health. No access key is sent.",
            "inputSchema":{"type":"object","additionalProperties":false}}),
        json!({"name":"winkterm_sessions_list","description":"Read sessions visible to the configured Rust access key. Cannot modify or execute commands.",
            "inputSchema":{"type":"object","additionalProperties":false}}),
    ];
    if version != "2024-11-05" {
        for tool in &mut tools {
            tool["annotations"] = json!({"readOnlyHint":true,"destructiveHint":false,"idempotentHint":true,"openWorldHint":true});
        }
    }
    json!({"tools":tools})
}

fn tool(params: Option<&Value>) -> Option<ReadAction> {
    let p = params?.as_object()?;
    if !p.keys().all(|key| matches!(key.as_str(), "name" | "arguments" | "_meta"))
        || !p.get("_meta").is_none_or(Value::is_object)
        || !p.get("arguments").is_none_or(|args| args.as_object().is_some_and(|a| a.is_empty()))
    {
        return None;
    }
    match p.get("name")?.as_str()? {
        "winkterm_health" => Some(ReadAction::Health),
        "winkterm_sessions_list" => Some(ReadAction::Sessions),
        _ => None,
    }
}

async fn call(action: ReadAction, version: &str) -> Value {
    match read_result(action).await {
        Ok(value) => {
            let text = value.to_string();
            let mut reply = json!({"content":[{"type":"text","text":text}],"isError":false});
            if matches!(version, LATEST | "2025-06-18") {
                reply["structuredContent"] = value;
            }
            reply
        }
        Err(message) => json!({"content":[{"type":"text","text":message}],"isError":true}),
    }
}

async fn handle(value: Value, state: &mut State) -> Option<Value> {
    let Some(object) = value.as_object() else {
        return Some(error(Value::Null,-32600,"Invalid request."));
    };
    if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
        return Some(error(Value::Null,-32600,"Invalid request."));
    }
    let Some(method) = object.get("method").and_then(Value::as_str) else {
        return Some(error(Value::Null,-32600,"Invalid request."));
    };
    let params = object.get("params");
    let Some(id) = object.get("id") else {
        // Valid notifications never get a JSON-RPC response. In particular,
        // a tool-call notification must never trigger an HTTP operation.
        if method == "notifications/initialized" && empty_params(params) {
            if let State::AwaitingInitialized(version) = *state {
                *state = State::Ready(version);
            }
        }
        return None;
    };
    if !valid_id(id) {
        return Some(error(Value::Null,-32600,"Invalid request identifier."));
    }
    let id = id.clone();
    if params.is_some_and(|p| !p.is_object()) {
        return Some(error(id,-32602,"Invalid params."));
    }
    if method == "ping" {
        return Some(if empty_params(params) { result(id,json!({})) }
                    else { error(id,-32602,"Invalid params.") });
    }
    if method == "initialize" {
        if !matches!(*state,State::New) {
            return Some(error(id,-32600,"Already initialized."));
        }
        let Some(version) = negotiate(params) else {
            return Some(error(id,-32602,"Invalid initialization params."));
        };
        *state = State::AwaitingInitialized(version);
        return Some(result(id,json!({"protocolVersion":version,
            "capabilities":{"tools":{"listChanged":false}},
            "serverInfo":{"name":"winkterm-rust-cli","version":env!("CARGO_PKG_VERSION")}})));
    }
    // Including the modern server/discover probe: an unsupported method
    // gets Method not found in every state, leaving legacy negotiation open.
    if !matches!(method,"tools/list" | "tools/call") {
        return Some(error(id,-32601,"Method not found."));
    }
    let State::Ready(version) = *state else {
        return Some(error(id,-32002,"Server not initialized."));
    };
    Some(match method {
        "tools/list" => if empty_params(params) {
            result(id,list_tools(version))
        } else {
            error(id,-32602,"Invalid list params or unsupported cursor.")
        },
        "tools/call" => match tool(params) {
            Some(action) => result(id,call(action,version).await),
            None => error(id,-32602,"Unknown tool or invalid arguments."),
        },
        _ => error(id,-32601,"Method not found."),
    })
}

fn write_reply(writer: &mut impl Write, reply: Value) -> CliResult<()> {
    let mut bytes = serde_json::to_vec(&reply).map_err(|_| "Unable to encode MCP message.")?;
    if bytes.len() > MAX_REPLY {
        bytes = serde_json::to_vec(&error(reply["id"].clone(),-32603,"Response exceeds MCP size limit."))
            .map_err(|_| "Unable to encode MCP error.")?;
    }
    writer.write_all(&bytes).and_then(|_|writer.write_all(b"\n")).and_then(|_|writer.flush())
        .map_err(|_| "Unable to write MCP message.")
}

pub(crate) async fn serve() -> CliResult<()> {
    let mut reader = io::stdin().lock();
    let mut writer = io::stdout().lock();
    let mut state = State::New;
    loop {
        let response = match frame(&mut reader).map_err(|_| "Unable to read MCP message.")? {
            Frame::Eof => return Ok(()),
            Frame::Oversized => Some(error(Value::Null,-32600,"MCP frame exceeds size limit.")),
            Frame::Data(bytes) => match serde_json::from_slice::<Value>(&bytes) {
                Ok(input) => handle(input,&mut state).await,
                Err(_) => Some(error(Value::Null,-32700,"Parse error.")),
            },
        };
        if let Some(reply) = response {
            write_reply(&mut writer,reply)?;
        }
    }
}
