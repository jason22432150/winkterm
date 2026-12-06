# Agent Worker Protocol — M3.2d.4c

**Status:** design contract; documentation only  
**Revision:** v1 draft for implementation planning  
**Date:** 2026-12-06  
**Related scope:** [rust-external-agent-scope.md](rust-external-agent-scope.md)

This document defines the first versioned boundary between the Rust
WinkTerm controller and independently managed Agent Worker processes. It
does not claim that a Worker runtime, protocol transport, MCP adapter or
Agent API has been implemented.

## 1. Design goals and non-goals

Goals:

- Give every Agent run an explicit, revocable identity and lifecycle.
- Keep Agent execution outside the Rust HTTP server and GUI process.
- Provide structured, versioned events without parsing private third-party
  CLI output formats.
- Bind every request to server-created Agent, Worker, Workspace, Session,
  Host and Task context.
- Reuse existing Session ownership, authorization leases, bounded queues and
  terminal input arbitration; never treat an identifier as a credential.
- Keep MCP and other adapters above the same Managed Tool Registry and
  Policy boundary.

Non-goals:

- Replacing the current browser terminal WebSocket protocol.
- Providing unrestricted shell execution or a general-purpose remote RPC.
- Importing third-party Agent login credentials or controlling tools that
  bypass WinkTerm Managed Tools.
- Defining the final MCP wire protocol (MCP owns that adapter contract).
- Promising that killing a Worker always terminates an already detached
  remote process; termination semantics must be reported honestly.

## 2. Identity model

Controller-owned context IDs are opaque and server-generated. Each sender generates its own message/event IDs and request correlation IDs within the bound run; a Worker cannot choose ownership or controller context. Validate uniqueness and outstanding request correlation independently of sequence numbers.

| Identity | Lifetime and meaning |
|---|---|
| `agent_id` | Logical configured Agent identity; stable across runs |
| `worker_id` | One concrete Worker process instance; new ID per spawn |
| `run_id` | One execution attempt; never reused after restart |
| `workspace_id` | Resolved workspace identity; path is not an identity |
| `session_id` | Existing WinkTerm terminal/session identity |
| `host_id` | Existing managed SSH host/target identity; no raw secret |
| `task_id` | One user-approved unit of Agent work |
| `controller_id` | Authenticated WinkTerm controller instance |
| `message_id` | Unique per sender/run; v1 event identity is its envelope message_id, no extra event_id field |
| `request_id` | Correlation ID for a command and its result |

The Rust controller derives the principal, role, owner and credential
generation from its authenticated host-side context. Worker-supplied owner,
role, permission, credential, policy or approval fields are rejected.
Possession of an ID, pipe name, socket path or event payload is never
sufficient authorization.

