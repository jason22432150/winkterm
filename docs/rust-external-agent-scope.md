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

## Confirmed architecture decision (2026-12-06)

**External Agent integration is required**, based on the user's previously
accepted WinkTerm architecture decisions, not inferred from the legacy
Python implementation:

- **#73 — Rust Core + Agent Worker Protocol:** support Python, Rust and
  Node.js workers, CLI Agents and external Agents as independently managed
  processes.
- **#77 — Managed Tool API + MCP Adapter:** expose authorized Terminal,
  SSH, filesystem, Git and Docker capabilities through a managed Tool
  Registry and Policy Engine; MCP is an adapter, not the policy layer.
- **#78–79 — MCP transports and configuration:** support stdio and remote
  Streamable HTTP as target transports; configuration is scoped Global,
  Workspace and Agent, shared only when compatible.
- **#80–85 — trust and authorization:** terminal/file/web/MCP content is
  untrusted; approval binds the exact Tool, parameters, Session/Host, Task
  and expiry and is single-use; Deny wins, sensitive operations default
  deny, pending operations re-check current Policy, and secrets are scoped
  to the Worker/Agent and masked in logs, context, Tool results and exports.
- **#104–108 — execution semantics:** no GUI approval means immediate
  denial; Input Coordinator arbitrates writes per Session with user priority;
  Managed Tools are preferred; external CLI Agents use plain PTY integration
  without parsing private CLI internals; managed Worker events are structured
  Task/Tool/Approval/Subagent/Output/Error events.

This is an architecture decision, **not evidence that the protocol, MCP
adapter, or every listed tool is already implemented**. The current Rust
backend still has no external Agent API or MCP endpoint.

## Rust integration contract (scope, not implementation)

1. **Agent Worker Protocol**
   - Keep Worker processes separate from the Rust service and GUI.
   - Bind Agent, Worker instance, Workspace, Session, Host, Task, Controller
     and lifecycle explicitly; an identifier alone is not authorization.
   - Use versioned structured events for Task, Tool, Approval, Subagent,
     Output and Error. Do not parse third-party CLI private event formats.
   - External CLI Agents are attached through their native PTY interaction;
     distinguish their native tools from WinkTerm-managed tools.

2. **Managed Tool Registry**
   - Register each managed tool with a versioned schema, capability
     declaration, target binding, risk class and Policy decision path.
   - Target capabilities: Terminal, SSH, SFTP/filesystem, Git and Docker.
     A capability must not be advertised until its adapter and acceptance
     tests exist.
   - Reuse the existing Rust owner, role, lease, SSH Host Key and bounded
     SFTP controls. Never return saved SSH plaintext secrets to an Agent.

3. **MCP Adapter**
   - MCP exposes the Managed Tool Registry; it must not bypass Policy or
     call arbitrary backend routes.
   - stdio and remote Streamable HTTP are the accepted transport targets.
     Prefer local stdio for the first implementation; defer remote exposure
     until its credential, origin and network-boundary design is reviewed.
   - Keep Global, Workspace and Agent MCP configuration separate unless
     compatibility is explicitly established.

4. **Permission and execution model**
   - Default-deny sensitive actions. Global Deny cannot be overridden by
     Agent, Workspace or Session settings.
   - A required approval is bound to the exact tool, canonical parameters,
     Session/Host, Task and expiry; it is single-use and cannot be replayed
     with modified parameters.
   - If an interactive approval surface is unavailable, deny immediately;
     do not queue a background approval.
   - Re-evaluate Policy before an operation starts. Do not claim that Policy
     changes forcibly stop every already-running operation.
   - Serialize Agent input through the per-Session Input Coordinator; user
     input has priority and interactive commands must not be interleaved.

5. **Secrets and compatibility**
   - Secrets are injected only into the authorized Worker/Agent scope and
     are masked in diagnostics, logs, AI context, Tool results and exports.
   - No automatic runtime installation, environment modification or access
     to external Agent login credentials.
   - Do not silently fall back to Python or retry an uncertain mutating
     operation over another transport.

## Explicitly excluded

- Porting the legacy `/api/agent/*` or `/ws/agent` surface as a
  compatibility shim.
- Reusing the legacy static `AGENT_API_TOKEN`, query-string token fallback,
  or handshake endpoint that returns an Agent token.
- Exposing unrestricted remote shell execution, arbitrary terminal input,
  credential reveal/import, or unscoped SSH/SFTP operations.
- Claiming control over third-party CLI native tools that do not pass through
  WinkTerm Managed Tools.
- Enterprise MFA, centralized compliance, or complex audit infrastructure
  beyond the already accepted personal-use Policy and event requirements.

## Acceptance and delivery boundaries

M3.2d.4b records the required integration architecture only. It adds no
runtime route, dependency, credential, permission, deployment setting or
Python behavior. No execution endpoint is authorized by this document alone;
the Worker identity/lifecycle, Tool schema and approval contract must be
specified and tested in their own tasks before implementation.

M3.2d.4a verification on commit
`0ff90f574e91f1b7da47877d57f4ea096d763004`: Rust backend CI #327 (Run ID
47605997472, Attempt 1) and Codex native CLI compatibility CI #77 (Run ID
47605997538, Attempt 1) both succeeded for the exact commit.

Next task **M3.2d.4c**: define the versioned Agent/Worker identity, lifecycle
and structured event contract, including its boundary with Terminal Session
IPC. Native packaging remains separate: root `build/` and `desktop/`
contain Python/PyInstaller wrappers; `Dockerfile.rust` and
`docker-compose.rust.yml` are the isolated Rust deployment. Do not publish
tags, replace the default Python deployment, or claim native installers
based on these files. Preserve macOS 15 build compatibility and require
isolated real-device checks.
## Clarification of approved process boundary (M3.2d.4d-R02)

Decisions #039/#040/#070 define independent process and local IPC for fault isolation, not mandatory OS sandboxing or an extra IPC token. #008 permits authorized work to continue after GUI detach; missing interactive approval means immediate denial for the affected operation. #010 defaults to Git Worktree with shared directory option, not OS confinement. Managed tools do not control ambient same-user OS access or external CLI native tools. Known secret masking is best effort, not a guarantee about arbitrary output; raw PTY is excluded. See [corrected process supervision contract](rust-agent-worker-sandbox.md).
