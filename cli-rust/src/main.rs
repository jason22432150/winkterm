// SPDX-License-Identifier: LicenseRef-MITNC-1.0
// WinkTerm upstream: https://github.com/Cznorth/winkterm
use reqwest::{header::HeaderValue, Client, Url};
use serde_json::{json, Value};
use std::{
    env,
    io::{self, Write},
    net::{Ipv4Addr, SocketAddr},
    process::ExitCode,
    time::Duration,
};

mod mcp;

const MAX_RESPONSE: usize = 1024 * 1024;
const DEFAULT_BASE: &str = "http://127.0.0.1:8000";
const HELP: &str = "winkterm-rust-cli (read-only alpha)\n\
Usage: winkterm-rust-cli health | sessions list | list | mcp\n\
Environment: WINKTERM_BASE_URL (default http://127.0.0.1:8000),\n\
             WINKTERM_ACCESS_KEY (required for sessions list)\n\
This alpha supports only the Rust backend. No legacy fallback or mutation.";

type CliResult<T> = Result<T, &'static str>;

#[derive(Clone, Copy)]
enum Action {
    Help,
    Read(ReadAction),
    Mcp,
}

#[derive(Clone, Copy)]
enum ReadAction {
    Health,
    Sessions,
}

fn action() -> CliResult<Action> {
    let args: Vec<String> = env::args_os()
        .skip(1)
        .map(|s| s.into_string().map_err(|_| "Invalid command. See --help."))
        .collect::<Result<_, _>>()?;
    match args.as_slice() {
        [] => Ok(Action::Help),
        [arg] if matches!(arg.as_str(), "help" | "--help" | "-h") => Ok(Action::Help),
        [arg] if arg == "health" => Ok(Action::Read(ReadAction::Health)),
        [arg] if arg == "mcp" => Ok(Action::Mcp),
        [arg] if arg == "list" => Ok(Action::Read(ReadAction::Sessions)),
        [a, b] if a == "sessions" && b == "list" => Ok(Action::Read(ReadAction::Sessions)),
        _ => Err("Unsupported command. See --help; mutating and legacy commands are not implemented."),
    }
}

fn base_url(input: &str) -> CliResult<Url> {
    const INVALID: &str = "WINKTERM_BASE_URL must be an HTTP(S) origin; plain HTTP is loopback-only.";
    if input.is_empty()
        || input.chars().any(|c| c.is_whitespace() || c.is_control())
        || input.contains(['\\', '?', '#', '@', '%'])
    {
        return Err(INVALID);
    }
    let (scheme, rest) = input.split_once("://").ok_or(INVALID)?;
    if !matches!(scheme, "http" | "https") {
        return Err(INVALID);
    }
    let authority = rest.strip_suffix('/').unwrap_or(rest);
    if authority.is_empty() || authority.contains('/') {
        return Err(INVALID);
    }
    let url = Url::parse(input).map_err(|_| INVALID)?;
    if url.host_str().is_none()
        || url.path() != "/"
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(INVALID);
    }
    if scheme == "http" {
        // Validate the raw host, not just WHATWG URL canonicalization:
        // e.g. decimal, hex, and abbreviated IP literals are not accepted.
        let explicit_loopback = ["127.0.0.1", "localhost", "[::1]"].iter().any(|host| {
            authority == *host
                || authority.strip_prefix(*host).is_some_and(|suffix| {
                    suffix.strip_prefix(':').is_some_and(|port| {
                        !port.is_empty()
                            && port.bytes().all(|b| b.is_ascii_digit())
                            && port.parse::<u16>().is_ok_and(|number| number > 0)
                    })
                })
        });
        if !explicit_loopback {
            return Err(INVALID);
        }
    }
    if url.port() == Some(0) {
        return Err(INVALID);
    }
    Ok(url)
}

fn env_optional(name: &str) -> CliResult<Option<String>> {
    match env::var(name) {
        Ok(value) => Ok(Some(value)),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(env::VarError::NotUnicode(_)) => Err("Invalid environment configuration."),
    }
}

