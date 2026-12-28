//! Desktop-only transport for the official Codex 0.180.0 app-server. No tools,
//! project content or terminal history. No token reads, imports or logging.
use serde_json::{json, Value};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};

const BAD: &str = "failed";
const MAX_LINE: usize = 96 * 1024;
const MAX_TOTAL: usize = 1024 * 1024;
const MAX_EVENTS: usize = 4096;
const MAX_ANSWER: usize = 8192;
type R<T> = Result<T, &'static str>;
#[path = "desktop_account_protocol.rs"]
pub(crate) mod account;
#[cfg(any(windows,test))]
#[path = "desktop_codex_catalog.rs"]
pub(crate) mod catalog;

/// Redacted, stable diagnostics. No provider message, IDs, model text,
/// prompts, paths or credentials ever become part of a ChatFailure.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ChatFailure {
    pub(crate) state: &'static str,
    pub(crate) stage: Option<&'static str>,
    pub(crate) reason: Option<&'static str>,
}
impl ChatFailure {
    fn state(state: &'static str) -> Self {
        Self { state, stage: None, reason: None }
    }
    fn failed(stage: &'static str, reason: &'static str) -> Self {
        Self { state: BAD, stage: Some(stage), reason: Some(reason) }
    }
}
type ChatResult = Result<String, ChatFailure>;

// Official app-server 0.180.0 CodexErrorInfo enum; unknown future variants
// remain generic. Deliberately do not inspect arbitrary nested error text.
fn provider_reason(error: &Value, fallback: &'static str) -> &'static str {
    let data = &error["data"];
    let info = error.get("codexErrorInfo").or_else(|| data.get("codexErrorInfo"));
    match info.and_then(Value::as_str) {
        Some("modelNotFound") => return "model_rejected",
        Some("sessionBudgetExceeded" | "usageLimitExceeded" | "apiKeySpendLimitExceeded"
            | "projectSpendLimitExceeded" | "organizationSpendLimitExceeded" | "gatewaySpendLimitExceeded"
            | "rateLimitExceeded") => return "quota_or_rate_limit",
        _ => {}
    }
    if let Some(v) = info.and_then(Value::as_object).filter(|v| v.len() == 1) {
        for key in ["httpConnectionFailed", "responseStreamConnectionFailed",
            "responseStreamDisconnected", "responseTooManyFailedAttempts"] {
            if let Some(body) = v.get(key).filter(|v| v.is_object()) {
                return if body["httpStatusCode"].as_u64() == Some(429) {
                    "quota_or_rate_limit"
                } else {
                    "connection_failed"
                };
            }
        }
    }
    match data["code"].as_str().or_else(|| error["code"].as_str()) {
        Some("model_not_found" | "model_not_supported") => return "model_rejected",
        Some("insufficient_quota" | "rate_limit_exceeded") => return "quota_or_rate_limit",
        _ => {}
    }
    // This exact known vendor rejection is useful if the CLI does not
    // supply its machine-readable classification. Never copy message text.
    if let Some(slug) = error["message"].as_str().and_then(|m|
        m.strip_prefix("The '").and_then(|m|
            m.strip_suffix("' model is not supported when using Codex with a ChatGPT account."))) {
        if !slug.is_empty() && slug.len() <= 128 &&
            slug.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-:/".contains(&b)) {
            return "model_rejected";
        }
    }
    fallback
}

fn start_params(model: Option<&str>) -> Value {
    let mut v = json!({
        "modelProvider":"openai", "approvalPolicy":"never","sandbox":"read-only",
        "isolatedDynamicTools":true,"ephemeral":true,"dynamicTools":[],
        "environments":[],"selectedCapabilityRoots":[],"useSearchMcp":false,
        "allowProviderModelFallback":false,
        "baseInstructions":"You are the conversational assistant in WinkTerm. Respond directly in the user's language.",
        "developerInstructions":"This is a text-only conversation. The input contains the conversation transcript. Answer the last user message. There are no tools, project files or terminal access."
    });
    if let Some(m) = model {
        v["model"] = json!(m);
    }
    v
}

