# Managed Tool Registry and Policy Engine — M3.2d.4e

**Status:** design contract; documentation only  
**Revision:** R01  
**Date:** 2026-12-06  
**Depends on:** Agent Worker Protocol v1 and [Worker process supervision design](rust-agent-worker-sandbox.md)

This document defines how WinkTerm exposes its managed capabilities to
Agent Workers through a versioned Tool Registry and a central Policy Engine.
It is a contract for later implementation, not evidence that these Tools,
routes, adapters, UI or MCP integration exist. A Tool must not be advertised
as available until its adapter and acceptance tests are implemented.

## 1. Security and authority model

The Rust controller is the sole authority for identity, authorization,
Policy evaluation, approval, dispatch and result recording. Worker requests
are untrusted proposals. An Agent, Worker, MCP client, UI component or tool
argument cannot grant itself permissions.

Every dispatch is bound to server-resolved context:

- authenticated principal, account and role;
- Agent, Worker, Run and Controller identity;
- Task and request identifiers;
- Workspace identity and canonical path grant;
- Session and/or SSH Host/connection identity when applicable;
- credential/authorization lease generation;
- registered Tool ID and exact schema version;
- current Policy revision and capability profile.

IDs are references, not bearer credentials. Reject caller-supplied owner,
role, principal, policy, approval, credential, workspace-root or capability
claims. Resolve these from the authenticated run record and authoritative
registries.

Managed Tools are the only path for Agent access to WinkTerm-managed
Terminal, SSH, SFTP/filesystem, Git and Docker capabilities. MCP is an
adapter over this same registry; it must never call arbitrary backend routes
or bypass Policy. External CLI native tools that do not pass through WinkTerm
remain outside WinkTerm's authorization and audit boundary. Same-user Worker ambient filesystem, network and process access is likewise outside Managed Tool enforcement. A Worktree and IPC are not a sandbox.

## 2. Registry model and versioning

Each Tool registration is immutable for a given (tool_id, schema_version).
For v1, schema_version is an exact integer; a schema or security-semantics change requires a new version and registration. Unknown additional properties are rejected. No implicit minor-version compatibility. A run pins the exact registry revision and schema version
for every admitted request; a changed or removed registration invalidates
new requests, not an already-dispatched operation.

A registration contains:

| Field | Meaning |
|---|---|
| tool_id | Stable namespaced identifier, e.g. terminal.read |
| schema_version | Exact version, initially 1 |
| description | Short user-facing purpose; not an authority grant |
| input_schema | Strict structured schema, additional properties denied |
| output_schema | Bounded typed result schema |
| capability | Required capability identifier |
| target_kind | Workspace, Session, SSH Host, Git repository or Docker context |
| risk_class | Read, write, execute, destructive, credential-sensitive or network |
| effects | Declared side effects and idempotency class |
| limits | Input/output bytes, duration, concurrency and pagination bounds |
| approval_mode | none, conditional or always; Policy may require stronger approval |
| adapter | Internal adapter identifier; never a caller-selected route |
| status | planned, enabled, disabled or deprecated |

The registry rejects duplicate IDs/versions, invalid schemas, undeclared
capabilities, unbounded fields, unknown risk classes and adapter/status
mismatches. A Tool is discoverable only when status is enabled, its adapter
is present, its platform requirements are met, and the caller's Policy
permits discovery. Do not expose a hidden/disabled Tool as a usable schema.

Tool descriptions and schemas are metadata, not instructions. Tool output,
file content, terminal output and remote host responses are untrusted data.

## 3. Common request and result contract

A Worker Tool proposal contains only:

- request_id;
- tool_id and exact schema_version;
- task_id bound to the current run;
- structured parameters.

The controller derives all other context. Reject unknown fields and
non-canonical parameters. Validate size, type, enum, range, path and target
constraints before Policy evaluation. Canonicalize parameters once and use
the same canonical representation for Policy, approval digest, dispatch and
audit. Never approve one representation and execute another.

A dispatch result has a stable status:
- completed: adapter confirms the operation completed;
- rejected: schema, identity, target, lease or Policy rejected it;
- approval_required: exact request awaits an interactive decision;
- denied: approval was denied, expired or unavailable;
- failed: adapter reports a known failure;
- outcome_unknown: dispatch may have occurred but its result is uncertain;
- cancelled: cancellation and adapter termination are confirmed.

