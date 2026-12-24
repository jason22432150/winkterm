//! Native Anthropic Messages API. Text SSE stays text-only; a separate
//! opt-in JSON round accepts one tool proposal, never executes it.
//! Extended thinking and signed content blocks remain disabled.
use crate::{ai_history::{ModelMessage, validate_messages}, ai_http::model_transport, ai_sse::ModelEvent};
use reqwest::{header::{HeaderValue, ACCEPT, AUTHORIZATION, CONTENT_TYPE}, Client, Url};
use serde_json::{json, Value};
use std::future::Future;

const MAX_EVENT: usize = 64 * 1024;
const MAX_STREAM: usize = 8 * 1024 * 1024;
const MAX_OUTPUT_TOKENS: u64 = 4096;
const API_VERSION: &str = "2023-06-01";

#[derive(Default)]
struct Decoder {
    line: Vec<u8>,
    data: Vec<u8>,
    name: Option<String>,
    has_data: bool,
    skip_lf: bool,
    total: usize,
    started: bool,
    next_index: u64,
    open: bool,
    finish: Option<bool>,
    input: u64,
    output: u64,
    done: bool,
    failed: bool,
}

impl Decoder {
    fn feed(&mut self, bytes: &[u8], events: &mut Vec<ModelEvent>) -> Result<(), &'static str> {
        if self.failed { return Err("Model stream already failed"); }
        let result = self.feed_inner(bytes, events);
        if result.is_err() { self.failed = true; }
        result
    }

    fn feed_inner(&mut self, bytes: &[u8], events: &mut Vec<ModelEvent>) -> Result<(), &'static str> {
        self.total = self.total.checked_add(bytes.len()).ok_or("Model stream limit exceeded")?;
        if self.total > MAX_STREAM { return Err("Model stream limit exceeded"); }
        for &byte in bytes {
            if self.skip_lf {
                self.skip_lf = false;
                if byte == b'\n' { continue; }
            }
            match byte {
                b'\r' | b'\n' => {
                    self.skip_lf = byte == b'\r';
                    self.end_line(events)?;
                }
                _ => {
                    if self.line.len() >= MAX_EVENT { return Err("Model SSE line too large"); }
                    self.line.push(byte);
                }
            }
        }
        Ok(())
    }

    fn end_line(&mut self, events: &mut Vec<ModelEvent>) -> Result<(), &'static str> {
        if self.line.is_empty() {
            let name = self.name.take();
            if self.has_data {
                self.has_data = false;
                let data = std::mem::take(&mut self.data);
                self.dispatch(name.as_deref(), &data, events)?;
            }
            return Ok(());
        }
        let line = std::mem::take(&mut self.line);
        let (field, value) = match line.iter().position(|&b| b == b':') {
            Some(pos) => (&line[..pos], &line[pos+1..]),
            None => (line.as_slice(), &[][..]),
        };
        let value = value.strip_prefix(b" ").unwrap_or(value);
        match field {
            b"event" => {
                if self.name.is_some() || value.len() > 128 {
                    return Err("Invalid model SSE event name");
                }
                self.name = Some(std::str::from_utf8(value)
                    .map_err(|_| "Invalid model SSE event name")?.to_owned());
            }
            b"data" => {
                let separator = usize::from(self.has_data);
                if value.len() + separator > MAX_EVENT.saturating_sub(self.data.len()) {
                    return Err("Model SSE event too large");
                }
                if self.has_data { self.data.push(b'\n'); }
                self.data.extend_from_slice(value);
                self.has_data = true;
            }
            _ => {}
        }
        Ok(())
    }

    fn dispatch(&mut self, name: Option<&str>, data: &[u8], events: &mut Vec<ModelEvent>)
        -> Result<(), &'static str>
    {
        if self.done { return Err("Unexpected data after model completion"); }
        let event: Value = serde_json::from_slice(data).map_err(|_| "Invalid model stream JSON")?;
        let kind = event["type"].as_str().ok_or("Invalid model event type")?;
        if name.is_some_and(|name| name != kind) { return Err("Mismatched model event type"); }
        match kind {
            "ping" => {}
            "error" => return Err("Model provider returned an error"),
            "message_start" if !self.started => {
                let message = &event["message"];
                if message["role"].as_str() != Some("assistant") ||
                    !message["content"].as_array().is_some_and(Vec::is_empty) ||
                    !message["stop_reason"].is_null() {
                    return Err("Invalid model message start");
                }
                let usage = &message["usage"];
                self.input = usage["input_tokens"].as_u64().ok_or("Invalid model usage")?;
                // Cached input tokens are disjoint categories in the API.
                for field in ["cache_creation_input_tokens", "cache_read_input_tokens"] {
                    if let Some(value) = usage.get(field).filter(|v| !v.is_null()) {
                        self.input = self.input.checked_add(value.as_u64().ok_or("Invalid model usage")?)
                            .ok_or("Invalid model usage")?;
                    }
                }
                self.output = usage["output_tokens"].as_u64().ok_or("Invalid model usage")?;
                self.started = true;
            }
            "content_block_start" if self.started && !self.open && self.finish.is_none() => {
                if event["index"].as_u64() != Some(self.next_index) {
                    return Err("Unexpected model content index");
                }
                let block = &event["content_block"];
                if block["type"].as_str() != Some("text") {
                    return Err("Only text model content is supported");
                }
                let text = block["text"].as_str().ok_or("Invalid model text block")?;
                if !text.is_empty() { events.push(ModelEvent::Text(text.to_owned())); }
                self.open = true;
            }
            "content_block_delta" if self.open => {
                if event["index"].as_u64() != Some(self.next_index) {
                    return Err("Unexpected model content index");
                }
                let delta = &event["delta"];
                if delta["type"].as_str() != Some("text_delta") {
                    return Err("Only text model deltas are supported");
                }
                let text = delta["text"].as_str().ok_or("Invalid model text delta")?;
                if !text.is_empty() { events.push(ModelEvent::Text(text.to_owned())); }
            }
            "content_block_stop" if self.open => {
                if event["index"].as_u64() != Some(self.next_index) {
                    return Err("Unexpected model content index");
                }
                self.open = false;
                self.next_index = self.next_index.checked_add(1).ok_or("Invalid model content index")?;
            }
            "message_delta" if self.started && !self.open && self.finish.is_none() => {
                let reason = event["delta"]["stop_reason"].as_str().ok_or("Missing model finish reason")?;
                self.finish = Some(match reason {
                    "end_turn" | "stop_sequence" => false,
                    "max_tokens" | "model_context_window_exceeded" => true,
                    _ => return Err("Unsupported model finish reason"),
                });
                let output = event["usage"]["output_tokens"].as_u64().ok_or("Invalid model usage")?;
                if output < self.output { return Err("Invalid model usage"); }
                self.output = output;
            }
            "message_stop" if self.started && !self.open && self.finish.is_some() => {
                events.push(ModelEvent::Finish { truncated: self.finish.unwrap_or(true) });
                events.push(ModelEvent::Usage { input: self.input, output: self.output });
                self.done = true;
                events.push(ModelEvent::Done);
            }
            // Fail closed instead of interpreting future tool, signature or
            // other typed content as ordinary text.
            _ => return Err("Unexpected or unsupported model event"),
        }
        Ok(())
    }

    fn eof(&self) -> Result<(), &'static str> {
        if self.done && !self.failed && !self.has_data && self.line.is_empty() && self.name.is_none() {
            Ok(())
        } else { Err("Model stream ended before completion") }
    }
}