fn opaque_id(v: &Value) -> R<&str> {
    v.as_str()
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 128
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-.:".contains(&b))
        })
        .ok_or(BAD)
}
fn check_start<'a>(r: &'a Value, model: Option<&str>) -> R<&'a str> {
    let t = &r["thread"];
    if r["isolatedDynamicTools"] != true
        || r["approvalPolicy"] != "never"
        || r["modelProvider"] != "openai"
        || r["sandbox"]["type"] != "readOnly"
        || r["sandbox"]["networkAccess"].as_bool() != Some(false)
        || !r["instructionSources"]
            .as_array()
            .is_some_and(Vec::is_empty)
        || t["ephemeral"] != true
        || !t["turns"].as_array().is_some_and(Vec::is_empty)
        || t["modelProvider"] != "openai"
        || !t["projectId"].is_null()
        || t.get("environments")
            .is_some_and(|e| !e.is_null() && !e.as_array().is_some_and(Vec::is_empty))
    {
        return Err("isolation_mismatch");
    }
    if model.is_some_and(|m| r["model"].as_str() != Some(m)) {
        return Err("model_mismatch");
    }
    opaque_id(&t["id"])
}

struct Wire<I, O> {
    input: I,
    output: BufReader<O>,
    used: usize,
    events: usize,
    reason: &'static str,
}
impl<I: AsyncWrite + Unpin, O: AsyncRead + Unpin> Wire<I, O> {
    fn new(input: I, output: O) -> Self {
        Self {
            input,
            output: BufReader::new(output),
            used: 0,
            events: 0,
            reason: "protocol_error",
        }
    }
    async fn send(&mut self, msg: Value) -> R<()> {
        let mut bytes = serde_json::to_vec(&msg).map_err(|_| BAD)?;
        bytes.push(b'\n');
        if self.input.write_all(&bytes).await.is_err() || self.input.flush().await.is_err() {
            self.reason = "process_io";
            return Err(BAD);
        }
        Ok(())
    }
    async fn read(&mut self) -> R<Value> {
        self.read_expected(None).await
    }
    async fn read_expected(&mut self, expected: Option<u64>) -> R<Value> {
        self.events += 1;
        if self.events > MAX_EVENTS {
            return Err(BAD);
        }
        let mut line = Vec::new();
        loop {
            let chunk = match self.output.fill_buf().await {
                Ok(chunk) if !chunk.is_empty() => chunk,
                _ => {
                    self.reason = "process_io";
                    return Err(BAD);
                }
            };
            let lf = chunk.iter().position(|c| *c == b'\n');
            let count = lf.unwrap_or(chunk.len());
            self.used += count + usize::from(lf.is_some());
            if line.len() + count > MAX_LINE || self.used > MAX_TOTAL {
                return Err(BAD);
            }
            line.extend_from_slice(&chunk[..count]);
            self.output.consume(count + usize::from(lf.is_some()));
            if lf.is_some() {
                break;
            }
        }
        let msg: Value = serde_json::from_slice(&line).map_err(|_| BAD)?;
        if !msg.is_object()
            || (msg.get("method").is_some() && msg.get("id").is_some())
        {
            return Err(BAD);
        }
        if let Some(error) = msg.get("error") {
            // Only a valid, correlated error response may classify a provider
            // rejection. Stale/unsolicited responses remain protocol errors.
            if expected.is_some() && msg["id"].as_u64() == expected
                && msg.get("result").is_none() && msg.get("method").is_none()
                && error["code"].as_i64().is_some() && error["message"].as_str().is_some()
            {
                self.reason = provider_reason(error, "rpc_error");
            }
            return Err(BAD);
        }
        Ok(msg)
    }
    async fn response(&mut self, id: u64, thread: Option<&str>, account_checked: bool) -> R<Value> {
        loop {
            let msg = self.read_expected(Some(id)).await?;
            if let Some(actual) = msg.get("id") {
                if actual.as_u64() != Some(id) {
                    return Err(BAD);
                }
                return msg
                    .get("result")
                    .filter(|v| v.is_object())
                    .cloned()
                    .ok_or(BAD);
            }
            if !info(&msg, thread, account_checked)? {
                self.reason = "unknown_notification";
                return Err(BAD);
            }
        }
    }
}