A timeout or broken transport after dispatch is outcome_unknown, not failed
or cancelled. Never automatically replay a mutating request. Reconciliation
must be a separate read operation or an explicit user-authorized retry.

Every result is bounded, typed and redacted. Do not return raw credentials,
private keys, vault plaintext, reusable tokens, arbitrary environment data,
unbounded file contents or raw process diagnostics. Large file data uses
bounded streaming/chunk APIs with per-chunk authorization and quotas.

## 4. Capability and risk taxonomy

Capabilities are narrow and action-specific:

| Capability | Intended scope |
|---|---|
| terminal.read | Read bounded output from one authorized Session |
| terminal.write | Submit input through the Session Input Coordinator |
| terminal.execute | Request an execution operation only through an explicit, separately approved policy |
| ssh.session.read | Read state/metadata of an owned SSH Session |
| ssh.session.connect | Establish a verified SSH Session to an approved Host |
| sftp.list/read | List or read bounded paths within an approved remote root |
| sftp.write | Upload or create remote files within an approved remote root |
| sftp.rename | Rename a bounded remote path |
| sftp.delete | Delete a remote file/directory; destructive |
| git.read | Read repository status, diff and metadata |
| git.write | Create a branch or modify index/worktree through a constrained adapter |
| git.commit | Create a commit; write/execute risk and always approval by default |
| docker.read | Inspect an explicitly selected Docker context |
| docker.lifecycle | Start/stop/restart/remove containers; destructive/availability risk |
| docker.exec | Execute inside a container; high risk and disabled until separately reviewed |

Risk classes are independent of capability names:

- read: no intended mutation; still subject to confidentiality and scope;
- write: creates or modifies data;
- execute: causes commands or processes to run;
- destructive: deletes, overwrites, resets or disrupts availability;
- credential-sensitive: accesses, changes or transmits authentication material;
- network: sends data to or receives data from an external endpoint.

A Tool may have multiple risk classes. The most restrictive applicable
Policy and approval requirement wins. Read is not automatically harmless:
reading secrets, private files or sensitive terminal output remains subject
to scope and redaction.

## 5. Initial Tool catalogue and availability gates

The following catalogue defines intended contracts, not enabled functionality.

### Terminal

- terminal.read: one server-resolved Session; bounded recent output; no raw
  PTY handle, arbitrary session enumeration or cross-owner access.
- terminal.write: one Session and bounded text/control input through the
  per-Session Input Coordinator. Human input has priority; Agent writes are
  serialized and never interleaved.
- terminal.execute: not a synonym for terminal.write. It must be a separate
  high-risk operation with explicit command semantics, current Session/Host
  binding and approval. No unrestricted shell RPC is introduced by this
  design. Initial implementation may omit it.

The current browser Terminal WebSocket contract is unchanged. A Worker does
not receive browser tickets or write directly to PTY/SSH actors.

### SSH and SFTP

- ssh.session.read exposes only owned Session metadata and state.
- ssh.session.connect requires an explicit Host/port/username target,
  verified host key, current authorization lease and user-approved
  credential selection. No credential reveal operation exists.
- sftp.list/read/write/rename/delete operate only on a server-bound SSH
  connection and a constrained remote root. Enforce existing byte, chunk,
  path, ownership and transfer-job bounds.
- sftp.delete and overwrite-capable writes are destructive/write operations
  and require approval according to Policy.

Saved SSH plaintext stays in the encrypted vault and the SSH subsystem.
The Agent receives neither private keys nor passwords. The adapter uses
existing owner-bound credential selection and host-key checks.

### Git

Git Tools are initially planned and disabled. The adapter must bind to a
registered Workspace/repository, reject path escape and never invoke an
arbitrary shell command. Read operations may expose bounded status/diff.
Mutating operations must declare exact affected paths and expected base
revision; commit requires a user-visible approval with a preview. No force
push, history rewrite, remote credential extraction or implicit push is
included in the initial catalogue.

### Docker

Docker Tools are initially planned and disabled. The adapter must bind to
an explicitly configured Docker context and must not mount the host socket
into a Worker. Read-only inventory is separate from lifecycle and exec.
Container exec, privileged mode, host mounts, network changes and destructive
operations are disabled until a separate threat model and native acceptance
exist. Docker daemon access is effectively host-level authority and must
never be treated as a low-risk convenience capability.

No Tool in this catalogue becomes available merely because its name appears
here. Registry status remains planned/disabled until implementation and
tests prove the adapter and its constraints.

## 6. Policy scopes and evaluation

