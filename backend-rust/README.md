# WinkTerm Rust backend (experimental)

This is **not yet a drop-in replacement** for the Python backend.
The original backend remains the default, and no files have been deleted.
Use the isolated `rewrite/rust-backend-modernization` branch to validate migration.

## Implemented in alpha.1

- Axum HTTP + local PTY WebSocket using the existing raw xterm.js protocol.
- Local session reattachment with a bounded 256 KiB replay and a maximum of 16 sessions.
- Access-key-required auth on local and remote requests; explicit Origin validation for WebSockets.
- Short-lived, one-use WebSocket tickets returned only after HTTP header authentication.
- First-visitor-wins key setup is disabled. Key is supplied from host environment.
- SQLite WAL storage, AI provider routing *configuration* and simple audit records.
- Read-only / Ask / Deny approval policy schema, with **automatic tool execution disabled**.
- Minimal health, auth, terminal session and model-route endpoints.
- Rust SSH host-key probe and fingerprint-confirmed pinning backed by SQLite; changes fail closed.
- Native ssh2 verified-connection primitive with password/key authentication, PTY and SFTP access (library only; not yet exposed in the UI).

## Not implemented yet

SSH WebSocket session lifecycle / UI integration, SFTP file transfer API; VNC; AI inference; Codex
OAuth; Agent tools; chat history migration; SSE session events; encrypted secret
vault; web UI parity; desktop/android packaging.
These features still require the legacy Python service. Never direct production
traffic to this experimental service.

## Local development

Requires a recent Rust stable toolchain, Cargo, a shell, and SQLite bundled C build tools.

1. Create a strong random access key (>=16 characters), then set
   `WINKTERM_WEB_ACCESS_KEY` in your **local shell only**.
   **Why:** the Rust service refuses unauthenticated startup; this key lets
   you authenticate API and WebSocket connections.
2. From `backend-rust/`, run `cargo run`.
   **Why:** this builds and starts the experimental Axum backend, on
   `127.0.0.1:8000` by default, with no external exposure.
3. Run `cargo test`, `cargo fmt --check`, `cargo clippy --all-targets`.
   **Why:** these verify regression tests, formatting and static diagnostics.
4. For frontend tests, set `NEXT_PUBLIC_API_URL` to
   `http://127.0.0.1:8000` and
   `NEXT_PUBLIC_WS_URL` to `ws://127.0.0.1:8000/ws/terminal`.
   **Why:** this points the existing React terminal at the Rust service.
   Only the local terminal subset works at this stage.

Environment:
- `WINKTERM_BIND`: default `127.0.0.1:8000`.
- `WINKTERM_WEB_ACCESS_KEY`: required, >=16 chars.
- `WINKTERM_ALLOWED_ORIGINS`: comma-separated WebSocket browser origins;
  defaults to localhost and 127.0.0.1 on ports 3000 and 8000.
- `WINKTERM_DB_PATH`: default `winkterm-rust.sqlite3`.

Do not put the key in Git, command-line arguments or a URL you share. The
the Rust backend now uses one-time tickets, while the original Python backend
still accepts a legacy `?key=` parameter; do not expose the old backend without
TLS, origin restrictions and a trusted reverse proxy.

## API (partial)

- `GET /health` (public)
- `GET /api/auth/status` (public)
- `POST /api/auth/login` with `{"key":"..."}` (public validation)
- `POST /api/auth/setup` always fails closed (403)
- `GET /api/sessions` / `DELETE /api/sessions/:id` (X-Access-Key)
- `POST /api/ssh/host-key/probe` (X-Access-Key; host and optional port)
- `POST /api/ssh/host-key/trust` (X-Access-Key; explicit fingerprint confirmation)
- `GET /api/ai/routes` (X-Access-Key)
- `PUT /api/ai/routes/:mode` (X-Access-Key)
- `POST /api/auth/ws-ticket` (X-Access-Key header; ticket expires in 30 seconds)
- `GET /ws/terminal/:id?ticket=...` (single-use WebSocket upgrade)

Model route body example:
```json
{"mode":"reviewer","provider":"ollama","model":"qwen3","approval":"read_only"}
```

This persists only the routing choice. It does not connect to the model.

## Data safety

The new SQLite database is independent from `~/.winkterm/config.json`.
No legacy secret is imported automatically. Keep a backup before any future migration.

## SSH trust workflow (host key only; remote PTY not yet wired)

1. Call \`POST /api/ssh/host-key/probe\` with \`{"host":"host.example","port":22}\`.
   **Why:** receive the SSH server key fingerprint without authenticating or
   running remote commands. An unknown key is never trusted automatically.
2. Independently verify the fingerprint with the server administrator or a
   trusted console. **Why:** an attacker may intercept a first-time SSH
   connection and present a false fingerprint.
3. Call \`POST /api/ssh/host-key/trust\` with
   \`{"host":"host.example","port":22,"expected_fingerprint_sha256":"SHA256:..."}\`.
   **Why:** a fresh SSH handshake must yield the exact verified fingerprint
   before the key is pinned. Existing keys cannot be silently replaced.
4. If a later probe returns \`"trust":"changed"\`, investigate a possible
   host replacement or MITM attack. There is deliberately no automatic
   "accept changed key" mechanism.

No private key, SSH password or shell command is used by these endpoints.
Host keys live in the Rust SQLite database, not in the original Python config.

## Native SSH library API

`VerifiedSshSession::connect()` performs a fresh SSH handshake and checks the received raw host key against the SQLite pin **before** any credential is sent. After successful verification, `authenticate_password()` or `authenticate_key_file()` may be called, followed by `open_shell()` or `open_sftp()`. These are Rust-only primitives; remote WebSocket and file transfer routes remain disabled until session lifecycle tests are complete.


## Experimental SSH interactive session (password authentication)

This is a separate API for Rust-only test clients, **not yet wired into the
existing saved-connection UI**. Verify and pin the host fingerprint first.

- \`POST /api/ssh/sessions\` (X-Access-Key, JSON), with
  \`{"session_id":"ssh-1","connection_id":"conn-1","host":"server.example","port":22,"username":"alice","password":"<your-password>","cols":80,"rows":24}\`.
  It opens a verified shell, without saving the password or private keys.
- Get an ephemeral WS ticket from \`POST /api/auth/ws-ticket\`, then connect
  \`/ws/terminal/ssh-1?type=ssh&connection_id=conn-1&ticket=<ticket>\`.
  The wire protocol matches the existing xterm.js raw-text format.
- \`DELETE /api/sessions/ssh-1\` stops its SSH worker. WebSocket disconnect
  **does not** close the remote shell; a new valid ticket can reattach.
- At most 8 active/pending SSH sessions, 16 KiB input per message, 128 queued
  commands, 256 KiB pending input and 256 KiB bounded replay per session.

Credentials are transmitted only in an authenticated HTTP request and must
be protected by HTTPS if the API is not reached exclusively through a trusted
loopback tunnel. Existing keys are never replaced on mismatch. SSH key-file
authentication is supported in the Rust library but not yet accepted in this
HTTP endpoint to avoid arbitrary server-side private-key path access.