fn info(msg: &Value, thread: Option<&str>, account_checked: bool) -> R<bool> {
    let p = &msg["params"];
    match msg["method"].as_str().ok_or(BAD)? {
        "account/updated" if account_checked => Err("changed"),
        "account/updated"
        | "account/rateLimits/updated"
        | "warning"
        | "configWarning"
        | "deprecationNotice"
        | "skills/changed"
        | "app/list/updated"
        | "remoteControl/status/changed" => Ok(true),
        "thread/started" if thread.is_some() && p["thread"]["id"].as_str() == thread => Ok(true),
        "thread/status/changed" | "thread/tokenUsage/updated" | "thread/readState/changed"
            if thread.is_some() && p["threadId"].as_str() == thread =>
        {
            Ok(true)
        }
        _ => Ok(false),
    }
}
struct Output {
    answer: Option<(String, String)>,
}
impl Output {
    fn item(&mut self, item: &Value, finished: bool) -> R<()> {
        let id = opaque_id(&item["id"])?;
        match item["type"].as_str().ok_or(BAD)? {
            "userMessage" | "reasoning" => Ok(()), // Never expose reasoning text or reflected prompts.
            "agentMessage" => {
                if !finished {
                    return Ok(());
                }
                // Commentary, asynchronous updates and partial answers aren't final responses.
                if matches!(
                    item["phase"].as_str(),
                    Some("commentary" | "partial_answer")
                ) {
                    return Ok(());
                }
                if !item["phase"].is_null() && item["phase"] != "final_answer" {
                    return Err(BAD);
                }
                if !item["delivery"].is_null()
                    || !item["moderation"].is_null()
                        && (item["moderation"]["moderated"] == true
                            || matches!(
                                item["moderation"]["display"]["mode"].as_str(),
                                Some("hide" | "block")
                            ))
                {
                    return Err(BAD);
                }
                let text = item["text"]
                    .as_str()
                    .filter(|s| s.len() <= MAX_ANSWER && !s.contains('\0'))
                    .ok_or(BAD)?;
                if text.trim().is_empty() {
                    return Err("no_final_text");
                }
                if let Some((prev_id, prev)) = &self.answer {
                    // The turn snapshot can repeat the completed item; conflicting copies fail closed.
                    if prev_id != id || prev != text {
                        return Err(BAD);
                    }
                } else {
                    self.answer = Some((id.to_owned(), text.to_owned()));
                }
                Ok(())
            }
            _ => Err(BAD),
        }
    }
    fn turn_items(&mut self, turn: &Value, finished: bool) -> R<()> {
        for item in turn["items"].as_array().ok_or(BAD)? {
            self.item(item, finished)?;
        }
        Ok(())
    }
}