Policy configuration is versioned and scoped Global, Workspace and Agent.
Session/Host context is a target binding and may add narrower restrictions;
it cannot broaden an upper-scope grant.

Evaluation is deterministic and fail-closed:

1. Authenticate the controller principal and validate the active run,
   Worker, Task, lease generation and target ownership.
2. Resolve the exact enabled Tool registration and schema version.
3. Canonicalize and validate parameters, target and declared effects.
4. Apply hard-coded safety invariants and Global Deny rules.
5. Apply Global, Workspace, Agent and target-specific restrictions.
6. Resolve capability grant and risk-specific approval requirement.
7. If any applicable rule denies, deny. Deny always wins.
8. If a required scope/rule is missing or ambiguous for a sensitive
   capability, deny. No implicit allow based on Agent prompt or tool request.
9. Recheck Policy revision, lease, target ownership and approval expiry
   immediately before adapter dispatch.

An explicit allow at a narrower scope cannot override a Global Deny or
safety invariant. A lower scope may narrow an allowed action, reduce limits
or require stronger approval. Conflicting limits resolve to the strictest
value (minimum byte/time/concurrency limit and narrowest path/target set).

Initial proposed policy defaults (review concrete grants and risk classes during implementation; not additional confirmed user architecture decisions):
- no capability is granted merely by registering a Tool;
- read capabilities require an explicit scoped grant;
- write, execute, destructive, credential-sensitive and network operations
  default deny unless explicitly granted;
- sensitive operations require approval even when a capability is granted,
  unless a later reviewed policy explicitly documents a safe exception;
- missing UI approval surface means immediate denial, never a queued
  background approval.

Policy updates increment a monotonic revision. New dispatches use the
current revision. Pending approvals are invalidated if any bound Policy,
lease, target, registration or canonical parameter changes. A Policy update
does not claim to forcibly stop every already-running operation; cancellation
uses the adapter's explicit termination contract.

## 7. Approval contract

Approval is an authorization decision for one exact operation, not a general
permission grant.

The approval record binds:
- approval_id and controller-internal single-use record/nonce (not an IPC credential);
- authenticated owner/principal and controller_id;
- agent_id, worker_id, run_id and task_id;
- tool_id and schema_version;
- canonical parameter digest and bounded human-readable preview;
- Workspace, Session, Host/connection and target identity as applicable;
- credential/lease generation;
- Policy revision and registry revision;
- creation time, expiry and required approver role.

The approval digest uses a deterministic canonical serialization with
unambiguous field boundaries and a cryptographic hash. The UI must render
the exact target, operation, affected paths/resources and material effects;
never ask the user to approve an opaque tool name alone.

Rules:
- approval is single-use and atomically consumed at dispatch;
- modified parameters, target, Task, Worker, lease, Policy or schema require
  a new approval;
- expiry, denial, approval-context disconnect, owner change or missing approval UI denies pending approval; GUI detach alone does not terminate already-authorized work;
- an Agent cannot approve its own request or submit approval tokens;
- replay and concurrent double-consumption are rejected;
- approval is not transferable to another Worker/run or another operation;
- Deny wins even if another scope previously allowed the operation.

For a long-running operation, approval authorizes admission of that exact
operation, not unlimited future calls. Re-check Policy and lease before
dispatch. If the adapter supports safe cancellation, expose its state
separately; do not infer cancellation from a UI action.

## 8. Input Coordinator and concurrency

The target Input Coordinator must serialize managed terminal writes per Session; the general coordinator is not yet implemented. Human input has priority over Agent input. A Tool call
must acquire a bounded admission slot, re-check Session ownership/lease and
must not interleave terminal control sequences or bytes with another writer.

Other mutating targets use target-scoped concurrency controls:
- SFTP writes/renames/deletes serialize conflicting paths and verify target
  identity before mutation;
- Git mutations serialize per repository and verify expected base revision;
- Docker lifecycle changes serialize per container/context;
- independent read operations may run concurrently within configured limits.

Do not hold global locks during network I/O. Use bounded queues and explicit
backpressure. Queue saturation returns a retryable busy response before
dispatch; it must not silently drop or duplicate a mutation.

## 9. Audit, redaction and observability

Record minimal structured metadata: request/approval IDs, principal and
Agent/Run references, Tool/schema, target IDs, risk class, Policy/registry
revision, decision, timestamps, duration, result status and sanitized error
code. Record parameter digests and bounded safe summaries, not raw secret
values or unrestricted file/terminal content.

