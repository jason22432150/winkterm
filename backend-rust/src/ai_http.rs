//! OpenAI-compatible text inference over HTTP(S). Server-controlled endpoint,
//! optional bearer credential, bounded SSE decoding, no tools or redirects.
//! Dropping the future cancels the local request; remote model cancellation
//! is provider-dependent. Never expose raw provider errors or credentials.
use crate::ai_sse::{ModelEvent, SseDecoder};
use crate::ai_history::{ModelMessage, validate_messages};
use reqwest::{header::{HeaderValue, AUTHORIZATION, CONTENT_TYPE}, Client, Url};
use serde_json::json;
use std::time::Duration;

/// Shared transport policy for trusted, server-configured model endpoints.
pub(crate) fn model_transport(base: &str, api_key: Option<&str>, suffix: &str)
    -> Result<(Client, Url, Option<HeaderValue>), &'static str>
{
        let url = Url::parse(base).map_err(|_| "Invalid model base URL")?;
        if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none()
            || !url.username().is_empty() || url.password().is_some()
            || url.query().is_some() || url.fragment().is_some()
            || base.contains('\\')
        {
            return Err("Invalid model base URL");
        }
        let endpoint = Url::parse(&format!("{}/{}", url.as_str().trim_end_matches('/'), suffix))
            .map_err(|_| "Invalid model endpoint")?;
        let authorization = match api_key {
            None => None,
            Some(key) => {
                if key.is_empty() || key.len() > 4096 || key.bytes().any(|b| b.is_ascii_whitespace() || b.is_ascii_control()) {
                    return Err("Invalid model API key");
                }
                // Unencrypted keys are permitted only on explicit IP loopback.
                if url.scheme() != "https" && !matches!(url.host_str(), Some("127.0.0.1" | "[::1]")) {
                    return Err("Model API key requires HTTPS or explicit loopback");
                }
                let mut header = HeaderValue::from_str(&format!("Bearer {key}"))
                    .map_err(|_| "Invalid model API key")?;
                header.set_sensitive(true);
                Some(header)
            }
        };
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(120))
            .timeout(Duration::from_secs(600))
            .build().map_err(|_| "Cannot initialize model HTTP client")?;
    Ok((client, endpoint, authorization))
}