type Binding = std::sync::Arc<std::sync::Mutex<Option<[u8; 32]>>>;
fn bind_account(session: &Value, binding: &Binding) -> R<()> {
    use sha2::{Digest, Sha256};
    let fields = [
        &session["userId"],
        &session["workspaceRouting"]["chatgptAccountId"],
        &session["account"]["email"],
        &session["account"]["workspaceName"],
    ];
    let mut digest = Sha256::new();
    let mut identified = false;
    for (i, field) in fields.iter().enumerate() {
        if field.is_null() {
            digest.update([0]);
            continue;
        }
        let raw = field
            .as_str()
            .filter(|s| s.len() <= 1024 && !s.chars().any(char::is_control))
            .ok_or(BAD)?;
        if (i == 0 || i == 2) && !raw.trim().is_empty() {
            identified = true
        }
        digest.update([1]);
        digest.update((raw.len() as u32).to_be_bytes());
        digest.update(raw.as_bytes());
    }
    if !identified {
        return Err("login_required");
    }
    let fingerprint: [u8; 32] = digest.finalize().into();
    let mut pinned = binding.lock().map_err(|_| BAD)?;
    if pinned.as_ref().is_some_and(|f| f != &fingerprint) {
        return Err("changed");
    }
    *pinned = Some(fingerprint);
    Ok(())
}
async fn conversation<I: AsyncWrite + Unpin, O: AsyncRead + Unpin>(
    input: I,
    output: O,
    model: Option<&str>,
    transcript: String,
    binding: &Binding,
) -> ChatResult {
    let mut wire = Wire::new(input, output);
    let mut stage = "initialize";
    let result = conversation_inner(&mut wire, &mut stage, model, transcript, binding).await;
    result.map_err(|error| match error {
        "login_required" | "changed" => ChatFailure::state(error),
        "isolation_mismatch" | "model_mismatch" | "no_final_text" => ChatFailure::failed(stage, error),
        _ => ChatFailure::failed(stage, wire.reason),
    })
}
async fn conversation_inner<I: AsyncWrite + Unpin, O: AsyncRead + Unpin>(
    wire: &mut Wire<I,O>,
    stage: &mut &'static str,
    model: Option<&str>,
    transcript: String,
    binding: &Binding,
) -> R<String> {
    wire.send(json!({"id":1,"method":"initialize","params":{"clientInfo":{"name":"winkterm_chat","title":"WinkTerm Chat","version":"1.0"},"capabilities":{"experimentalApi":true,"explicitGatewayOauth":true}}})).await?;
    wire.response(1, None, false).await?;
    wire.send(json!({"method":"initialized"})).await?;
    *stage = "account";
    wire.send(json!({"id":2,"method":"account/read","params":{"refreshToken":false}}))
        .await?;
    let acct = wire.response(2, None, false).await?;
    if acct["account"]["type"] != "chatgpt" || acct["requiresOpenaiAuth"] != true {
        return Err("login_required");
    }
    bind_account(&acct, binding)?;
    drop(acct);
    *stage = "thread_start";
    wire.send(json!({"id":3,"method":"thread/start","params":start_params(model)}))
        .await?;
    let session = wire.response(3, None, true).await?;
    let thread = check_start(&session, model)?.to_owned();
    drop(session);
    // The transcript crosses the vendor boundary only AFTER positive isolation acknowledgement.
    *stage = "turn_start";
    wire.send(json!({"id":4,"method":"turn/start","params":{"threadId":thread,"input":[{"type":"text","text":transcript}]}})).await?;
    // The app-server publishes events independently of the RPC reply. Buffer only
    // recognizable, bounded notifications and validate the eventual server turn ID
    // before interpreting them; do not trust an event to choose the turn ID.
    let mut early = std::collections::VecDeque::new();
    let before = wire.used;
    let r = loop {
        let msg = wire.read_expected(Some(4)).await?;
        if let Some(id) = msg.get("id") {
            if id.as_u64() != Some(4) {
                return Err(BAD);
            }
            break msg
                .get("result")
                .filter(|v| v.is_object())
                .cloned()
                .ok_or(BAD)?;
        }
        if info(&msg, Some(&thread), true)? {
            continue;
        }
        let m = msg["method"].as_str().ok_or(BAD)?;
        if !matches!(
                m,
                "turn/started"
                    | "turn/completed"
                    | "item/started"
                    | "item/completed"
                    | "item/agentMessage/delta"
                    | "item/reasoning/textDelta"
                    | "item/reasoning/summaryPartAdded"
                    | "item/reasoning/summaryTextDelta"
                    | "error"
            ) {
            wire.reason = "unknown_notification";
            return Err(BAD);
        }
        if msg["params"]["threadId"] != thread || early.len() >= 64 || wire.used - before > 128 * 1024 {
            return Err(BAD);
        }
        early.push_back(msg);
    };
    let turn = opaque_id(&r["turn"]["id"])?.to_owned();
    if r["turn"]["status"] != "inProgress" {
        if r["turn"]["status"] == "failed" {
            wire.reason = provider_reason(&r["turn"]["error"], "provider_turn_failed");
        }
        return Err(BAD);
    }
    *stage = "turn_reply";
    let mut output = Output { answer: None };
    output.turn_items(&r["turn"], false)?;
    loop {
        let msg = match early.pop_front() {
            Some(v) => v,
            None => wire.read().await?,
        };
        if msg.get("id").is_some() {
            return Err(BAD);
        }
        if info(&msg, Some(&thread), true)? {
            continue;
        }
        let p = &msg["params"];
        let method = msg["method"].as_str().ok_or(BAD)?;
        if !matches!(method, "turn/started" | "turn/completed" | "item/started" | "item/completed"
            | "item/agentMessage/delta" | "item/reasoning/textDelta" | "item/reasoning/summaryPartAdded"
            | "item/reasoning/summaryTextDelta" | "error") {
            wire.reason = "unknown_notification";
            return Err(BAD);
        }
        if p["threadId"] != thread {
            return Err(BAD);
        }
        match method {
            "turn/started" | "turn/completed" => {
                let t = &p["turn"];
                if t["id"] != turn {
                    return Err(BAD);
                }
                if msg["method"] == "turn/completed" {
                    if !early.is_empty() || t["status"] != "completed" || !t["error"].is_null() {
                        if t["status"] == "failed" && t["error"].is_object() {
                            wire.reason = provider_reason(&t["error"], "provider_turn_failed");
                        } else if t["status"] == "failed" {
                            wire.reason = "provider_turn_failed";
                        }
                        return Err(BAD);
                    }
                    output.turn_items(t, true)?;
                    return output.answer.map(|(_, s)| s).ok_or("no_final_text");
                }
                if t["status"] != "inProgress" {
                    return Err(BAD);
                }
                output.turn_items(t, false)?;
            }
            "item/started" | "item/completed" if p["turnId"] == turn => {
                output.item(&p["item"], msg["method"] == "item/completed")?
            }
            "item/agentMessage/delta"
            | "item/reasoning/textDelta"
            | "item/reasoning/summaryPartAdded"
            | "item/reasoning/summaryTextDelta"
                if p["turnId"] == turn => {} // discard deltas; final item is authoritative
            "error" if p["turnId"] == turn && p["willRetry"].is_boolean() && p["error"].is_object() => {
                wire.reason = provider_reason(&p["error"], "provider_turn_failed");
                return Err(BAD);
            }
            _ => return Err(BAD),
        }
    }
}

