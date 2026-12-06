# M3.2d.4a — External agent compatibility and scope

Baseline: `2c6627fb767f822faee5dcc0f99c624fc57f1f72`, draft PR #1.
Rust CI #326 and Codex CI #76 both succeeded. This is a source audit and
negative-test increment, not a decision to enable a remote agent service.

## Current compatibility

| Area | Legacy Python | Rust at baseline |
| --- | --- | --- |
| Agent authentication | AGENT_API_TOKEN / saved agent token; Bearer or query token | Web access key, owner/role checks and scoped interactive WS tickets; no separate agent token |
| Onboarding | /api/agent/{skill.md,http.md,install.md,handshake}; handshake discloses token to recognized local request or valid web key | No corresponding registered route |
| Agent CLI/MCP | CLI /ws/agent with HTTP fallback; MCP wraps agent methods | No matching agent protocol; interactive terminal and AI chat WS are different contracts |
| Terminal lifecycle | Create/list/get/delete, snapshot/input/exec/run, run status/wait/cancel, stream | Session list/delete, scoped terminal WS, separate consented AI execution; not interchangeable |
| SSH | Agent connection CRUD, optional secret retrieval, Electerm import, remote run | Owner-bound saved credential metadata, host-key verification and SSH sessions, independent approved execution |
| Files | Agent file read/write, uploads/downloads, directories, delete paths | Verified bounded SFTP list/download/upload/chunks/mkdir/rename/delete; different schema and path/ownership constraints |
| Events | Recent and streamed agent events | No matching external agent event routes |

Source references: backend/api/agent_routes.py, backend-rust/src/server.rs,
cli/README.md, agent-skill/INSTALL.md, AGENTS.md. The CLI README documents
WS-to-HTTP fallback on connection failure or closure before a result.
A failed transport does not by itself prove a mutation did not execute.
Do not direct existing agent clients at the Rust URL or automatically
retry an uncertain mutating request against another transport/backend.

## Proposed personal-use scope (not approved)

1. Decide whether external automation is needed beyond the integrated AI UI.
   If not, keep unsupported routes absent and continue packaging.
2. If required, begin with explicitly enabled, independently revocable
   agent identity and a bounded read-only inventory/status interface.
   Enforce owner boundaries, header-only authentication, no secret reveal,
   no automatic token discovery or public exposure.
3. Treat remote execution, terminal input, file mutation and deletion as
   separately approved capabilities. Specify exact target, approval,
   idempotency/outcome semantics, resource bounds, cancellation behavior
   and audit metadata before implementation. Reuse verified SSH/policy
   primitives; do not blindly port the legacy route schemas.
4. Only after API behavior is tested, consider CLI/MCP engine detection
   and a versioned client contract. No silent fallback from Rust to Python,
   query-token auth, web-key exchange, or credential import.

## Acceptance and delivery boundaries

This increment adds GET negative checks for representative legacy paths
with no credentials and a disposable admin web key on the live Rust server.
Require 404 rather than redirect or token disclosure. The /ws/agent
ordinary HTTP GET does not establish full WebSocket upgrade rejection;
it checks the route boundary only. The shared Chromium legacy request
detector now also recognizes /api/agent. No new server route, dependency,
permissions, credentials, deployment setting, or Python behavior changes.

Next M3.2d.4b is a scope decision. Native packaging remains separate:
the current root build/ and desktop/ contain Python/PyInstaller wrappers;
Dockerfile.rust and docker-compose.rust.yml are the existing isolated Rust
deployment. Do not publish tags, replace the default Python deployment,
or claim native installers based on these files. Preserve macOS 15
build compatibility and require isolated real-device checks.
