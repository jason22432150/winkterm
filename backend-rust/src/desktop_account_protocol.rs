use super::{bind_account, info, Binding, Wire};
use serde_json::{json, Value};
use tokio::io::{AsyncRead, AsyncWrite};

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
    const GOOD:&str="https://auth.openai.com/oauth/authorize?redirect_uri=http%3A%2F%2F127.0.0.1%3A1455%2Fauth%2Fcallback&response_type=code&code_challenge_method=S256&code_challenge=xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx&state=opaque&client_id=test";
    #[test]
    fn opens_only_official_pkce_loopback_flow() {
        assert!(valid_url(GOOD));
        for bad in [
            GOOD.replace("auth.openai.com", "auth.openai.com.invalid"),
            GOOD.replace("127.0.0.1", "192.168.1.1"),
            GOOD.replace("response_type=code", "response_type=token"),
            GOOD.replace("S256", "plain"),
            format!("{}&redirect_uri=http://evil", GOOD),
            GOOD.replace("https://", "https://user@"),
            format!("{}#fragment", GOOD),
        ] {
            assert!(!valid_url(&bad));
        }
    }
    async fn replay(
        messages: Vec<Value>,
        start: bool,
        binding: Binding,
    ) -> (Result<&'static str, &'static str>, Vec<String>, Vec<String>) {
        let (up, ours) = tokio::io::duplex(65000);
        let (ourout, srv) = tokio::io::duplex(65000);
        let (_, mut sink) = tokio::io::split(up);
        let (mut read, _) = tokio::io::split(srv);
        let (open_tx, mut open_rx) = tokio::sync::mpsc::unbounded_channel();
        let writer = tokio::spawn(async move {
            for value in messages {
                let mut line = serde_json::to_vec(&value).unwrap();
                line.push(b'\n');
                sink.write_all(&line).await.unwrap();
            }
        });
        let result = exchange(ourout, ours, start, &binding, move |u| async move {
            open_tx.send(u).unwrap();
            Ok(())
        })
        .await;
        writer.await.unwrap();
        let mut opened = vec![];
        while let Ok(x) = open_rx.try_recv() {
            opened.push(x)
        }
        let mut lines = BufReader::new(&mut read).lines();
        let mut methods = vec![];
        while let Some(line) = lines.next_line().await.unwrap() {
            methods.push(
                serde_json::from_str::<Value>(&line).unwrap()["method"]
                    .as_str()
                    .unwrap()
                    .into(),
            )
        }
        (result, methods, opened)
    }
    fn init() -> Value {
        json!({"id":1,"result":{}})
    }
    fn account(id: u8, email: Option<&str>) -> Value {
        json!({"id":id,"result":{"account":email.map(|e|json!({"type":"chatgpt","email":e})),"requiresOpenaiAuth":true}})
    }
    #[tokio::test]
    async fn already_connected_and_missing_status_never_start_login() {
        for (email, expected, start) in [
            (Some("x@invalid"), "connected", true),
            (None, "not_connected", false),
        ] {
            let (r, methods, opened) =
                replay(vec![init(), account(2, email)], start, Default::default()).await;
            assert_eq!(r, Ok(expected));
            assert_eq!(methods, ["initialize", "initialized", "account/read"]);
            assert!(opened.is_empty());
        }
    }
    #[tokio::test]
    async fn success_must_match_login_id_and_reread_same_account() {
        let id = "d3be390e-56cc-4b50-bd51-e574e76106a2";
        let base = vec![
            init(),
            account(2, None),
            json!({"id":3,"result":{"type":"chatgpt","loginId":id,"authUrl":GOOD}}),
        ];
        let mut a = base.clone();
        a.extend([
            json!({"method":"account/login/completed","params":{"loginId":id,"success":true}}),
            account(4, Some("owner@invalid")),
        ]);
        let binding = Binding::default();
        let (r, m, o) = replay(a, true, binding.clone()).await;
        assert_eq!(r, Ok("connected"));
        assert_eq!(m.last().unwrap(), "account/read");
        assert_eq!(o.len(), 1);
        let (r, _, o) = replay(
            vec![init(), account(2, Some("other@invalid"))],
            true,
            binding,
        )
        .await;
        assert_eq!(r, Err("changed"));
        assert!(o.is_empty());
        let mut b = base;
        b.push(
            json!({"method":"account/login/completed","params":{"loginId":"bad","success":true}}),
        );
        assert!(replay(b, true, Default::default()).await.0.is_err());
    }
}