#[cfg(unix)]
pub(crate) async fn chat_process(
    mut group: super::GroupChild,
    model: Option<String>,
    transcript: String,
    mut cancel: tokio::sync::oneshot::Receiver<()>,
    binding: Binding,
) -> ChatResult {
    // A fresh process hosts exactly one turn. On stop, terminate the pinned group (no
    // other conversations/agents share it); do not wait for a remote interrupt acknowledgement.
    let result = match (group.child.stdin.take(), group.child.stdout.take()) {
        (Some(input), Some(out)) => {
            let stderr = group.child.stderr.take();
            let bounded_stderr = async move {
                if let Some(pipe) = stderr {
                    let mut limited = pipe.take((super::MAX_PIPE_BYTES + 1) as u64);
                    let n = tokio::io::copy(&mut limited, &mut tokio::io::sink())
                        .await
                        .map_err(|_| ChatFailure::failed("process", "process_io"))?;
                    if n > super::MAX_PIPE_BYTES as u64 {
                        return Err(ChatFailure::failed("process", "process_io"));
                    }
                }
                std::future::pending::<ChatResult>().await
            };
            tokio::select! {biased;
                _=&mut cancel=>Err(ChatFailure::state("cancelled")),
                v=bounded_stderr=>v,
                v=tokio::time::timeout(Duration::from_secs(120),conversation(input,out,model.as_deref(),transcript,&binding))=>v.unwrap_or(Err(ChatFailure::state("timeout")))
            }
        }
        _ => Err(ChatFailure::failed("process", "process_io")),
    };
    let cleaned = super::cleanup_group(&group).await;
    group.armed = false;
    if cleaned.is_err() {
        let _ = group.child.start_kill();
    }
    let reaped = group.child.wait().await;
    if cleaned.is_err() || reaped.is_err() {
        Err(ChatFailure::state("cleanup_failed"))
    } else {
        result
    }
}
#[cfg(windows)]
pub(crate) async fn chat_process(
    mut group: crate::ai_windows_exec::WindowsCodexChild,
    model: Option<String>,
    transcript: String,
    mut cancel: tokio::sync::oneshot::Receiver<()>,
    binding: Binding,
) -> ChatResult {
    let result = match group.take_pipes() {
        Some((input,out,stderr)) => {
            let bounded_stderr = async move {
                let mut limited=stderr.take((super::MAX_PIPE_BYTES+1) as u64);
                let n=tokio::io::copy(&mut limited,&mut tokio::io::sink()).await.map_err(|_|ChatFailure::failed("process", "process_io"))?;
                if n > super::MAX_PIPE_BYTES as u64 {return Err(ChatFailure::failed("process", "process_io"))}
                std::future::pending::<ChatResult>().await
            };
            tokio::select! {biased;
                _=&mut cancel=>Err(ChatFailure::state("cancelled")),
                v=bounded_stderr=>v,
                v=tokio::time::timeout(Duration::from_secs(120),conversation(input,out,model.as_deref(),transcript,&binding))=>v.unwrap_or(Err(ChatFailure::state("timeout")))
            }
        }
        None=>Err(ChatFailure::failed("process", "process_io")),
    };
    if group.cleanup().await.is_err() {Err(ChatFailure::state("cleanup_failed"))} else {result}
}
#[cfg(test)]
mod tests {
    use super::*;
    pub(super) fn ready() -> Value {
        json!({"isolatedDynamicTools":true,"instructionSources":[],"approvalPolicy":"never",
            "sandbox":{"type":"readOnly","networkAccess":false},"model":"gpt-example","modelProvider":"openai",
            "thread":{"id":"abc","ephemeral":true,"modelProvider":"openai","turns":[]}})
    }
    #[test]
    fn requires_empty_toolset_explicit_ack_and_matched_model_before_user_text() {
        let request = start_params(Some("gpt-example"));
        assert_eq!(request["isolatedDynamicTools"], true);
        assert_eq!(request["dynamicTools"], json!([]));
        assert_eq!(request["ephemeral"], true);
        assert_eq!(check_start(&ready(), Some("gpt-example")), Ok("abc"));
        for (key, bad) in [
            ("isolatedDynamicTools", Value::Null),
            ("isolatedDynamicTools", json!(false)),
            ("instructionSources", json!(["private-project"])),
            ("modelProvider", json!("other")),
            ("approvalPolicy", json!("on-request")),
            ("sandbox", json!({"type":"workspaceWrite"})),
        ] {
            let mut v = ready();
            v[key] = bad;
            assert!(check_start(&v, None).is_err());
        }
        assert!(check_start(&ready(), Some("other")).is_err());
    }
}

