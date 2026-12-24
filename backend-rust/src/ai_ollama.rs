//! Native Ollama /api/chat adapter. NDJSON, text and thinking only.
//! Text streaming stays tool-free. Separate opt-in proposal round; no execution.
//! No implicit model downloads or remote cancellation guarantee.
use crate::{ai_history::{ModelMessage, validate_messages}, ai_http::model_transport, ai_sse::ModelEvent};
use reqwest::{header::{HeaderValue, ACCEPT, AUTHORIZATION, CONTENT_TYPE}, Client, Url};
use serde::Deserialize;
use serde_json::json;
use std::future::Future;

const MAX_LINE: usize = 64 * 1024;
const MAX_STREAM: usize = 8 * 1024 * 1024;

#[derive(Deserialize)]
struct Chunk {
    done: Option<bool>,
    done_reason: Option<String>,
    message: Option<Message>,
    prompt_eval_count: Option<u64>,
    eval_count: Option<u64>,
    error: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct Message {
    role: String,
    content: Option<String>,
    thinking: Option<String>,
    tool_calls: Option<Vec<serde_json::Value>>,
    images: Option<Vec<serde_json::Value>>,
}

#[derive(Default)]
struct Decoder {
    line: Vec<u8>,
    total: usize,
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
            if byte == b'\n' {
                let line = std::mem::take(&mut self.line);
                if !line.iter().all(u8::is_ascii_whitespace) {
                    self.decode_line(&line, events)?;
                }
            } else {
                if self.line.len() >= MAX_LINE { return Err("Model NDJSON line too large"); }
                self.line.push(byte);
            }
        }
        Ok(())
    }

    fn decode_line(&mut self, line: &[u8], events: &mut Vec<ModelEvent>) -> Result<(), &'static str> {
        if self.done { return Err("Unexpected data after model completion"); }
        let chunk: Chunk = serde_json::from_slice(line).map_err(|_| "Invalid model NDJSON")?;
        if chunk.error.is_some() { return Err("Model provider returned an error"); }
        let done = chunk.done.ok_or("Invalid model stream chunk")?;
        let message = chunk.message.ok_or("Invalid model stream chunk")?;
        if message.role != "assistant" { return Err("Unexpected model role"); }
        if message.tool_calls.is_some_and(|calls| !calls.is_empty()) ||
            message.images.is_some_and(|images| !images.is_empty()) {
            return Err("Model tools and images are not supported in text chat");
        }
        if !done && chunk.done_reason.is_some() { return Err("Unexpected model finish reason"); }
        if let Some(text) = message.thinking.filter(|s| !s.is_empty()) {
            events.push(ModelEvent::Thinking(text));
        }
        if let Some(text) = message.content.filter(|s| !s.is_empty()) {
            events.push(ModelEvent::Text(text));
        }
        if done {
            let truncated = match chunk.done_reason.as_deref() {
                None | Some("stop") => false,
                Some("length") => true,
                _ => return Err("Unsupported model finish reason"),
            };
            events.push(ModelEvent::Finish { truncated });
            if let (Some(input), Some(output)) = (chunk.prompt_eval_count, chunk.eval_count) {
                events.push(ModelEvent::Usage { input, output });
            }
            self.done = true;
            events.push(ModelEvent::Done);
        }
        Ok(())
    }

    fn eof(&self) -> Result<(), &'static str> {
        if self.done && !self.failed && self.line.iter().all(u8::is_ascii_whitespace) {
            Ok(())
        } else {
            Err("Model stream ended before completion")
        }
    }
}

pub struct OllamaClient {
    client: Client,
    endpoint: Url,
    authorization: Option<HeaderValue>,
}