/// Accept only the verified CLI's PKCE web flow. Never take a URL from HTTP or JS.
fn valid_url(raw: &str) -> bool {
    if raw.len() > 8192
        || !raw.starts_with("https://auth.openai.com/oauth/authorize?")
        || !raw.is_ascii()
        || raw
            .bytes()
            .any(|b| b.is_ascii_control() || b == b' ' || b == b'\\')
    {
        return false;
    }
    let Ok(url) = reqwest::Url::parse(raw) else {
        return false;
    };
    if url.fragment().is_some()
        || url.host_str() != Some("auth.openai.com")
        || url.path() != "/oauth/authorize"
    {
        return false;
    }
    let mut pairs = std::collections::HashMap::new();
    for (k, v) in url.query_pairs() {
        if pairs.insert(k, v).is_some() {
            return false;
        }
    }
    let param = |k: &str| pairs.get(k).map(|v| v.as_ref()).unwrap_or("");
    let Ok(cb) = reqwest::Url::parse(param("redirect_uri")) else {
        return false;
    };
    cb.scheme() == "http"
        && matches!(cb.host_str(), Some("127.0.0.1" | "localhost"))
        && cb.port().is_some()
        && cb.username().is_empty()
        && cb.password().is_none()
        && cb.query().is_none()
        && cb.fragment().is_none()
        && cb.path() == "/auth/callback"
        && param("response_type") == "code"
        && param("code_challenge_method") == "S256"
        && param("code_challenge").len() == 43
        && !param("client_id").is_empty()
        && !param("state").is_empty()
}
fn classify(r: &Value, binding: &Binding) -> super::R<&'static str> {
    if r["requiresOpenaiAuth"] != true || r.get("account").is_none() {
        return Err("failed");
    }
    if r["account"].is_null() {
        return Ok("not_connected");
    }
    if r["account"]["type"] != "chatgpt" {
        return Err("changed");
    }
    bind_account(r, binding)?;
    Ok("connected")
}
/// No model, project, tool, token-import, callback, or external-token methods.
pub(crate) async fn exchange<I, O, F, Fut>(
    input: I,
    output: O,
    start: bool,
    binding: &Binding,
    open: F,
) -> super::R<&'static str>
where
    I: AsyncWrite + Unpin,
    O: AsyncRead + Unpin,
    F: FnOnce(String) -> Fut,
    Fut: std::future::Future<Output = super::R<()>>,
{
    let mut w = Wire::new(input, output);
    w.send(json!({"id":1,"method":"initialize","params":{"clientInfo":{"name":"winkterm_chat","title":"WinkTerm Chat","version":"1.0"},"capabilities":{"experimentalApi":true,"explicitGatewayOauth":true}}})).await?;
    w.response(1, None, false).await?;
    w.send(json!({"method":"initialized"})).await?;
    w.send(json!({"id":2,"method":"account/read","params":{"refreshToken":true}}))
        .await?;
    let state = classify(&w.response(2, None, false).await?, binding)?;
    if !start || state == "connected" {
        return Ok(state);
    }
    w.send(json!({"id":3,"method":"account/login/start","params":{"type":"chatgpt"}}))
        .await?;
    let r = w.response(3, None, false).await?;
    if r["type"] != "chatgpt" {
        return Err("failed");
    }
    let id = r["loginId"]
        .as_str()
        .and_then(|s| uuid::Uuid::parse_str(s).ok())
        .ok_or("failed")?;
    let url = r["authUrl"]
        .as_str()
        .filter(|s| valid_url(s))
        .ok_or("failed")?
        .to_owned();
    drop(r);
    open(url).await?;
    loop {
        let msg = w.read().await?;
        if msg["method"] == "account/login/completed" {
            let p = &msg["params"];
            if p["loginId"]
                .as_str()
                .and_then(|s| uuid::Uuid::parse_str(s).ok())
                != Some(id)
                || p["success"] != true
            {
                return Err("failed");
            }
            break;
        }
        if !info(&msg, None, false)? {
            return Err("failed");
        }
    }
    w.send(json!({"id":4,"method":"account/read","params":{"refreshToken":false}}))
        .await?;
    match classify(&w.response(4, None, false).await?, binding)? {
        "connected" => Ok("connected"),
        _ => Err("not_connected"),
    }
}

/// A private app-server owns the OAuth callback listener and its state.
#[cfg(unix)]
pub(crate) async fn unix_process<F, Fut>(
    mut g: super::super::GroupChild,
    start: bool,
    binding: Binding,
    mut stop: tokio::sync::oneshot::Receiver<()>,
    open: F,
) -> super::R<&'static str>
where
    F: FnOnce(String) -> Fut,
    Fut: std::future::Future<Output = super::R<()>>,
{
    let result = match (g.child.stdin.take(), g.child.stdout.take()) {
        (Some(i), Some(o)) => tokio::select! {biased;
          _=&mut stop=>Err("cancelled"),
          r=tokio::time::timeout(deadline(start),exchange(i,o,start,&binding,open))=>r.unwrap_or(Err("expired")),
        },
        _ => Err("failed"),
    };
    let killed = super::super::cleanup_group(&g).await;
    g.armed = false;
    if killed.is_err() {
        let _ = g.child.start_kill();
    }
    if g.child.wait().await.is_err() || killed.is_err() {
        Err("cleanup_failed")
    } else {
        result
    }
}
fn deadline(start: bool) -> std::time::Duration {
    std::time::Duration::from_secs(if start { 300 } else { 12 })
}
#[cfg(windows)]
pub(crate) async fn windows_process<F, Fut>(
    mut child: crate::ai_windows_exec::WindowsCodexChild,
    start: bool,
    binding: Binding,
    mut stop: tokio::sync::oneshot::Receiver<()>,
    open: F,
) -> super::R<&'static str>
where
    F: FnOnce(String) -> Fut,
    Fut: std::future::Future<Output = super::R<()>>,
{
    let result = match child.take_pipes() {
        Some((i, o, stderr)) => tokio::select! {biased;
          _=&mut stop=>Err("cancelled"),
          err=async move {
            use tokio::io::AsyncReadExt;
            let limit=super::super::MAX_PIPE_BYTES as u64;
            let n=tokio::io::copy(&mut stderr.take(limit+1),&mut tokio::io::sink()).await.map_err(|_|"failed")?;
            if n>limit { return Err("failed") }
            std::future::pending::<super::R<&'static str>>().await
          }=>err,
          r=tokio::time::timeout(deadline(start),exchange(i,o,start,&binding,open))=>r.unwrap_or(Err("expired")),
        },
        None => Err("failed"),
    };
    if child.cleanup().await.is_err() {
        Err("cleanup_failed")
    } else {
        result
    }
}
