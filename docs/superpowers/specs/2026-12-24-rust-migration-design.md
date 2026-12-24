# WinkTerm Origin Rust migration design

## Intent and baseline
Retain the real collaborative terminal, SSH/SFTP, VNC and AI UI; migrate the application runtime to Rust without rewriting the interface. User selected reuse of the Rust foundation and original UI. Work only on `rewrite/rust` from Origin main `ea735d04f20452c95d214205fe05f0fbdbff9ad1` (upstream `4a85b5f9574c0c17bcc820b7b4fe84cc9bfa0754`). Preserve source attribution, MITNC-1.0 and earlier MIT notices. Do not modify upstream or old public GitHub fork.

## Approaches
1. **Selected:** selectively reuse prior draft Rust PR #1, exact `9854de1ca042499bcc241cdf29e19742ece16151` (base `5ce85168d6a04863193c9de872cdc2c601bbcdc4`). Keep original xterm.js/noVNC, React/TS and Android Capacitor UI.
2. Fresh Rust backend: repeats tested terminal/SSH/VNC and credential works, higher parity risk.
3. Rust-native widget UI: extensive terminal/VNC, browser/mobile and accessibility rewrite. Not selected.

## Architecture
Tokio/Axum/portable-pty/ssh2/SQLite and Rust AI HTTP clients. Rust hosts static Next output; Node build-time only. Tauri native shell and Android remote client planned. Rust CLI/MCP transition only after compatibility tests. Python launcher and Node CLI independent fallback until parity; no automatic backend fallback, no automatic data reuse or migration.

- Preserve user workflows: shared terminal/reconnect, pinned SSH, saved profiles, SFTP, VNC, AI chat/craft/ask, model selection, scoped approvals, streaming/history, agent API/CLI/MCP. Reproduce contracts without insecure legacy secret export/token transfer.
- Loopback by default, required key, TTL/single-use scoped WS tickets, owner separation, bounded resources, deny AI approvals on timeout/disconnect, no real provider or credential/data migration. Codex account inference is separate gate.
- Headless Rust web/Docker first; native Tauri/Windows/macOS/Linux packaging and Android remote acceptance after proven parity.
- Original Python/data defaults preserved; no production deploy/release/main merge or remote push by implementer. Build/test cloud only and use isolated fixtures.