impl OllamaClient {
    /// Base URL is the Ollama server origin (or a trusted reverse-proxy prefix),
    /// without /api/chat. The transport appends /api/chat.
    pub fn new(base: &str, key: Option<&str>) -> Result<Self, &'static str> {
        let (client, endpoint, authorization) = model_transport(base, key, "api/chat")?;
        Ok(Self { client, endpoint, authorization })
    }

    pub async fn propose_terminal_tool(&self, model: &str, messages: &[ModelMessage])
        -> Result<crate::ai_tool::ToolReply, &'static str>
    {
        if model.trim().is_empty() || model.len() > 160 { return Err("Invalid model name"); }
        validate_messages(messages)?;
        let mut request = self.client.post(self.endpoint.clone())
            .header(ACCEPT, "application/json")
            .timeout(std::time::Duration::from_secs(60))
            .json(&json!({"model":model,"messages":messages,"stream":false,
                "tools":[crate::ai_tool::terminal_schema()]}));
        if let Some(key) = &self.authorization { request = request.header(AUTHORIZATION, key.clone()); }
        let body = crate::ai_http::bounded_tool_json(request).await?;
        crate::ai_tool::parse_ollama_reply(&body)
    }

    pub async fn stream_messages_async<F, Fut>(&self, model: &str, messages: &[ModelMessage], mut emit: F)
        -> Result<(), &'static str>
    where F: FnMut(ModelEvent) -> Fut,
          Fut: Future<Output = Result<(), &'static str>>,
    {
        if model.trim().is_empty() || model.len() > 160 { return Err("Invalid model name"); }
        validate_messages(messages)?;
        let mut request = self.client.post(self.endpoint.clone())
            .header(ACCEPT, "application/x-ndjson")
            .json(&json!({"model":model,"messages":messages,"stream":true}));
        if let Some(key) = &self.authorization { request = request.header(AUTHORIZATION, key.clone()); }
        let mut response = request.send().await.map_err(|_| "Model connection failed")?;
        if !response.status().is_success() { return Err("Model provider rejected request"); }
        let mime = response.headers().get(CONTENT_TYPE).and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(';').next()).unwrap_or("");
        if !mime.trim().eq_ignore_ascii_case("application/x-ndjson") {
            return Err("Model provider did not return NDJSON");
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

    const WIRE: &str = concat!(
        "{\"message\":{\"role\":\"assistant\",\"thinking\":\"思考\",\"content\":\"\"},\"done\":false}\r\n",
        "{\"message\":{\"role\":\"assistant\",\"content\":\"你好\"},\"done\":false}\n",
        "{\"message\":{\"role\":\"assistant\",\"content\":\"\"},\"done\":true,\"done_reason\":\"stop\",\"prompt_eval_count\":12,\"eval_count\":3}\n"
    );

    fn expected() -> Vec<ModelEvent> {
        vec![ModelEvent::Thinking("思考".into()),ModelEvent::Text("你好".into()),
            ModelEvent::Finish { truncated:false },ModelEvent::Usage {input:12,output:3},ModelEvent::Done]
    }

    #[test]
    fn incremental_utf8_and_crlf() {
        for size in [1, 2, 7, 1024] {
            let mut decoder = Decoder::default();
            let mut events = Vec::new();
            for bytes in WIRE.as_bytes().chunks(size) { decoder.feed(bytes, &mut events).unwrap(); }
            assert_eq!(events, expected());
            assert!(decoder.eof().is_ok());
        }
    }

    #[test]
    fn malformed_tool_error_and_missing_completion() {
        for wire in [
            "{\"error\":\"private detail\"}\n",
            "{\"message\":{\"role\":\"assistant\",\"tool_calls\":[{}]},\"done\":false}\n",
            "{\"message\":{\"role\":\"user\",\"content\":\"wrong\"},\"done\":false}\n",
            "not JSON\n",
        ] {
            let mut decoder = Decoder::default();
            assert!(decoder.feed(wire.as_bytes(), &mut Vec::new()).is_err());
            assert!(decoder.eof().is_err());
        }
        let mut decoder = Decoder::default();
        decoder.feed(b"{\"message\":{\"role\":\"assistant\",\"content\":\"partial\"},\"done\":false}\n", &mut Vec::new()).unwrap();
        assert!(decoder.eof().is_err());
    }

    #[test]
    fn length_and_bounds() {
        let mut decoder = Decoder::default();
        let mut events = Vec::new();
        decoder.feed(b"{\"message\":{\"role\":\"assistant\",\"content\":\"\"},\"done\":true,\"done_reason\":\"length\"}\n", &mut events).unwrap();
        assert_eq!(events, vec![ModelEvent::Finish { truncated:true }, ModelEvent::Done]);
        assert!(decoder.feed(b"{}\n", &mut events).is_err());
        assert!(Decoder::default().feed(&vec![b'x'; MAX_LINE + 1], &mut Vec::new()).is_err());
        assert!(Decoder::default().feed(&vec![b'\n'; MAX_STREAM + 1], &mut Vec::new()).is_err());
    }

    #[tokio::test]
    async fn real_loopback_http_and_cancellation() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let router = Router::new().route("/api/chat", post(|headers: HeaderMap, Json(body): Json<serde_json::Value>| async move {
            assert!(!headers.contains_key(AUTHORIZATION));
            assert_eq!(body, json!({"model":"fixture","messages":[{"role":"user","content":"測試"}],"stream":true}));
            let chunks: Vec<_> = WIRE.as_bytes().chunks(3)
                .map(|part| Ok::<_, std::convert::Infallible>(Bytes::copy_from_slice(part))).collect();
            Response::builder().header(CONTENT_TYPE,"application/x-ndjson; charset=utf-8")
                .body(Body::from_stream(futures_util::stream::iter(chunks))).unwrap()
        }));
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap(); });
        let client = OllamaClient::new(&base,None).unwrap();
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
    async fn native_tool_round_uses_object_arguments_and_bearer() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let router = Router::new().route("/api/chat", post(|headers: HeaderMap, Json(body): Json<serde_json::Value>| async move {
            assert_eq!(headers[AUTHORIZATION], "Bearer fixture-only");
            assert_eq!(body, json!({"model":"fixture","messages":[{"role":"user","content":"Current directory"}],
                "stream":false,"tools":[crate::ai_tool::terminal_schema()]}));
            Json(json!({"model":"fixture","done":true,"done_reason":"stop","message":{
                "role":"assistant","content":"","tool_calls":[{"function":{"name":"terminal_exec","arguments":{"command":"pwd"}}}]
            }}))
        }));
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap(); });
        let client = OllamaClient::new(&base,Some("fixture-only")).unwrap();
        match client.propose_terminal_tool("fixture",&[ModelMessage::user("Current directory".into())]).await.unwrap() {
            crate::ai_tool::ToolReply::Proposal(p) => assert_eq!(p.command(), "pwd"),
            crate::ai_tool::ToolReply::Text(_) => panic!("Expected proposal"),
        }
        server.abort();
    }

    #[test]
    fn endpoint_and_transport_policy() {
        let client = OllamaClient::new("http://192.168.1.20:11434",None).unwrap();
        assert_eq!(client.endpoint.as_str(),"http://192.168.1.20:11434/api/chat");
        assert!(OllamaClient::new("http://192.168.1.20:11434",Some("secret")).is_err());
        assert!(OllamaClient::new("https://example.test?secret=key",None).is_err());
    }
}