#[cfg(test)]
mod boundary_tests {
    use super::*;
    fn account(email: &str) -> Value {
        json!({"requiresOpenaiAuth":true,"account":{"type":"chatgpt","email":email,"workspaceName":"Synthetic"}})
    }
    #[test]
    fn account_switch_fails_before_reusing_transcript() {
        let b = Binding::default();
        assert!(bind_account(&account("one@example.invalid"), &b).is_ok());
        assert!(bind_account(&account("one@example.invalid"), &b).is_ok());
        assert_eq!(
            bind_account(&account("two@example.invalid"), &b),
            Err("changed")
        );
        assert!(bind_account(&account(""), &Binding::default()).is_err());
    }
}

#[cfg(test)]
mod protocol_tests {
    use super::*;
    fn resp(id: u64, result: Value) -> Value {
        json!({"id":id,"result":result})
    }
    fn msg(m: &str, p: Value) -> Value {
        json!({"method":m,"params":p})
    }
    fn trace() -> Vec<Value> {
        vec![
            resp(1, json!({})),
            resp(
                2,
                json!({"requiresOpenaiAuth":true,"account":{"type":"chatgpt","email":"fixture@example.invalid","planType":"plus"}}),
            ),
            resp(3, super::tests::ready()),
            resp(
                4,
                json!({"turn":{"id":"t","items":[],"status":"inProgress"}}),
            ),
            msg(
                "item/completed",
                json!({"threadId":"abc","turnId":"t","item":{"id":"r","type":"reasoning","text":"not-for-display"}}),
            ),
            msg(
                "item/completed",
                json!({"threadId":"abc","turnId":"t","item":{"id":"a","type":"agentMessage","phase":"final_answer","text":"OK"}}),
            ),
            msg(
                "turn/completed",
                json!({"threadId":"abc","turn":{"id":"t","status":"completed","items":[]}}),
            ),
        ]
    }
    async fn replay(events: Vec<Value>) -> (ChatResult, String) {
        let incoming = events
            .into_iter()
            .map(|e| format!("{e}\n"))
            .collect::<String>();
        let mut sent = Vec::new();
        let reply = conversation(
            &mut sent,
            incoming.as_bytes(),
            Some("gpt-example"),
            "canary-transcript".into(),
            &Binding::default(),
        )
        .await;
        (reply, String::from_utf8(sent).unwrap())
    }
    #[tokio::test]
    async fn no_transcript_before_positive_isolation_and_subscription() {
        for (index, key, value) in [
            (2, "isolatedDynamicTools", json!(false)),
            (2, "modelProvider", json!("other")),
            (1, "account", Value::Null),
            (1, "account", json!({"type":"apiKey"})),
        ] {
            let mut events = trace();
            events[index]["result"][key] = value;
            let (r, s) = replay(events).await;
            assert!(r.is_err());
            assert!(!s.contains("canary-transcript"));
        }
        let (r, s) = replay(trace()).await;
        assert_eq!(r, Ok("OK".into()));
        assert!(s.contains("canary-transcript"));
        assert!(!s.contains("not-for-display"));
    }
    #[tokio::test]
    async fn denies_unknown_tools_wrong_ids_approvals_and_hidden_outputs() {
        for index in 0..7 {
            let mut e = trace();
            match index {
                0 => e[4]["params"]["item"]["type"] = json!("commandExecution"),
                1 => e[5]["params"]["turnId"] = json!("different"),
                2 => e[5]["params"]["threadId"] = json!("different"),
                3 => {
                    e[4] = json!({"method":"item/commandExecution/requestApproval","id":27,"params":{}})
                }
                4 => e[5]["params"]["item"]["phase"] = json!("commentary"),
                5 => e[6]["params"]["turn"]["status"] = json!("interrupted"),
                _ => e[5]["params"]["item"]["moderation"] = json!({"moderated":true}),
            };
            assert_eq!(replay(e).await.0.unwrap_err().state, BAD, "case {index}");
        }
    }
    #[tokio::test]
    async fn bounded_race_safe_early_turn_events_wait_for_actual_turn_id() {
        let mut events = trace();
        events.swap(3, 4);
        assert_eq!(replay(events).await.0, Ok("OK".into()));
        let mut stale = trace();
        stale.swap(3, 5);
        stale[3]["params"]["turnId"] = json!("not-t");
        assert!(replay(stale).await.0.is_err());
    }
    #[tokio::test]
    async fn diagnoses_only_fixed_stage_and_reason_without_raw_provider_data() {
        let secret = "private-canary /home/private";
        for (index, error, stage, reason, sent_text) in [
            (0, json!({"code":-32000,"message":secret}), "initialize", "rpc_error", false),
            (1, json!({"code":-32000,"message":secret}), "account", "rpc_error", false),
            (2, json!({"code":-32000,"message":secret}), "thread_start", "rpc_error", false),
            (2, json!({"code":-32000,"message":secret,"data":{"code":"model_not_found"}}), "thread_start", "model_rejected", false),
            (3, json!({"code":-32000,"message":secret}), "turn_start", "rpc_error", true),
            (3, json!({"code":-32000,"message":secret,"data":{"codexErrorInfo":"usageLimitExceeded"}}), "turn_start", "quota_or_rate_limit", true),
        ] {
            let mut e = trace();
            e[index] = json!({"id":index+1,"error":error});
            let (result,sent) = replay(e).await;
            let failure=result.unwrap_err();
            assert_eq!(failure,ChatFailure::failed(stage,reason));
            assert!(!format!("{failure:?}").contains(secret));
            assert_eq!(sent.contains("canary-transcript"),sent_text);
            assert!(!sent.contains(secret));
        }
        for (index, method, params, stage, reason) in [
            (2, "new/unknown", json!({}), "thread_start", "unknown_notification"),
            (4, "error", json!({"threadId":"abc","turnId":"t","willRetry":false,
                "error":{"message":secret,"codexErrorInfo":{"responseStreamDisconnected":{"httpStatusCode":null}}}}), "turn_reply", "connection_failed"),
            (4, "error", json!({"threadId":"abc","turnId":"t","willRetry":false,
                "error":{"message":secret,"codexErrorInfo":"rateLimitExceeded"}}), "turn_reply", "quota_or_rate_limit"),
            (4, "error", json!({"threadId":"abc","turnId":"t","willRetry":false,
                "error":{"message":"The 'gpt-example' model is not supported when using Codex with a ChatGPT account."}}), "turn_reply", "model_rejected"),
            (4, "error", json!({"threadId":"abc","turnId":"other","willRetry":false,
                "error":{"message":secret,"codexErrorInfo":"modelNotFound"}}), "turn_reply", "protocol_error"),
            (4, "new/unknown", json!({"threadId":"abc","turnId":"t"}), "turn_reply", "unknown_notification"),
        ] {
            let mut e=trace();
            e[index]=msg(method,params);
            assert_eq!(replay(e).await.0,Err(ChatFailure::failed(stage,reason)));
        }
        let mut mismatch=trace();
        mismatch[2]["result"]["model"]=json!("other-model");
        let (result,sent)=replay(mismatch).await;
        assert_eq!(result,Err(ChatFailure::failed("thread_start","model_mismatch")));
        assert!(!sent.contains("canary-transcript"));
        let mut missing=trace();
        missing[5]["params"]["item"]["phase"]=json!("commentary");
        assert_eq!(replay(missing).await.0,Err(ChatFailure::failed("turn_reply","no_final_text")));
        let mut stale=trace();
        stale[2]=json!({"id":99,"error":{"code":-32000,"message":secret,"data":{"code":"model_not_found"}}});
        assert_eq!(replay(stale).await.0, Err(ChatFailure::failed("thread_start","protocol_error")));
        let mut failed=trace();
        failed[6]["params"]["turn"]["status"]=json!("failed");
        failed[6]["params"]["turn"]["error"]=json!({"message":secret,"codexErrorInfo":"modelNotFound"});
        assert_eq!(replay(failed).await.0,Err(ChatFailure::failed("turn_reply","model_rejected")));
    }
    #[tokio::test]
    async fn early_error_waits_for_actual_turn_id() {
        let mut e=trace();
        e[4]=msg("error",json!({"threadId":"abc","turnId":"t","willRetry":true,
            "error":{"message":"hidden","codexErrorInfo":"modelNotFound"}}));
        e.swap(3,4);
        assert_eq!(replay(e.clone()).await.0,Err(ChatFailure::failed("turn_reply","model_rejected")));
        e[3]["params"]["turnId"]=json!("wrong");
        assert_eq!(replay(e).await.0,Err(ChatFailure::failed("turn_reply","protocol_error")));
    }
    #[tokio::test]
    async fn line_and_answer_bounds_are_fail_closed() {
        let mut e = trace();
        e[5]["params"]["item"]["text"] = json!("x".repeat(MAX_ANSWER + 1));
        assert!(replay(e).await.0.is_err());
        let mut e = trace();
        e[4]["params"]["item"]["text"] = json!("x".repeat(MAX_LINE));
        assert!(replay(e).await.0.is_err());
    }
}
