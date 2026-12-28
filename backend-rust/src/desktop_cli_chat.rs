//! A separate text conversation; never the user's current terminal or repository.
use super::*;
use serde::Serialize;
use std::time::Instant;

pub(super) fn capability(provider: Provider, binary: Option<&Binary>) -> &'static str {
    if !provider.chat_supported() {
        return "unsupported_platform";
    }
    match provider {
        Provider::Claude => "official_cli_only",
        Provider::Cursor => "no_tool_boundary",
        Provider::Codex => match binary {
            Some(b) if b.version == "codex-cli 0.180.0" => "text_only",
            Some(_) => "no_tool_boundary",
            None => "unverified",
        },
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Message {
    role: String,
    content: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Request {
    provider: Provider,
    selection: Uuid,
    model: String,
    messages: Vec<Message>,
    confirmed: bool,
}

fn transcript(messages: &[Message]) -> Option<String> {
    if messages.is_empty() || messages.len() > 8 || messages.len() % 2 == 0 {
        return None;
    }
    let mut total = 0usize;
    for (i, m) in messages.iter().enumerate() {
        if m.role != if i % 2 == 0 { "user" } else { "assistant" } || !valid_prompt(&m.content) {
            return None;
        }
        total = total.checked_add(m.content.len())?;
    }
    if total > MAX_PROMPT {
        return None;
    }
    if messages.len() == 1 {
        return Some(messages[0].content.clone());
    }
    // No system role, terminal scrollback, hidden context or repository.
    serde_json::to_string(messages).ok().map(|v|format!("Continue this conversation; reply to the final user message. Conversation in chronological JSON:\n{v}"))
}

pub(super) struct ChatRecord {
    id: Uuid,
    state: &'static str,
    answer: Option<String>,
    failure_stage: Option<&'static str>,
    failure_reason: Option<&'static str>,
    cancel: Option<oneshot::Sender<()>>,
    created: Instant,
}
impl ChatRecord {
    pub(super) fn busy(&self) -> bool {
        active(self.state)
    }
    pub(super) fn view(&self) -> Value {
        json!({"id":self.id,"mode":"text_chat","state":self.state,"answer":self.answer,
            "failure_stage":self.failure_stage,"failure_reason":self.failure_reason})
    }
    pub(super) fn stop(&mut self) -> Value {
        if let Some(tx) = self.cancel.take() {
            self.state = "cancelling";
            let _ = tx.send(());
        }
        self.view()
    }
}
fn active(state: &str) -> bool {
    matches!(state, "running" | "cancelling" | "cleanup_failed")
}

#[cfg(any(unix,windows))]
pub(super) fn disposable_cwd(dir: &Path) -> anyhow::Result<PathBuf> {
    // Login was deliberately staged by the operator, but local overrides
    // must not redirect a provider or install startup hooks. Inspect only
    // presence of known configuration paths; do not inspect any secret.
    for p in [
        "codex/config.toml",
        "codex/managed_config.toml",
        "codex/hooks.json",
        "codex/config.d",
        "home/.codex",
        "home/.config/codex",
        "config/codex",
    ] {
        anyhow::ensure!(
            matches!(std::fs::symlink_metadata(dir.join(p)),Err(e) if e.kind()==std::io::ErrorKind::NotFound),
            "Unsafe configuration"
        );
    }
    let cwd = dir.join("tmp").join(format!("chat-{}", Uuid::new_v4()));
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new().mode(0o700).create(&cwd)?;
        Ok(cwd)
    }
    #[cfg(windows)]
    { Ok(crate::ai_windows_exec::prepare_private_directory(&cwd)?) }
}

pub(super) async fn start(
    State(state): State<AppState>,
    headers: HeaderMap,
    ext: Ext,
    Json(req): Json<Request>,
) -> Result<Json<Value>, Response> {
    let engine = context(&state, &headers, ext).await?;
    if !req.confirmed || !(req.model == VENDOR_DEFAULT || valid_model(&req.model)) {
        return Err(invalid());
    }
    let text = transcript(&req.messages).ok_or_else(invalid)?;
    #[cfg(not(any(unix,windows)))]
    {
        let _ = (engine, text);
        Err(unsupported())
    }
    #[cfg(any(unix,windows))]
    {
        let mut r = engine.lock();
        if !req.provider.chat_supported() || req.provider != Provider::Codex {
            return Err(unsupported());
        }
        let b = r
            .binaries
            .get(&req.provider)
            .filter(|b| b.identity.valid() && b.selection == req.selection)
            .cloned()
            .ok_or_else(conflict)?;
        if capability(req.provider, Some(&b)) != "text_only" {
            return Err(unsupported());
        }
        if r.catalog_active || r.account.as_ref().is_some_and(|a|a.active()) || r.chats.values().any(|t| active(t.state)) {
            return Err(conflict());
        }
        if r.chats.len() >= MAX_RECORDS {
            let old = r
                .chats
                .iter()
                .min_by_key(|(_, v)| v.created)
                .map(|(id, _)| *id)
                .ok_or_else(conflict)?;
            r.chats.remove(&old);
        }
        let dir = engine.provider_dir(req.provider).map_err(|_| invalid())?;
        let cwd = disposable_cwd(&dir).map_err(|_| conflict())?;
        #[cfg(unix)]
        let group = {
        let mut cmd = command(&b.identity.path, &dir, &cwd);
        cmd.args([
            "app-server",
            "--listen",
            "stdio://",
            "--disable",
            "hooks",
            "-c",
            "analytics.enabled=false",
            "-c",
            "model_provider=\"openai\"",
            "-c",
            "cli_auth_credentials_store=\"file\"",
        ])
        .stderr(std::process::Stdio::null());
        match crate::ai_local_exec::spawn_group(cmd) {
            Ok(g) => g,
            Err(_) => {
                let _ = std::fs::remove_dir(&cwd);
                return Err(conflict());
            }
        }};
        #[cfg(windows)]
        let group=match crate::ai_windows_exec::spawn_codex_app_server(&b.identity.path,&dir,&cwd) {
            Ok(g)=>g,
            Err(_)=>{let _=std::fs::remove_dir(&cwd);return Err(conflict())}
        };
        if !b.identity.valid() {
            drop(group);
            let _ = std::fs::remove_dir(&cwd);
            return Err(conflict());
        }
        let id = Uuid::new_v4();
        let (tx, rx) = oneshot::channel();
        let chat = ChatRecord {
            id,
            state: "running",
            answer: None,
            failure_stage: None,
            failure_reason: None,
            cancel: Some(tx),
            created: Instant::now(),
        };
        let initial = chat.view();
        r.chats.insert(id, chat);
        drop(r);
        let model = (req.model != VENDOR_DEFAULT).then_some(req.model);
        tokio::spawn(async move {
            let outcome = crate::ai_local_exec::desktop_codex_rpc::chat_process(
                group,
                model,
                text,
                rx,
                b.chat_account.clone(),
            )
            .await;
            // Never remove recursively or unlink files produced by third parties.
            let _ = std::fs::remove_dir(&cwd);
            let mut r = engine.lock();
            let valid = b.identity.valid()
                && r.binaries
                    .get(&Provider::Codex)
                    .is_some_and(|v| v.selection == b.selection);
            // A definitive account failure invalidates the short UI status cache.
            // The next focus or sidebar request must perform a fresh official read.
            if valid && matches!(&outcome, Err(e) if matches!(e.state,"changed"|"login_required"))
                && !r.account.as_ref().is_some_and(|a|a.active()) { r.account = None; }
            if let Some(chat) = r.chats.get_mut(&id) {
                chat.cancel = None;
                match outcome {
                    Err(e) if e.state == "cleanup_failed" => chat.state = "cleanup_failed",
                    _ if !valid => chat.state = "changed",
                    _ if chat.state == "cancelling" => chat.state = "cancelled",
                    Ok(s) => {
                        chat.state = "completed";
                        chat.answer = Some(s)
                    }
                    Err(e) => {
                        chat.state = e.state;
                        if e.state == "failed" {
                            chat.failure_stage = e.stage;
                            chat.failure_reason = e.reason;
                        }
                    }
                }
            }
        });
        Ok(Json(initial))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn m(role: &str, content: &str) -> Message {
        Message {
            role: role.into(),
            content: content.into(),
        }
    }
    #[test]
    fn validates_transcripts_before_cli() {
        assert_eq!(transcript(&[m("user", "hello")]).unwrap(), "hello");
        assert!(transcript(&[m("system", "secret")]).is_none());
        assert!(transcript(&[m("assistant", "leak"), m("user", "hi")]).is_none());
        assert!(
            transcript(&[m("user", "a"), m("assistant", "b"), m("user", "follow")])
                .unwrap()
                .contains("follow")
        );
        assert!(transcript(&[m("user", &"界".repeat(3000))]).is_none());
        assert!(transcript(&[m("user", "foo\0bar")]).is_none());
    }
}