The controller binds the inherited private transport to a fresh run record and current authorization lease. This is controller-side authority, not a transmitted IPC credential or bearer token. No extra IPC token is used (#070). Revoke run authority when the run ends or its lease expires. Separate explicitly scoped provider secrets from IPC identity.

## 3. Process and transport boundary

The Rust service owns lifecycle, identity, policy, tool dispatch, event
validation and audit metadata. A Worker is a separate child process with
bounded stdin/stdout/stderr pipes and an explicit process supervisor. The
GUI is a controller/view, not the authority that grants tool permissions. This is fault isolation under the same OS account, not an OS sandbox. See [corrected process supervision contract](rust-agent-worker-sandbox.md).

Initial transport target:

- Local Worker: private stdio pipes with framed messages.
- No TCP listener, LAN exposure, remote Streamable HTTP or named-pipe
  compatibility endpoint in this increment.
- A future platform IPC transport must provide peer identity verification,
  restrictive filesystem/OS ACLs, bounded frames and equivalent revocation.
- Worker stdout is protocol-only; stderr is diagnostic-only and treated as
  untrusted text. Avoid transmitting managed credentials; never treat output as trusted instructions. Known-secret masking is best effort, not proof that arbitrary output contains no secret.

The v1 implementation uses a 4-byte unsigned big-endian length
prefix followed by exactly that many UTF-8 JSON payload bytes. The length
excludes the header. Newline-delimited JSON is not accepted on this stream.
The initial parser enforces a 1 MiB maximum frame and a 64 KiB maximum read
chunk, supports fragmented and coalesced frames, and rejects partial frames
at EOF. Do not mix framing formats in a single connection.

## 4. Envelope and compatibility

Every protocol message is a JSON object with this common envelope:

```json
{
  "protocol": "winkterm.agent-worker",
  "version": 1,
  "kind": "event",
  "message_id": "opaque-id",
  "run_id": "opaque-run-id",
  "sequence": 1,
  "sent_at": "2026-12-06T00:00:00Z",
  "payload": {}
}
```

Rules:

- `protocol` is an exact protocol identifier; `version` is an integer.
- `kind` is `command`, `result`, `event` or `fault`.
- `message_id` is unique per message. Commands also carry `request_id`.
- `run_id` must match the run bound to this transport.
- `sequence` is monotonically increasing per sender and run; duplicates,
  gaps and replays are detected. A gap is a protocol fault, not silent
  event loss.
- Unknown major versions and unknown message kinds are rejected. Unknown
  optional fields may be ignored only where the schema explicitly allows it.
- Timestamps are diagnostic metadata, not authorization or ordering proof.
- Controller commands reserve a request_id before sending; Worker results and faults must match an outstanding controller request exactly once. A run-wide error uses worker.error event; fault is a correlated response in v1. Worker tool.requested uses payload.request_id in its own direction namespace. Events do not carry an envelope request_id and are observations, not proof of successful completion. Completed identifiers remain reserved until run end. On capacity exhaustion or protocol fault, close admission without replay; retain pending IDs for reconciliation.
- Protocol errors use stable machine-readable codes and sanitized messages;
  never include secret values, raw environment, arbitrary paths or child
  stderr by default.

Version 1 is not wire-compatible with legacy Python `/api/agent/*` or
`/ws/agent`.

## 5. Lifecycle state machine

A run follows these controller-owned states:

```text
created -> admitted -> starting -> ready -> running
   |          |          |         |         |
   +----------+----------+---------+---------+-> stopping -> exited
                                               -> failed
                                               -> cancelled
```

- `created`: request recorded; no process exists.
- `admitted`: authenticated principal, current Policy and resource limits
  permit a start.
- `starting`: separate supervised process spawned with its configured context; no OS sandbox is implied.
- `ready`: protocol handshake and capability negotiation succeeded.
- `running`: one or more Task operations are active.
- `stopping`: graceful shutdown requested; no new Task/Tool admission.
- `exited`: process exit observed and resources reaped.
- `failed`: terminal startup/protocol/runtime failure with sanitized reason and confirmed required cleanup. If termination is unconfirmed, remain stopping and report it separately.
- `cancelled`: controller cancellation completed; report separately from
  a requested cancellation that has not yet terminated the process.

Transitions are owned by the controller. A Worker cannot announce itself
as `admitted`, `ready`, `exited` or authorized. Startup timeout, heartbeat
timeout, malformed frame, output-limit breach, authorization revocation,
owner deletion and controller shutdown initiate controlled termination.
The controller records whether the child was reaped; do not report
`cancelled` merely because a cancel command was sent.

One Worker process may host one run in v1. No implicit reuse, pooling,
cross-run state or transparent restart. A retry is a new run with a new
`worker_id` and `run_id`; mutating Tool requests are never automatically
replayed after an uncertain outcome.

## 6. Structured event catalogue

Worker-originated events are observations, not grants of authority:

| Event | Required payload | Meaning |
|---|---|---|
| `worker.ready` | capabilities (unique bounded identifier array), worker_version (printable ASCII) | Worker observation; controller validates handshake before setting ready |
| `task.started` | task_id, bounded summary | Worker reports task activity |
| `task.progress` | task_id, bounded progress/message | Non-authoritative progress |
| `task.completed` | task_id, outcome summary | Worker reports completion; controller validates outstanding requests |
| `task.failed` | task_id, stable error code | Task failure |
| `tool.requested` | request_id, task_id, tool name, schema-version, parameters | Proposal only; must pass registry and Policy |
| `tool.started` | request_id | Controller confirmation after admission |
| `tool.completed` | request_id, bounded result metadata | Controller-issued only after actual completion |
| `tool.failed` | request_id, stable error code | Controller-issued sanitized failure |
| `approval.required` | approval_id, exact request digest, expiry | Controller-originated approval prompt |
| `approval.resolved` | approval_id, decision | Controller-originated; single-use decision |
| `subagent.started` | subagent_id, parent task_id, bounded label | Observational child Agent start |
| `subagent.finished` | subagent_id, outcome | Observational child Agent finish |
| `output.delta` | channel, bounded text chunk | Untrusted display output |
| `worker.error` | stable code, retryable flag | Sanitized Worker fault |
| `worker.stopping` | reason code | Controller notification |
| `worker.exited` | exit code/signal, reaped flag | Controller-only final process observation |

A Worker must never forge controller-only events such as
`tool.started`, `tool.completed`, `approval.resolved` or
`worker.exited`. The implementation should use distinct direction-specific
Rust enums/schemas to make this unrepresentable.

Output, progress, subagent labels and summaries are untrusted content.
They cannot modify Policy, invoke tools, approve actions or become trusted
system instructions. Apply redaction before persistence, rendering or
forwarding.

## 7. Task and Tool command boundary

A Task command contains `request_id`, `task_id`, a bounded user-approved
instruction and references to controller-resolved context. It must not
contain arbitrary credentials, role claims or caller-selected filesystem
roots.

A Tool request contains only:

- `request_id`
- `tool_name` and exact `schema_version`
- structured `parameters`
- controller-bound `task_id`

The controller resolves `agent_id`, `worker_id`, `workspace_id`,
`session_id`, `host_id`, principal and current authorization lease from
its run record. It canonicalizes parameters, checks the exact registered
schema, binds target and risk class, evaluates current Policy, and requires
single-use approval when the Policy says so. The Worker never supplies an
approval token or approval result.

For approval, bind the digest to the exact canonical Tool name, schema
version, parameters, run, Task, Session/Host, owner, Policy revision and
expiry. A changed parameter or context requires a new approval. Deny wins;
sensitive actions default deny. If an interactive approval surface is
unavailable, deny immediately.

Tool result payloads are bounded, typed and redacted. A timeout or lost
transport after dispatch is an unknown outcome, not proof of failure or
success; surface it for reconciliation and never replay automatically.

## 8. Existing browser terminal transport and future local Session IPC

The existing browser terminal is a separate protocol and remains unchanged:

- HTTP issues a short-lived, single-use WebSocket ticket bound to the
  authenticated credential digest, owner, session ID, terminal type and,
  for SSH, connection ID.
- `/ws/terminal/{id}` consumes that ticket, revalidates the principal and
  role, and attaches to the existing local PTY or owner-bound SSH session.
- Browser terminal input is text: raw terminal data or the existing
  `resize` JSON control. Server output is terminal text; heartbeat and
  bounded output queues are transport concerns.
- Local PTY currently requires Admin; SSH terminal requires Operator. The existing local registry is not the target per-owner Session Host model. Existing SSH owner/connection and lease checks remain authoritative.

Agent Worker Protocol MUST NOT:

- connect to or impersonate the browser `/ws/terminal/{id}` endpoint;
- receive or mint browser WebSocket tickets;
- bypass the Session registry or SSH owner/connection binding;
- write directly to a PTY or SSH actor outside the Input Coordinator;
- interleave Agent input with user input or another Agent's input.

The target desktop Terminal Service uses separate per-Session PTY Hosts and local OS-ACL IPC (Named Pipe/Unix Socket, no extra token). Target operations include CreateSession, ListSessions, Attach, Detach, WriteInput, Resize, ReadOutput/SubscribeOutput, CloseSession and GetHealth. Detach is not close. Control and data streams remain separate; Session stream gaps require explicit resync. This target is not the current HTTP/WebSocket implementation.

When a managed Agent needs terminal interaction, it requests a Managed Tool such
as `terminal.read` or `terminal.write`. The controller validates Session
ownership and current lease, applies the target per-Session Input Coordinator (user
input has priority; this general coordinator is not implemented yet), then calls the same bounded terminal/SSH actor methods
used by the existing server. The exact Tool schemas and read/write
semantics are a separate implementation task. The Worker protocol itself
never exposes a raw PTY handle.

## 9. Resource and failure rules

- One active run per Worker in v1; global and per-owner Worker limits are
  required before enabling process launch.
- Bound frame size, outstanding requests, event queue, stdout/stderr rate,
  output retention, startup/idle/task deadlines and process lifetime.
  Exact numeric defaults must be selected from measured resource budgets
  before implementation; do not silently inherit browser WebSocket limits.
- Apply backpressure. A full command queue rejects admission; it never
  grows without bound. Output overflow produces a visible protocol fault
  or explicit truncation marker, never silent corruption.
- On Worker transport failure, stop admission, revoke run authority and request supervised shutdown. GUI detach alone may leave authorized work running under the accepted lifecycle; requests needing interactive approval are immediately denied if no approval surface exists.
- Reap child processes and close all pipes on every exit path. Report
  whether a child or detached remote command may still be running.
- Do not let a stalled Worker block the HTTP server, GUI, unrelated sessions
  or other Workers.

## 10. Security and observability

- Managed Policy defaults deny sensitive operations. Launch without shell interpolation and avoid inherited unrelated secrets; same-user ambient authority is not confined by IPC.
- Exclude known managed secrets from argv, diagnostics and audit metadata; mask known sensitive values. Authorized scoped provider secrets are separate. Arbitrary output and raw PTY data cannot be guaranteed secret-free.
- Worker executable path and version must be explicitly resolved and
  validated; no automatic download/install or shell-based command building.
- Treat Worker output and all Agent content as untrusted.
- Recheck current Policy and authorization immediately before each Tool
  operation. Policy changes do not imply forced cancellation of an already
  running external operation unless that operation explicitly supports it.
- Record run lifecycle, Tool name/schema, target IDs, decision, approval
  reference, timing, bounded result status and exit observation. Do not
  persist raw terminal output or secrets as audit metadata.

## 11. Acceptance criteria for implementation

Before a Worker can be enabled, tests must prove:

1. Unknown protocol/version, malformed JSON, oversized frame, duplicate
   sequence, replayed request and forged controller event are rejected.
2. IDs from another owner/run cannot attach, read output or submit commands.
3. Revoked/rotated credentials and expired leases block new Tool admission.
4. Policy Deny wins; approval is exact-context, single-use and expires.
5. User input wins Session arbitration; Agent writes are not interleaved.
6. Queue, frame, output and process limits remain bounded under flood/stall.
7. Startup failure, crash, Worker transport loss, cancellation and forced termination confirm direct-child exit and report tracked descendant/cleanup evidence; GUI detach is tested separately.
8. Unknown mutating outcome is never automatically retried.
9. Known secret canaries are not unintentionally inherited or exposed in managed diagnostics and exports; raw PTY output is outside this redaction guarantee.
10. Existing browser terminal local/SSH behavior and its WebSocket ticket
    contract remain unchanged.
11. Linux, Windows and macOS 15 platform-specific process/IPC tests pass;
    native macOS acceptance uses the project's macOS 15 build baseline.

## 12. Follow-up tasks

- **M3.2d.4d:** define Worker process supervision (not mandatory OS sandbox), executable resolution,
  environment allowlist, OS-specific process containment, secret delivery,
  graceful/forced shutdown and resource limits.
- **M3.2d.4e:** define Managed Tool Registry schema and Policy/approval
  adapter, including Session Input Coordinator integration.
- **M3.2d.4f:** implement protocol parser/state machine and adversarial tests
  without launching real external Agents.
- **M3.2d.4g:** reconcile platform provider interface and fixture Worker.
- **M3.2d.4h:** implement local Worker supervisor and native lifecycle tests; keep production launch disabled pending acceptance.
- **M3.2d.4i:** implement MCP stdio adapter over the accepted Managed Tool Registry.

No runtime implementation, route, dependency, permission, credential,
deployment configuration or Python behavior is changed by M3.2d.4c.

## R05 — initial strict managed inbound payload schema

The event object has exactly the listed fields, including event. worker.ready: worker_version and capabilities; task.started/completed: task_id and summary; task.progress: task_id and message; task.failed: task_id and code; tool.requested: task_id, request_id, tool_name, positive integer schema_version and parameters object; subagent.started: task_id, subagent_id and label; subagent.finished: task_id, subagent_id and outcome; output.delta: task_id, channel and text; worker.error: code and boolean retryable. Initial result: task_id and summary; correlated fault: task_id, code and boolean retryable. Unknown fields reject. These are provisional v1 managed observation/Task-response schemas, not final Tool-specific result schemas or arbitrary run-level command schemas. Summary/message/label/outcome limit 4096 UTF-8 bytes; output.delta text 16384 bytes; parameters object at most 128 top-level fields within existing frame limits. Only controller-admitted Tasks may be registered; up to 256 lifetime Task IDs, no reuse. Task-bound response must match both outstanding request and Task before consuming the ID. Task completion events remain observations; only controller retires a Task after outstanding requests settle. Subagent lifecycle and channel-specific semantics, outgoing commands and actual per-Tool schemas remain open. These bounds and field names are implementation choices subject to review, not new user-approved product requirements.
