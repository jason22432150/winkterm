# WinkTerm Rust Migration Implementation Plan

> **For agentic workers:** use superpowers:subagent-driven-development or superpowers:executing-plans. Verify each task at its actual entrypoint.

**Goal:** deliver Rust application runtime with original terminal UI and safe migration.
**Architecture:** isolated Rust daemon, scoped dual-engine UI, static host, native wrapper later.
**Tech stack:** Rust 1.94.0/Axum/Tokio/ssh2/portable-pty/SQLite, React/xterm.js/noVNC, Tauri, Capacitor.
**Spec:** docs/superpowers/specs/2026-12-24-rust-migration-design.md

## Global constraints
Exact pinned base and reuse commits in spec; no main merge, deployment, production credentials, automatic backend fallback or data migration. Keep upstream notices and original Python/Node path.

## Review focus
Reject mismatching origins, stale/foreign tickets, unknown SSH host keys, cross-owner vault lookups, denied/expired tool approvals and arbitrary static path access. Never log keys or reuse credentials on another backend. The explicit Docker build context must not include local user credentials/configuration.

### 1. Selective foundations
Compare every touched file with old base and current Origin. Import Rust core and tests and dual-engine adapters only. Run 32 frontend contract tests, static build and `cargo test --locked --all-targets --manifest-path backend-rust/Cargo.toml`. Test Rust mock-provider/PTY entrypoints and hold SSH/VNC physical acceptance separately.

### 2. Rust static host, packaging and native Origin CI
Test exact HTTP root/Next asset/HEAD, traversal, missing and unauthenticated API before implementing static serving. Use bounded in-memory asset map and reserved API/WS paths. Build Docker with separate Node build stage, explicit allowlist, non-root runtime and dedicated volume. Add Linux Origin core, web, HTTP/PTY/mock provider/approval and real Chromium fixture checks plus package with notices and SHA-256. Native Origin is Linux amd64 only, other platforms are independent gates.

### 3. CLI/MCP and product parity
Read-only Rust health and session inventory first. Test exact origin, Rust identity, denied/redirect/no legacy/fake credentials and real isolated daemon. Keep original npm CLI unchanged; no arbitrary mutation. Remaining external agent/MCP, session event, legacy profile/import/settings/history and broader AI/VNC compatibility require independently tested scoped adapters, not unsafe shims.

### 4. Delivery
Build Tauri wrapper (managed Rust loopback process + app data), native installers and Android remote client only with suitable OS/SDK runners. Verify real terminal/credential/agent/native flows, synthetic migration and rollback. No default-engine switch before parity. All platform gates and blockers recorded in setup docs.