/// Shared bounded JSON transport for opt-in provider proposal rounds.
pub(crate) async fn bounded_tool_json(request: reqwest::RequestBuilder) -> Result<Vec<u8>, &'static str> {
    let mut response = request.send().await.map_err(|_| "Model connection failed")?;
    if !response.status().is_success() { return Err("Model provider rejected request"); }
    let content_type = response.headers().get(CONTENT_TYPE).and_then(|v| v.to_str().ok())
        .and_then(|s| s.split(';').next()).unwrap_or("");
    if !content_type.trim().eq_ignore_ascii_case("application/json") {
        return Err("Model provider did not return JSON");
    }
    let limit = crate::ai_tool::MAX_TOOL_RESPONSE;
    if response.content_length().is_some_and(|n| n > limit as u64) { return Err("Tool response too large"); }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "Model response interrupted")? {
        if chunk.len() > limit.saturating_sub(body.len()) { return Err("Tool response too large"); }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

pub struct OpenAiClient {
    client: Client,
    endpoint: Url,
    authorization: Option<HeaderValue>,
}

impl OpenAiClient {
    /// Base URL includes the API version, e.g. http://127.0.0.1:8080/v1.
    /// Only trusted server configuration may select this URL or credential.
    pub fn new(base: &str, api_key: Option<&str>) -> Result<Self, &'static str> {
        let (client, endpoint, authorization) = model_transport(base, api_key, "chat/completions")?;
        Ok(Self { client, endpoint, authorization })
    }

    /// Separate opt-in tool proposal round; ordinary Chat never sends tools.
    /// Bounded JSON response, no execution, no provider-controlled destination.
    pub async fn propose_terminal_tool(&self, model: &str, messages: &[ModelMessage])
        -> Result<crate::ai_tool::ToolReply, &'static str>
    {
        if model.trim().is_empty() || model.len() > 160 { return Err("Invalid model name"); }
        validate_messages(messages)?;
        let mut request = self.client.post(self.endpoint.clone())
            .header(reqwest::header::ACCEPT, "application/json")
            .timeout(Duration::from_secs(60))
            .json(&json!({"model":model,"messages":messages,"stream":false,
                "tools":[crate::ai_tool::terminal_schema()],"tool_choice":"auto",
                "parallel_tool_calls":false}));
        if let Some(key) = &self.authorization { request = request.header(AUTHORIZATION, key.clone()); }
        let body = bounded_tool_json(request).await?;
        crate::ai_tool::parse_openai_reply(&body)
    }

    /// One prompt per request in this first adapter. Conversation history,
    /// authorization and async WebSocket forwarding belong to the next layer.
    pub async fn stream(&self, model: &str, prompt: &str,
        mut emit: impl FnMut(ModelEvent) -> Result<(), &'static str>)
        -> Result<(), &'static str>
    {
        self.stream_async(model, prompt, |event| std::future::ready(emit(event))).await
    }

    pub async fn stream_async<F, Fut>(&self, model: &str, prompt: &str, emit: F)
        -> Result<(), &'static str>
    where F: FnMut(ModelEvent) -> Fut,
          Fut: std::future::Future<Output = Result<(), &'static str>>,
    {
        self.stream_messages_async(model, &[ModelMessage::user(prompt.to_owned())], emit).await
    }

    pub async fn stream_messages_async<F, Fut>(&self, model: &str, messages: &[ModelMessage], mut emit: F)
        -> Result<(), &'static str>
    where F: FnMut(ModelEvent) -> Fut,
          Fut: std::future::Future<Output = Result<(), &'static str>>,
    {
        if model.trim().is_empty() || model.len() > 160 {
            return Err("Invalid model name");
        }
        validate_messages(messages)?;
        let mut request = self.client.post(self.endpoint.clone())
            .header(reqwest::header::ACCEPT, "text/event-stream")
            .json(&json!({"model": model, "messages": messages,
                "stream": true}));
        if let Some(key) = &self.authorization {
            request = request.header(AUTHORIZATION, key.clone());
        }
        let mut response = request.send().await.map_err(|_| "Model connection failed")?;
        if !response.status().is_success() {
            return Err("Model provider rejected request");
        }
        let content_type = response.headers().get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split(';').next())
            .unwrap_or("");
        if !content_type.trim().eq_ignore_ascii_case("text/event-stream") {
            return Err("Model provider did not return SSE");
        }
        let mut decoder = SseDecoder::default();
        while let Some(chunk) = response.chunk().await.map_err(|_| "Model stream interrupted")? {
            // A chunk is bounded by the decoder's total stream budget.
            // Await delivery between events instead of growing a socket queue.
            let mut events = Vec::new();
            decoder.feed(&chunk, |event| { events.push(event); Ok(()) })?;
            for event in events { emit(event).await?; }
            if decoder.is_done() { return decoder.eof(); }
        }
        decoder.eof()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::{body::{Body, Bytes}, extract::Json, http::{HeaderMap, StatusCode}, response::Response, routing::post, Router};
    use serde_json::Value;
    use tokio::net::TcpListener;

    struct Fixture { base: String, server: tokio::task::JoinHandle<()> }
    impl Drop for Fixture {
        fn drop(&mut self) { self.server.abort(); }
    }

    async fn fixture(router: Router) -> Fixture {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v1", listener.local_addr().unwrap());
        let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap(); });
        Fixture { base, server }
    }

    fn sse(wire: &'static str) -> Response {
        // Force arbitrary UTF-8 and CRLF boundaries in the provider body.
        let chunks: Vec<_> = wire.as_bytes().chunks(3)
            .map(|part| Ok::<_, std::convert::Infallible>(Bytes::copy_from_slice(part))).collect();
        Response::builder().header(CONTENT_TYPE, "text/event-stream; charset=utf-8")
            .body(Body::from_stream(futures_util::stream::iter(chunks))).unwrap()
    }

    #[tokio::test]
    async fn real_mock_http_stream_and_bearer_request() {
        let server = fixture(Router::new().route("/v1/chat/completions",
            post(|headers: HeaderMap, Json(body): Json<Value>| async move {
                assert_eq!(headers[AUTHORIZATION], "Bearer fixture-only");
                assert_eq!(body, json!({"model":"fixture","messages":[{"role":"user","content":"測試"}],"stream":true}));
                sse(concat!(
                    "data: {\"choices\":[{\"index\":0,\"delta\":{\"reasoning_content\":\"思考\"}}]}\r\n\r\n",
                    "data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"你好\"}}]}\n\n",
                    "data: {\"choices\":[{\"index\":0,\"delta\":{},\"finish_reason\":\"stop\"}]}\n\n",
                    "data: {\"choices\":[],\"usage\":{\"prompt_tokens\":2,\"completion_tokens\":3}}\n\n",
                    "data: [DONE]\n\n"))
            }))).await;
        let client = OpenAiClient::new(&server.base, Some("fixture-only")).unwrap();
        let mut events = Vec::new();
        client.stream("fixture", "測試", |event| { events.push(event); Ok(()) }).await.unwrap();
        assert_eq!(events, vec![ModelEvent::Thinking("思考".into()), ModelEvent::Text("你好".into()),
            ModelEvent::Finish { truncated: false }, ModelEvent::Usage { input: 2, output: 3 }, ModelEvent::Done]);
    }

    #[tokio::test]
    async fn opt_in_tool_round_uses_only_server_schema_and_returns_proposal() {
        let server = fixture(Router::new().route("/v1/chat/completions",
            post(|headers: HeaderMap, Json(body): Json<Value>| async move {
                assert_eq!(headers[AUTHORIZATION], "Bearer fixture-only");
                assert_eq!(body, json!({"model":"fixture","messages":[{"role":"user","content":"List files"}],
                    "stream":false,"tools":[crate::ai_tool::terminal_schema()],
                    "tool_choice":"auto","parallel_tool_calls":false}));
                Json(json!({"choices":[{"index":0,"finish_reason":"tool_calls","message":{
                    "role":"assistant","content":null,"tool_calls":[{"id":"call_fixture","type":"function",
                    "function":{"name":"terminal_exec","arguments":r#"{"command":"ls"}"#}}]
                }}]}))
            }))).await;
        let client = OpenAiClient::new(&server.base, Some("fixture-only")).unwrap();
        match client.propose_terminal_tool("fixture", &[ModelMessage::user("List files".into())]).await.unwrap() {
            crate::ai_tool::ToolReply::Proposal(p) => assert_eq!(p.command(), "ls"),
            crate::ai_tool::ToolReply::Text(_) => panic!("Expected proposal"),
        }
    }

    #[tokio::test]
    async fn tool_round_rejects_oversized_chunked_body() {
        let server = fixture(Router::new().route("/v1/chat/completions", post(|| async {
            let chunks = vec![Ok::<_,std::convert::Infallible>(Bytes::from(vec![b' '; 32768])); 3];
            Response::builder().header(CONTENT_TYPE,"application/json")
                .body(Body::from_stream(futures_util::stream::iter(chunks))).unwrap()
        }))).await;
        let client = OpenAiClient::new(&server.base, None).unwrap();
        assert!(matches!(client.propose_terminal_tool("fixture",&[ModelMessage::user("List files".into())]).await,
            Err("Tool response too large")));
    }

    #[tokio::test]
    async fn consumer_can_stop_without_api_key() {
        let server = fixture(Router::new().route("/v1/chat/completions",
            post(|headers: HeaderMap| async move {
                assert!(!headers.contains_key(AUTHORIZATION));
                sse("data: {\"choices\":[{\"index\":0,\"delta\":{\"content\":\"first\"}}]}\n\n")
            }))).await;
        let client = OpenAiClient::new(&server.base, None).unwrap();
        assert_eq!(client.stream("fixture", "hi", |_| Err("Cancelled")).await, Err("Cancelled"));
        assert_eq!(client.stream("fixture", "hi", |_| Ok(())).await, Err("Model stream ended before completion"));
    }

    #[tokio::test]
    async fn rejects_redirect_and_non_sse_response() {
        let server = fixture(Router::new().route("/v1/chat/completions",
            post(|| async { (StatusCode::TEMPORARY_REDIRECT, [(reqwest::header::LOCATION, "/redirected")]) }))
            .route("/redirected", post(|| async { StatusCode::IM_A_TEAPOT }))).await;
        let client = OpenAiClient::new(&server.base, None).unwrap();
        assert_eq!(client.stream("fixture", "hi", |_| Ok(())).await, Err("Model provider rejected request"));
        let server = fixture(Router::new().route("/v1/chat/completions", post(|| async { "not SSE" }))).await;
        let client = OpenAiClient::new(&server.base, None).unwrap();
        assert_eq!(client.stream("fixture", "hi", |_| Ok(())).await, Err("Model provider did not return SSE"));
    }

    #[test]
    fn endpoint_and_key_validation() {
        for bad in ["ftp://localhost/v1", "https://user:password@example.com/v1",
            "https://example.com/v1?key=secret", "https://example.com/v1#fragment"] {
            assert!(OpenAiClient::new(bad, None).is_err());
        }
        assert!(OpenAiClient::new("http://192.168.1.5:8080/v1", Some("secret")).is_err());
        assert!(OpenAiClient::new("http://192.168.1.5:8080/v1", None).is_ok());
        assert!(OpenAiClient::new("https://example.com/v1", Some("bad\nkey")).is_err());
        let client = OpenAiClient::new("https://example.com/custom/v1/", Some("fixture")).unwrap();
        assert_eq!(client.endpoint.as_str(), "https://example.com/custom/v1/chat/completions");
    }
}
