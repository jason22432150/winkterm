# WinkTerm Rust rewrite and modernization plan

**Branch:** `rewrite/rust-backend-modernization` (do not merge until parity and security gates pass)

**Baseline:** `5ce85168d6a04863193c9de872cdc2c601bbcdc4` on `master`

## Strategy

Rebuild the runtime in Rust, keeping the existing React UI and public-facing
wire protocol during transition. The existing Python backend and production
Dockerfile are untouched. Experimental Rust builds use separate ports and
a separate SQLite database. Nothing should silently migrate private credentials.

### Intended architecture

```
React (Vite migration later) / Desktop WebView / Capacitor Android
       │ HTTP + WebSocket (TLS/WSS at external edge)
       ▼
Rust axum gateway (auth, Origin validation, ACL, audit)
       ├── Session lifecycle / PTY runner (portable-pty)
       ├── SSH host-key trust / SFTP / VNC tunnel (not implemented)
       ├── AI provider adapters (not implemented)
       │    ├── OpenAI / Anthropic / Ollama / compatible endpoints
       │    └── Codex integration (official supported auth only)
       ├── Permission engine (deny/read-only/ask; future scoped approvals)
       └── SQLite WAL persistence + secrets vault (vault pending)
```

## Delivery gates

### M0 (current prototype)
- [x] Branch from master, isolate code.
- [x] Axum API + WebSocket local PTY protocol compatibility.
- [x] Bounded session replay, reconnect, 16-PTY resource cap.
- [x] Mandatory access key and WS Origin policy; disable unauthenticated setup.
- [x] SQLite model routing configuration and audit table.
- [x] Preliminary Rust test suite; GitHub Actions CI build/test workflow.
- [ ] CI green / compile verification. No local toolchain available when authored.
- [ ] Integration test with existing React terminal in Chrome.
- [x] Short-lived single-use tickets on the Rust WebSocket transport.
- [ ] Remove long-lived query keys from legacy Python WebSocket transport.
- [ ] Stronger session ownership and reconnect semantics.

### M1 Security gate
- [x] Rust host-key probe + independently verified fingerprint confirmation with immutable SQLite pin.
- [x] Add Rust native verified-session, password/key auth, PTY and SFTP library primitives.
- [x] Implement Rust SSH actor with bounded input, replay, resize, reconnect and explicit cancellation.
- [x] Add authenticated HTTP SSH-session startup and WebSocket attachment using the existing xterm protocol.
- [ ] Integrate with the saved SSH connection UI and compare behavior against real OpenSSH servers.
- [ ] Scope WebSocket tickets to session/type/connection identity and add per-user ACLs.
- [ ] Expose authenticated SFTP transfer API with path controls and size limits.
- [ ] Use OS credential stores for Desktop and encrypted host-keystore for Docker.
- [ ] RBAC / session ACL and per-tool scoped approvals with timeout/deny-by-default.
- [ ] Protect local desktop process from DNS rebinding and browser cross-origin attacks.
- [ ] Structured audit stream without credentials or raw secret-bearing commands.
- [ ] Signed/verified update artifacts, supply-chain scanning and dependency lockfiles.

### M2 Functional parity
- [ ] Existing chat/Craft/Ask workflows, streaming, queue/resume.
- [ ] Model provider abstraction, streaming and reasoning/tool result formats.
- [ ] Codex auth integration without spoofing unsupported client protocol versions.
- [ ] SSH, SFTP, VNC, file transfer, tab sync and API contract parity.
- [ ] Import chat history/config via explicit reversible migrations.
- [ ] Windows ConPTY + macOS + Linux integration tests.

### M3 Modern frontend
- [ ] Evaluate Vite/React/TypeScript vs Next.js with a small functional spike.
- [ ] ESLint 9, React 19 and updated frontend dependencies.
- [ ] Web, Windows/macOS Desktop, Android distribution from shared UI.
- [ ] Terminal UTF-8 streaming decoder, backpressure and resize stabilization.
- [ ] Benchmark memory, WS throughput, PTY process lifecycle, startup.

### M4 AI orchestration & release
- [ ] Independent provider/model per chat, Craft, terminal and Reviewer.
- [ ] Read-only, ask, auto (only with scoped authorization), deny tool policies.
- [ ] External Agent events, context budget, usage/cost metrics and Reviewer.
- [ ] Parallel agents, terminal recording/replay, tmux/Kubernetes integrations.
- [ ] Signed release pipeline, SBOM, threat model and upgrade/rollback tests.

## Acceptance / safety

1. No regression of terminal typing, resize, tab persistence, SSH host verification,
   VNC, transfer, AI streaming, OAuth and original platform integrations.
2. All high-risk operations require a trusted scope and explicit approval.
3. Require CI build/test/security scans; protect default branch; no direct deploy
   from an unreviewed commit.
4. Cross-platform install and upgrades must preserve data and offer rollback.
5. Do not use the experimental Rust container as a general internet-exposed terminal.

## Known limitations in initial Rust code

- Legacy Python WebSocket still accepts permanent query keys; Rust rejects them.
- PTY output uses lossy UTF-8 conversion per chunk and may corrupt split Unicode.
- Reconnect replay may duplicate or reorder output near an active reconnect.
- Session ACL is global to the access key; no user-level identities yet.
- Agent model routing persists a policy but inference and approvals are not wired.
- SQLite WAL file contains non-secret routing config; vault support is pending.

All of these must be addressed before enabling the Rust backend in production.