async fn get_json(
    client: &Client,
    base: &Url,
    endpoint: &'static str,
    key: Option<&HeaderValue>,
) -> CliResult<Value> {
    let target = base.join(endpoint).map_err(|_| "Invalid endpoint.")?;
    let mut request = client.get(target).header("Accept", "application/json");
    if let Some(key) = key {
        request = request.header("X-Access-Key", key.clone());
    }

    let mut response = request
        .send()
        .await
        .map_err(|_| "Unable to reach Rust backend.")?;

    // A 3xx is intentionally not followed, even on the same host.
    if response.status() != reqwest::StatusCode::OK {
        return Err(match response.status().as_u16() {
            401 | 403 => "Access rejected by Rust backend.",
            300..=399 => "Backend redirect rejected.",
            _ => "Rust backend request failed.",
        });
    }

    if response.content_length().is_some_and(|n| n > MAX_RESPONSE as u64) {
        return Err("Backend response exceeds the size limit.");
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| "Backend response interrupted.")? {
        if chunk.len() > MAX_RESPONSE.saturating_sub(bytes.len()) {
            return Err("Backend response exceeds the size limit.");
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| "Invalid JSON response from Rust backend.")
}

fn checked_health(value: Value) -> CliResult<Value> {
    if value["engine"] != "rust" || value["status"] != "ok" {
        return Err("The endpoint did not identify a healthy Rust backend; no legacy fallback.");
    }
    let version = value["version"]
        .as_str()
        .filter(|s| !s.is_empty() && s.len() <= 128)
        .ok_or("Invalid Rust health response.")?;
    Ok(json!({"engine":"rust","status":"ok","version":version}))
}

fn checked_sessions(value: Value) -> CliResult<Value> {
    let entries = value["sessions"].as_array().ok_or("Invalid session response.")?;
    let mut checked = Vec::new();
    for entry in entries {
        let id = entry["id"]
            .as_str()
            .filter(|id| !id.is_empty() && id.len() <= 256)
            .ok_or("Invalid session response.")?;
        if entry["session_id"] != id || entry["user_visible"] != true {
            return Err("Invalid session response.");
        }
        let kind = entry["type"]
            .as_str()
            .filter(|s| matches!(*s, "local" | "ssh"))
            .ok_or("Invalid session response.")?;
        // Return only documented Rust endpoint fields; never pass through
        // an unexpected capability, credential or other server metadata.
        checked.push(json!({"id":id,"session_id":id,"type":kind,"user_visible":true}));
    }
    Ok(json!({"sessions":checked}))
}

fn reflects_key(value: &Value, key: &str) -> bool {
    match value {
        Value::String(s) => s.contains(key),
        Value::Array(items) => items.iter().any(|entry| reflects_key(entry, key)),
        Value::Object(fields) => fields.values().any(|entry| reflects_key(entry, key)),
        _ => false,
    }
}

// The CLI and MCP share the same typed, read-only HTTP boundary. There is
// no generic request or endpoint string accepted from either entry point.
async fn read_result(action: ReadAction) -> CliResult<Value> {
    let base = base_url(&env_optional("WINKTERM_BASE_URL")?.unwrap_or_else(|| DEFAULT_BASE.into()))?;
    let key = env_optional("WINKTERM_ACCESS_KEY")?;
    let mut access_header = None;
    if matches!(action, ReadAction::Sessions) {
        let secret = key.as_deref().filter(|s| !s.trim().is_empty())
            .ok_or("WINKTERM_ACCESS_KEY is required for sessions list.")?;
        let mut header = HeaderValue::from_str(secret).map_err(|_| "Invalid WINKTERM_ACCESS_KEY.")?;
        header.set_sensitive(true);
        access_header = Some(header);
    }
    let client = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .referer(false)
        .no_proxy()
        .resolve("localhost", SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(10))
        .build()
        .map_err(|_| "Unable to initialize HTTP client.")?;
    let health = checked_health(get_json(&client, &base, "health", None).await?)?;
    let output = if matches!(action, ReadAction::Sessions) {
        checked_sessions(get_json(&client, &base, "api/sessions", access_header.as_ref()).await?)?
    } else {
        health
    };
    // Even if an adversarial endpoint reflects the access key inside a
    // documented field, do not print it into an agent's transcript.
    if key.as_deref().is_some_and(|secret| !secret.is_empty() && reflects_key(&output, secret)) {
        return Err("Unsafe backend response rejected.");
    }
    Ok(output)
}

async fn run() -> CliResult<()> {
    match action()? {
        Action::Help => writeln!(io::stdout().lock(), "{HELP}").map_err(|_| "Unable to write output."),
        Action::Read(action) => {
            let value = read_result(action).await?;
            let encoded = serde_json::to_string(&value).map_err(|_| "Unable to encode JSON result.")?;
            writeln!(io::stdout().lock(), "{encoded}").map_err(|_| "Unable to write output.")
        }
        Action::Mcp => mcp::serve().await,
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let _ = writeln!(io::stderr().lock(), "{error}");
            ExitCode::FAILURE
        }
    }
}