pub struct AnthropicClient {
    client: Client,
    endpoint: Url,
    authorization: HeaderValue,
}

impl AnthropicClient {
    /// Base includes /v1 (or a trusted proxy prefix ending in /v1).
    /// Use a workspace-scoped developer API key via bearer authentication.
    pub fn new(base: &str, key: Option<&str>) -> Result<Self, &'static str> {
        let key = key.ok_or("Anthropic API key required")?;
        let (client, endpoint, authorization) = model_transport(base, Some(key), "messages")?;
        Ok(Self { client, endpoint, authorization: authorization.ok_or("Anthropic API key required")? })
    }

    pub async fn propose_terminal_tool(&self, model: &str, messages: &[ModelMessage])
        -> Result<crate::ai_tool::ToolReply, &'static str>
    {
        if model.trim().is_empty() || model.len() > 160 { return Err("Invalid model name"); }
        validate_messages(messages)?;
        let request = self.client.post(self.endpoint.clone())
            .header(ACCEPT, "application/json")
            .header(AUTHORIZATION, self.authorization.clone())
            .header("anthropic-version", API_VERSION)
            .timeout(std::time::Duration::from_secs(60))
            .json(&json!({"model":model,"messages":messages,"stream":false,
                "max_tokens":MAX_OUTPUT_TOKENS,"tools":[crate::ai_tool::anthropic_terminal_schema()],
                "tool_choice":{"type":"auto","disable_parallel_tool_use":true}}));
        let body = crate::ai_http::bounded_tool_json(request).await?;
        crate::ai_tool::parse_anthropic_reply(&body)
    }

    pub async fn stream_messages_async<F, Fut>(&self, model: &str, messages: &[ModelMessage], mut emit: F)
        -> Result<(), &'static str>
    where F: FnMut(ModelEvent) -> Fut,
          Fut: Future<Output = Result<(), &'static str>>,
    {
        if model.trim().is_empty() || model.len() > 160 { return Err("Invalid model name"); }
        validate_messages(messages)?;
        let mut response = self.client.post(self.endpoint.clone())
            .header(ACCEPT, "text/event-stream")
            .header(AUTHORIZATION, self.authorization.clone())
            .header("anthropic-version", API_VERSION)
            .json(&json!({"model":model,"messages":messages,"stream":true,"max_tokens":MAX_OUTPUT_TOKENS}))
            .send().await.map_err(|_| "Model connection failed")?;
        if !response.status().is_success() { return Err("Model provider rejected request"); }
        let mime = response.headers().get(CONTENT_TYPE).and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(';').next()).unwrap_or("");
        if !mime.trim().eq_ignore_ascii_case("text/event-stream") {
            return Err("Model provider did not return SSE");
        }
        let mut decoder = Decoder::default();
        while let Some(chunk) = response.chunk().await.map_err(|_| "Model stream interrupted")? {
            let mut events = Vec::new();
            decoder.feed(&chunk, &mut events)?;
            if decoder.done { decoder.eof()?; }
            for event in events { emit(event).await?; }
            if decoder.done { return Ok(()); }
        }
        decoder.eof()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::{Body, Bytes}, extract::Json, http::HeaderMap, response::Response, routing::post, Router};
    use tokio::net::TcpListener;

    const START: &str = "event: message_start\r\ndata: {\"type\":\"message_start\",\"message\":{\"role\":\"assistant\",\"content\":[],\"stop_reason\":null,\"usage\":{\"input_tokens\":2,\"cache_read_input_tokens\":10,\"output_tokens\":1}}}\r\n\r\n";
    const BLOCK: &str = "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n";
    const TEXT: &str = "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"你好\"}}\n\n";
    const CLOSE: &str = "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":0}\n\n";
    const DELTA: &str = "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":3}}\n\n";
    const STOP: &str = "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";

    fn wire() -> String {
        [START, BLOCK, "event: ping\ndata: {\"type\":\"ping\"}\n\n", TEXT, CLOSE, DELTA, STOP].concat()
    }
    fn expected() -> Vec<ModelEvent> {
        vec![ModelEvent::Text("你好".into()), ModelEvent::Finish { truncated:false },
            ModelEvent::Usage {input:12,output:3},ModelEvent::Done]
    }

    #[test]
    fn split_utf8_crlf_ping_and_usage() {
        let wire = wire();
        for size in [1,2,7,1024] {
            let mut decoder = Decoder::default();
            let mut events = Vec::new();
            for chunk in wire.as_bytes().chunks(size) { decoder.feed(chunk,&mut events).unwrap(); }
            assert_eq!(events,expected());
            assert!(decoder.eof().is_ok());
        }
    }

    #[test]
    fn rejects_bad_sequence_and_unsupported_content() {
        for wire in [
            STOP.to_owned(),
            [START,STOP].concat(),
            [START,BLOCK,STOP].concat(),
            [START,BLOCK,&TEXT.replace("\"index\":0","\"index\":1")].concat(),
            [START,&BLOCK.replace("\"type\":\"text\"","\"type\":\"tool_use\"")].concat(),
            [START,&BLOCK.replace("\"type\":\"text\"","\"type\":\"thinking\"")].concat(),
            "event: ping\ndata: {\"type\":\"error\",\"error\":{\"message\":\"private\"}}\n\n".to_owned(),
            "event: error\ndata: {\"type\":\"error\",\"error\":{\"message\":\"private\"}}\n\n".to_owned(),
            "data: broken JSON\n\n".to_owned(),
        ] {
            let mut decoder = Decoder::default();
            assert!(decoder.feed(wire.as_bytes(),&mut Vec::new()).is_err());
            assert!(decoder.eof().is_err());
        }
        let mut decoder = Decoder::default();
        decoder.feed([START,BLOCK,TEXT,CLOSE,DELTA].concat().as_bytes(),&mut Vec::new()).unwrap();
        assert!(decoder.eof().is_err());
    }

    #[test]
    fn truncation_and_bounds() {
        let wire = wire().replace("end_turn","max_tokens");
        let mut decoder = Decoder::default();
        let mut events = Vec::new();
        decoder.feed(wire.as_bytes(),&mut events).unwrap();
        assert!(events.contains(&ModelEvent::Finish {truncated:true}));
        assert!(decoder.feed(STOP.as_bytes(),&mut events).is_err());
        assert!(Decoder::default().feed(&vec![b'x'; MAX_EVENT+1],&mut Vec::new()).is_err());
        assert!(Decoder::default().feed(&vec![b'\n'; MAX_STREAM+1],&mut Vec::new()).is_err());
    }

    #[tokio::test]
    async fn loopback_http_headers_messages_and_cancel() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1",listener.local_addr().unwrap());
        let router = Router::new().route("/v1/messages",post(|headers: HeaderMap,Json(body):Json<Value>| async move {
            assert_eq!(headers[AUTHORIZATION],"Bearer fixture-only");
            assert_eq!(headers["anthropic-version"],API_VERSION);
            assert_eq!(body,json!({"model":"fixture","messages":[{"role":"user","content":"測試"}],"stream":true,"max_tokens":4096}));
            let wire = wire();
            let chunks:Vec<_> = wire.as_bytes().chunks(3)
                .map(|part| Ok::<_,std::convert::Infallible>(Bytes::copy_from_slice(part))).collect();
            Response::builder().header(CONTENT_TYPE,"text/event-stream; charset=utf-8")
                .body(Body::from_stream(futures_util::stream::iter(chunks))).unwrap()
        }));
        let server = tokio::spawn(async move { axum::serve(listener,router).await.unwrap(); });
        let client = AnthropicClient::new(&base,Some("fixture-only")).unwrap();
        let messages = [ModelMessage::user("測試".into())];
        let mut events = Vec::new();
        client.stream_messages_async("fixture",&messages,|event| {
            events.push(event);
            std::future::ready(Ok(()))
        }).await.unwrap();
        assert_eq!(events,expected());
        assert_eq!(client.stream_messages_async("fixture",&messages,|_| std::future::ready(Err("Cancelled"))).await,Err("Cancelled"));
        server.abort();
    }

    #[tokio::test]
    async fn native_tool_round_uses_messages_schema_and_version_header() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1",listener.local_addr().unwrap());
        let router = Router::new().route("/v1/messages",post(|headers: HeaderMap,Json(body):Json<Value>| async move {
            assert_eq!(headers[AUTHORIZATION],"Bearer fixture-only");
            assert_eq!(headers["anthropic-version"],API_VERSION);
            assert_eq!(body,json!({"model":"fixture","messages":[{"role":"user","content":"Current directory"}],
                "stream":false,"max_tokens":4096,"tools":[crate::ai_tool::anthropic_terminal_schema()],
                "tool_choice":{"type":"auto","disable_parallel_tool_use":true}}));
            Json(json!({"id":"msg_fixture","type":"message","role":"assistant","model":"fixture",
                "content":[{"type":"tool_use","id":"toolu_fixture","name":"terminal_exec","input":{"command":"pwd"}}],
                "stop_reason":"tool_use","stop_sequence":null,"usage":{"input_tokens":2,"output_tokens":3}}))
        }));
        let server = tokio::spawn(async move { axum::serve(listener,router).await.unwrap(); });
        let client = AnthropicClient::new(&base,Some("fixture-only")).unwrap();
        match client.propose_terminal_tool("fixture",&[ModelMessage::user("Current directory".into())]).await.unwrap() {
            crate::ai_tool::ToolReply::Proposal(p) => assert_eq!(p.command(),"pwd"),
            crate::ai_tool::ToolReply::Text(_) => panic!("Expected proposal"),
        }
        server.abort();
    }

    #[test]
    fn key_and_transport_policy() {
        assert!(AnthropicClient::new("https://api.anthropic.com/v1",None).is_err());
        assert!(AnthropicClient::new("http://192.168.1.20/v1",Some("secret")).is_err());
        assert!(AnthropicClient::new("https://api.anthropic.com/v1?secret=x",Some("secret")).is_err());
        let client = AnthropicClient::new("https://api.anthropic.com/v1",Some("fixture")).unwrap();
        assert_eq!(client.endpoint.as_str(),"https://api.anthropic.com/v1/messages");
    }
}