Redact known sensitive fields and values before managed persistence, logging, rendering, forwarding or export. Arbitrary untrusted text cannot be guaranteed secret-free; raw PTY is outside this redaction guarantee.
Never log credentials, private key material, access tokens, approval nonce,
raw environment, full sensitive paths or unbounded command output. Tool
results are also untrusted content and must be marked as such in AI context.

Audit records are for this personal-use product's operational traceability;
this design does not introduce enterprise compliance retention or claim
tamper-proof external audit storage.

## 10. Errors and idempotency

Use stable error codes including:
- TOOL_NOT_FOUND / TOOL_VERSION_UNSUPPORTED;
- INVALID_PARAMETERS / PARAMETER_LIMIT_EXCEEDED;
- CAPABILITY_DENIED / POLICY_DENIED / POLICY_STALE;
- TARGET_NOT_OWNED / TARGET_STALE / LEASE_EXPIRED;
- APPROVAL_REQUIRED / APPROVAL_DENIED / APPROVAL_EXPIRED /
  APPROVAL_REPLAYED / APPROVAL_CONTEXT_CHANGED;
- RESOURCE_BUSY / RATE_LIMITED / OUTPUT_LIMIT_EXCEEDED;
- ADAPTER_UNAVAILABLE / ADAPTER_FAILED / OUTCOME_UNKNOWN;
- OPERATION_CANCELLED / TERMINATION_UNCONFIRMED.

Every adapter declares effects and idempotency explicitly. Reads can have side effects or network activity; do not assume idempotency merely from a read label. Mutations are not automatically
retried. An idempotency key, where supported, is scoped to owner, run,
Tool/schema, canonical parameters and a bounded retention window; it is not
a substitute for outcome reconciliation.

## 11. MCP and adapter boundary

MCP tools are generated from enabled Registry entries only. The MCP adapter
maps MCP calls to the same canonical Tool request and Policy pipeline.
It does not implement a second permission system, access backend state
directly or expose arbitrary URL/route invocation.

MCP stdio is the initial transport target. Remote Streamable HTTP remains
deferred until authentication, origin, network boundary, replay protection
and deployment exposure are reviewed. Global, Workspace and Agent MCP
configuration remain separate unless compatibility is proven.

## 12. Acceptance criteria

Before the Registry/Policy milestone is considered implementation-ready:

1. Unknown/disabled Tool IDs and unsupported schema versions are rejected.
2. Additional properties, malformed types, oversized inputs and invalid
   target bindings are rejected before dispatch.
3. Worker-supplied owner, role, capability, Policy and approval claims are
   ignored/rejected and cannot affect the principal.
4. Global Deny cannot be overridden by Workspace or Agent Allow.
5. Missing/ambiguous sensitive rules deny by default; limits resolve to the
   strictest applicable values.
6. Policy, lease, target, schema or parameter changes invalidate pending
   approval.
7. Approval is single-use under concurrent requests and cannot be replayed
   with changed parameters or context.
8. No GUI approval surface causes immediate denial.
9. Terminal Agent writes are serialized and human input has priority.
10. SFTP/Git/Docker adapters enforce their declared managed target binding; advertise only verified scopes and document remote path/race limitations. Unimplemented adapters are not discoverable.
11. Known secret canaries are masked/excluded across managed results, logs, UI, AI context and exports; untrusted content remains typed as untrusted. Raw PTY and arbitrary ambient output are not guaranteed redacted.
12. Timeout after dispatch is outcome_unknown and no mutation is retried.
13. MCP and any future API use exactly the same Registry/Policy pipeline.
14. Existing Python deployment and current Rust terminal/SSH/SFTP/AI behavior
    remain unchanged by this documentation-only milestone.

## 13. Follow-up implementation sequence

- **M3.2d.4f:** protocol parser/state machine and adversarial protocol tests.
- **M3.2d.4g:** platform provider interfaces and a minimal fixture Worker;
  reconcile the existing provider with the accepted process/IPC baseline.
- **M3.2d.4h:** local Worker supervisor, process lifecycle, bounded resources and native acceptance; launch remains disabled until required lifecycle, protocol and authorization controls are verified, not until a mandatory OS sandbox exists.
- **M3.2d.4i:** MCP stdio adapter over the accepted Registry/Policy pipeline.

No runtime Tool, route, Policy store, approval UI, dependency, credential,
permission, deployment setting or Python behavior is changed by M3.2d.4e.
