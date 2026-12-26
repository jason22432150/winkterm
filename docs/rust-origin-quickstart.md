# WinkTerm Rust on Origin — isolated test build

This private Origin branch is based on [Cznorth/winkterm](https://github.com/Cznorth/winkterm) source `4a85b5f9574c0c17bcc820b7b4fe84cc9bfa0754` and selectively imports foundations from the user's [previous Rust draft](https://github.com/jason22432150/winkterm/pull/1) at `9854de1ca042499bcc241cdf29e19742ece16151`. Existing Python and npm CLI remain available separately; no automatic fallback or migration. Original MITNC-1.0 and earlier MIT attribution apply.

## Linux test package

GitHub Actions builds and verifies packages containing `winkterm-rust` and `winkterm-rust-cli` debugging/test binaries, the React static `web/` and notices. Verify SHA-256 before extraction. In extracted directory:

```sh
mkdir -p test-state
chmod 700 test-state
export WINKTERM_WEB_ACCESS_KEY="$(openssl rand -hex 32)"
export WINKTERM_DB_PATH="$PWD/test-state/winkterm.sqlite3"
export WINKTERM_BIND=127.0.0.1:8001
export WINKTERM_ALLOWED_ORIGINS=http://127.0.0.1:8001
export WINKTERM_STATIC_DIR="$PWD/web"
./winkterm-rust
```

Open `http://127.0.0.1:8001` and enter the newly generated key in the UI. Keep it local; don't put it in Git. Original Python configuration/chat history under `~/.winkterm` is untouched. AI is off unless configured; local/SSH command dispatch defaults to off. New interactive PTYs exclude inherited WINKTERM_* and common model API credential variables while retaining ordinary environment. This is not an OS sandbox; a local administrator terminal runs as the daemon user and can access that account’s permitted files/processes. VNC experimental opt-in: `WINKTERM_VNC_EXPERIMENTAL=1`.

In another terminal use `WINKTERM_BASE_URL=http://127.0.0.1:8001`, set `WINKTERM_ACCESS_KEY` to your local test server key, and run `./winkterm-rust-cli health` or `./winkterm-rust-cli sessions list`. These are read-only operations; the legacy-handshake stdio Rust MCP adapter is now available as `./winkterm-rust-cli mcp` with `winkterm_health` and `winkterm_sessions_list`. No Rust MCP mutation server, newer stateless MCP protocol or legacy backend fallback. See [CLI MCP setup](../cli-rust/README.md).

## Native Linux desktop test

The separate Linux x86_64 Tauri test package can run on a compatible Debian
13 graphical desktop with system GTK/WebKit libraries. The native wrapper
creates a new private loopback sidecar and fresh access key; no manual key,
remote server, legacy account data, or Python is required for local use.
Follow [native test archive and prerequisites](../desktop-rust/README.md).
A local native ELF compile/link and portable archive verification have
passed; real graphical startup and physical/native Windows/macOS/Android
acceptance are still outstanding.

## Build from source / Docker

Prerequisites: Rust 1.94.0, Node 24 for static build, compiler/OpenSSL headers.

```sh
npm --prefix frontend ci --ignore-scripts
NEXT_TELEMETRY_DISABLED=1 NEXT_PUBLIC_EXPERIMENTAL_RUST_SSH=1 NEXT_PUBLIC_EXPERIMENTAL_RUST_VNC=1 npm --prefix frontend run build
cargo build --locked --release --manifest-path backend-rust/Cargo.toml
cargo build --locked --release --manifest-path cli-rust/Cargo.toml
```

Point `WINKTERM_STATIC_DIR` at absolute `frontend/out` and launch as above. Backend loads bounded, allowed build assets at startup. Use dedicated trusted read-only export, rebuild/restart for changes.

For a separate Docker test, privately set `WINKTERM_WEB_ACCESS_KEY` then:

```sh
docker compose -f docker-compose.rust.yml up --build -d
```

Uses loopback port 8001, volume `rust-data`, non-root and read-only runtime. Dockerfile includes Node build stage only; final Rust image serves static export. Docker build/run requires Docker-capable host acceptance. Original `docker-compose.yml` remains Python default. Use authenticated HTTPS/WSS for remote; don't expose experimental service publicly.

## Implemented and pending
| Area | Status |
| --- | --- |
| Local PTY/reconnect/resize/shared UI | Prior Rust foundations; opt-in owner-filtered live inventory (no auto-attachment); isolated Linux fixture and browser gates |
| SSH/SFTP | Verified-host/owner-bound sessions/vault, bounded and resumable transfer; real OpenSSH parity and original import/runbooks/native picker still pending |
| VNC | Prior opt-in relay and noVNC adapter; positive native/device acceptance pending |
| Chat/AI | Experimental Chat/Craft/Ask, mock-provider streaming and explicit bounded approval; no live provider/credentials |
| Codex | CLI diagnostics only; real account inference separately gated, no token extraction |
| Settings/history | Separate Rust DB/profiles; no automatic legacy migration, remaining original UI/API parity |
| CLI/MCP/external agent | Read-only health/session CLI and legacy-handshake stdio MCP tools; legacy Node CLI/MCP unchanged; modern stateless and mutation approvals pending |
| Static web | Rust hosts bounded static export with same-origin auth and no arbitrary path/API fallback |
| Desktop/mobile | Original Python desktop and Capacitor retained; opt-in Tauri source/launcher core and secure sidecar implemented; Linux native compile/link and package integrity verified; actual WebView startup/install and Android device validation pending |

Prior draft's historical tests are not current branch acceptance. Source restoration after a cloud restart also requires fresh verification.

## Acceptance
[Platform routing](platform-ci.md): GitHub Actions runs Linux and Windows. Only a native Cursor Cloud macOS Agent builds for Apple Silicon. For manual verification:
1. Verify native architecture using `rustc -vV`.
2. Run `cargo test --locked --all-targets --manifest-path backend-rust/Cargo.toml` and `cargo test --locked --manifest-path cli-rust/Cargo.toml`.
3. Build binaries/static UI; smoke real PTY resize/input/child cleanup, verified SSH/SFTP, VNC and approval boundaries in isolated fixtures.
4. Build existing Capacitor remote-client APK and test against TLS test service on device.
5. Follow [Tauri native desktop source and staging guide](../desktop-rust/README.md) for actual host prerequisites and packaging. Verify native WebView, installer, updater and reversible data/secret migration before replacing Python.

No default switch, main merge, release or deployment until parity and physical platform acceptance.

## 右側 Chat 使用已安裝的 CLI

[設定 Codex CLI 純文字 Chat、其他提供者的適用範圍與常見問題](cli-chat-provider-compatibility.md)。

[共用目前終端機：配對、逐筆核准、輸出預覽與相容性](shared-terminal-chat.md)。
