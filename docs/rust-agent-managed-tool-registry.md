# Managed Tool Registry and authorization contract — M3.2d.4e R01

Status: architecture review baseline. This document does not enable Worker launch or change an existing execution route.

## 1. Purpose and boundary

A Worker may propose a managed Tool operation. Only the Rust Controller may resolve its identity and target, validate the registered schema, evaluate current Policy, obtain human approval when required, dispatch the operation and report its result.

The Worker Protocol is transport and observation, not authority. An identifier, message, capability declaration, approval ID or successful protocol handshake is never sufficient authorization.

This contract applies to future Agent Worker Tools. It does not silently replace the existing Chat/Craft/Ask terminal preview flow. The existing flow is a separate implementation that may later be adapted to shared registry and policy primitives after regression tests.

## 2. Review of the current implementation

Reviewed at commit `118cd7aa44fb364438a8f8bc8e92ba44b4527582`.

| Component | Existing behavior | Gap before Worker integration |
|---|---|---|
| `ai_tool.rs` | Provider-specific parsing for one `terminal_exec` proposal; rejects unknown argument fields | No server-owned multi-tool registry or per-tool schema lookup |
| `ai_approval.rs` | One pending approval per Chat socket; 60-second expiry; exact proposal retained server-side; context and single-use consumption checked | Context has owner/conversation/generation/terminal instance/scope, but no Worker run, Task, Tool schema, canonical parameter digest or Policy revision |
| `ai_ws.rs` | Chat WebSocket checks a live `ApiLease`, target identity, route stamp and execution setting; approval and execution are handled in the Chat socket | Chat-specific orchestration and direct Local/SSH executors are not a reusable Worker dispatch boundary |
| `worker_protocol.rs` | `tool.requested` validates request/task IDs, tool name syntax, positive schema version and a bounded parameters object; request/Task correlation is tracked | No lookup against a registered Tool or validation against its exact parameter schema |
| `ai_target.rs` | Resolves existing Local/SSH session handles and checks owner/instance identity | No general Worker run context or Workspace/Host target resolver |
| `terminal.rs` | Local PTY input is serialized through a bounded FIFO queue; optional checks run before queued operations | FIFO serialization is not user-priority arbitration |
| `ai_ssh_exec.rs` / `ai_local_exec.rs` | Separate, bounded direct command executors with approval/authorization checks | They are not a typed Tool adapter registry; SSH cancellation cannot guarantee remote process termination |
| `worker_native.rs` / `worker_supervisor.rs` | Native process fixture and lifecycle model exist | Production Worker launch, Task admission, Tool dispatch and managed authorization remain disabled |

The current Worker protocol already distinguishes proposal observations from controller-owned events and correlates requests to registered Tasks. That is a useful foundation, but it is not a Tool authorization implementation.

## 3. Registry contract

### 3.1 Authority and registration

- The Registry is owned by the Rust Controller and populated only by built-in, reviewed adapters in this increment.
- A Worker cannot register, replace, enable, version-bump or describe executable Tools.
- External plugins and dynamic registration are out of scope until a separate trust and lifecycle design is approved.
- Tool names are stable, namespaced identifiers. A name is meaningful only with an exact positive `schema_version`.
- Unknown names, unsupported versions, missing adapters and duplicate registrations fail closed.

### 3.2 Descriptor

Each registered Tool descriptor contains:

- canonical `tool_name` and exact `schema_version`;
- human-readable description for approval UI;
- strict parameter schema and typed validator;
- risk class: `read_only`, `mutating`, or `sensitive`;
- target kind: `none`, `workspace`, `local_session`, `ssh_session`, or `host`;
- required capability identifiers;
- Policy key and adapter identifier;
- output/result schema and bounded input/output limits.

The descriptor is immutable for the lifetime of a run. A registry revision identifies the exact descriptor set used for admission. Do not accept a Worker-provided schema, risk class, target, adapter, Policy key or revision.

### 3.3 Proposal wire contract

A Worker `tool.requested` event contains only:

- `request_id`;
- controller-bound `task_id`;
- `tool_name`;
- exact `schema_version`;
- structured `parameters`.

The Controller validates the envelope and correlation first, then resolves the descriptor and validates parameters against that descriptor. Per-Tool validation rejects unknown fields, wrong types, missing required fields, out-of-range values and unsupported combinations. The existing 1 MiB frame ceiling and 128 top-level parameter-field ceiling are transport/parser ceilings, not permission to accept arbitrary nested or unbounded data. Each Tool declares stricter measured limits.

Worker proposals must not contain `owner_id`, role, credential, target/session/host/workspace path, approval state, Policy decision, executable path, shell command chosen outside the registered Tool schema, or controller-only event fields. Such fields are rejected rather than ignored.

## 4. Controller-resolved execution context

Before Policy evaluation, the Controller constructs a non-deserializable context from its authenticated run record:

- principal/owner and live credential lease;
- `agent_id`, `worker_id`, `run_id`, and `task_id`;
- registry revision and Tool descriptor;
- controller-resolved Workspace, Session, Host or other target identity;
- target instance/generation handle;
- request correlation and bounded deadline/resource budget.

The Worker may refer to a Task and request ID already registered for that run. It cannot choose or override the principal, target, workspace root, host connection, terminal handle, permission or lease. Re-resolve and compare the exact live target immediately before dispatch.

A same-user Worker process is fault isolation, not an OS sandbox. Managed Tool Policy controls only operations routed through the Registry; it does not restrict the Worker's ambient OS access.

## 5. Policy and approval decision

### 5.1 Policy precedence

The initial decision set remains compatible with existing project behavior:

- `deny`: deny every request for the applicable Tool/policy key;
- `read_only`: allow only registered read-only Tools; reject mutating and sensitive Tools;
- `ask`: allow eligible read-only Tools under their declared read-only policy and require a fresh human approval for mutating Tools.

Deny always wins. Sensitive Tools are denied by default and remain unavailable until an explicit administrator-controlled policy enables a reviewed use case; when enabled, they still require explicit approval. No implicit `auto` or provider-controlled allow mode is introduced.

The Controller evaluates the current policy on every dispatch. Policy changes invalidate pending approvals whose captured policy revision no longer matches. A policy snapshot is evidence, not a substitute for the live check.

### 5.2 Approval binding

A pending approval is bound to a digest of the canonical tuple:

`tool_name + schema_version + canonical_parameters + principal + credential_generation + agent_id + worker_id + run_id + task_id + workspace_id + target_kind + target_id + target_instance + policy_revision + expiry`.

The digest is computed by the Controller after strict validation and canonicalization. The approval record also retains the typed validated request; a digest alone is not executable data.

- Approval IDs are random, opaque, server-created, single-use references; they are not bearer credentials.
- Never store or send the raw access key as part of the approval.
- Any parameter, Task, run, target, owner/lease, registry or Policy revision change invalidates the approval and requires a new proposal.
- Approval expires on a monotonic deadline and is consumed exactly once.
- Approval UI displays the exact Tool, target, risk, validated parameters and meaningful effects. Truncated or ambiguous display must not be approvable.
- If no authorized interactive approval surface is available, deny immediately; do not queue a future approval.
- The Worker cannot approve itself or report an approval result.

The existing Chat `ApprovalSlot` remains valid for its current socket-bound terminal flow, but must not be reused as the Worker approval store without extending its context and tests.

## 6. Dispatch and Session Input Coordinator

After Policy and approval, the Controller produces a one-shot, non-cloneable authorized call. The adapter rechecks the live lease, target instance, Task/run state, registry revision and current Policy immediately before the side effect. Adapters accept typed validated parameters, not raw Worker JSON or arbitrary executable paths.

Terminal operations use a controller-owned Session Input Coordinator. All user and Agent writes to one Session are serialized through the same actor; the Worker never receives a PTY/SSH actor handle. User-interactive input has priority over Agent writes. Queue capacity is bounded, Agent requests are rejected when full, and a user action can pre-empt or invalidate a not-yet-dispatched Agent write. Resize and close operations retain explicit ordering semantics. FIFO serialization alone does not satisfy this priority requirement.

Local and SSH targets retain their existing owner, connection, host-key and live lease checks. An SSH channel close is not proof that a remote process stopped.

## 7. Results, retries and audit

- The Controller alone emits `tool.started`, `tool.completed`, `tool.failed` and approval-resolution events.
- Every result/fault must match one outstanding request and its Task exactly once.
- Result schemas are Tool-specific, bounded and redacted before forwarding or persistence.
- A timeout, Worker crash or transport loss after dispatch is an unknown outcome. Do not automatically replay a mutating operation.
- Record bounded metadata: Tool/schema, principal and target IDs, Task/run, policy decision/revision, approval reference, timestamps, outcome and cleanup evidence. Do not persist raw secrets or unrestricted terminal output as audit metadata.
- A GUI disconnect does not silently revoke an otherwise authorized run, but any operation requiring interactive approval is denied if its approval surface is unavailable.

## 8. Required adversarial tests

Before enabling any Worker Tool dispatch, tests must cover:

1. Unknown Tool, unsupported schema version, missing adapter and duplicate registry entry.
2. Unknown/missing/extra parameters, wrong types, oversized nested values and canonicalization stability.
3. Forged owner, role, target, Workspace, Session, Host, Policy, adapter and approval fields.
4. Cross-run/cross-Task request IDs, replayed requests and mismatched response Task IDs.
5. Deny precedence, read-only/mutating mismatch, sensitive default-deny and policy revision changes.
6. Approval digest mismatch, altered parameters/target/Task, expiry, denial, duplicate consumption and unavailable approval UI.
7. Credential rotation/revocation, role downgrade, owner deletion and target replacement immediately before dispatch and during long-running operations.
8. User input priority, non-interleaving, bounded queue overflow, close/resize races and cancellation before dispatch.
9. Unknown outcome after side effect: no automatic replay; explicit reconciliation required.
10. Result schema violations, output bounds, redaction and controller-only event forgery.

Linux, Windows and macOS 15 must each pass applicable native Session/IPC acceptance. Fixture process tests alone do not enable production Worker launch.

## 9. Implementation sequence

- **R01 — Contract review (this commit):** inventory existing modules, record gaps and establish the Registry/Policy/approval/Session arbitration contract. Documentation only.
- **R02 — Registry types (implemented):** immutable built-in descriptors, exact schema/version lookup, bounded closed-world parameter/result validation and adversarial schema tests. No dispatch; the built-in registry remains empty until a reviewed adapter is approved.
- **R03 — Policy evaluator: implement deny/read-only/ask precedence, risk-class checks and registry/policy revision snapshots. No dispatch.
- **R04 — Worker approval broker:** bind approvals to canonical request and controller-resolved run/Task/target context; expiry, invalidation and one-shot consumption tests. No dispatch.
- **R05 — Session Input Coordinator:** unify user/Agent operation ordering with user priority and bounded queues; preserve current terminal behavior.
- **R06 — Adapter boundary:** create typed adapters that accept only authorized calls; do not connect Worker transport yet.
- **R07 — Controller integration:** connect `tool.requested` to Registry → Policy → approval → adapter, with request/Task correlation and adversarial integration tests.
- **R08 — Native acceptance:** validate all required platforms, controller loss, cancellation, unknown outcomes and cleanup evidence. Production launch remains disabled until all release gates pass.

## 10. Explicit non-goals

This increment does not add a public Worker route, arbitrary shell RPC, dynamic plugin installation, new credential transport, OS sandbox, automatic retry, enterprise authorization service or new dependency. It does not modify the legacy Python backend or existing browser terminal protocol.


## 11. R02 implementation record

R02 adds `backend-rust/src/managed_tool_registry.rs` and exports the module from the Rust crate. The Registry has no public registration or mutation method; only crate-owned reviewed built-ins can populate a snapshot. The current built-in snapshot is intentionally empty, so this change does not make any Worker Tool executable.

Each immutable descriptor carries a namespaced Tool name, exact positive schema version, description, risk class, target kind, required capability identifiers, Policy key, adapter identifier, parameter schema and result schema. Lookup distinguishes an unknown Tool from an unsupported schema version. Duplicate name/version pairs and registry capacity overflow fail closed. A deterministic SHA-256 RegistryRevision is calculated from the sorted descriptor snapshot.

The recursive closed-world schema supports null, boolean, bounded strings and enumerated strings, bounded integers/numbers, bounded arrays and nested objects with required/optional fields. Unknown object properties, missing required fields, wrong types, invalid ranges, excessive nesting and oversized serialized payloads are rejected. Parameters must have an object root; results have an independent schema and validator. The existing Worker envelope parser already rejects duplicate JSON object keys before constructing the JSON value.

The `adapter_id` is descriptor metadata only in R02; adapter existence, Policy evaluation, approval and dispatch are not implemented here and remain later milestones. The Registry is not yet connected to `worker_protocol::ToolRequested`, and it does not replace the Chat/Craft/Ask terminal proposal flow.

Nine unit tests cover empty built-ins, exact lookup/version handling, duplicate/capacity rejection, deterministic revisions, strict parameters, strict results, nested array and byte limits, invalid schema definitions, and descriptor metadata validation. No dependency, route, Worker process, Python backend or existing terminal execution behavior changes.

Next R03: implement the separate deny/read-only/ask Policy evaluator and risk-class precedence. Keep the Worker dispatch path disabled.


## M3.2d.4e-R05-R08 — GitHub-hosted macOS 15 ARM64 CI

R07 commit 70108b34001071a5274486bfa24135fe1bd74dce passed Rust CI #364 (47793370440; six jobs) and Codex CI #114 (47793370553; four jobs). The user selected only GitHub-hosted macos-15 ARM64 runners. Rust CI now fixes macos-15 for PR and manual runs, checks ARM64 and macOS 15, and retains all existing test steps. The Codex workflow keeps all four target diagnostics, using an explicitly checked x86_64 cross-build with vendored OpenSSL and Rosetta for the Intel target on the ARM64 host. This is translated compatibility, not native Intel hardware validation. Both executable architectures and actual version/login diagnostics must pass; missing Rosetta or build failures fail closed. No self-hosted runner, production code, new Tool or Worker dispatch is enabled. CI pending; Session Input Coordinator and subsequent adapter acceptance remain separate.


## M3.2d.4e-R05-R09 — Diagnose translated Codex probe failure

R08 1375f2dfd7f79d91c41b653064334f9fa4e738c4: Rust CI #365 (48005863673) passed all six jobs. macOS job 147271795395 confirms macos-15-arm64, macOS 15.8.2 and eight native Worker fixture tests. Codex CI #115 (48005863588) passed Linux, Windows and native ARM64; x86_64 job 147271795282 passed Rosetta availability, cross-build, pinned archive verification and executable architecture checks, then failed the real version-only probe. The existing harness discarded the diagnostic failure category; exact root cause is not established. R09 preserves only fixed Unix supervisor failure categories and numeric child exit status, adds regression tests for the redaction boundary and records allowlisted error categories, elapsed time and output sizes in the CI harness. The 10-second probe deadline, cleanup checks, executable hash, expected version/login results and all existing required jobs remain unchanged. No raw child output is logged, and no fallback or automatic retry can turn a failed probe into success. ARM64-only hosted runner policy remains unchanged; native Intel hardware acceptance is not claimed. CI pending; do not advance to R06 Adapter Boundary until both required workflows pass.


## M3.2d.4e-R05-R10 — Bounded Rosetta version-probe startup allowance

R09 db6cf90f3ee49474ca3df80b7cba6baf38d841c6: Rust CI #366 (48010682408) six/six passed; Codex CI #116 (48010682349) three/four passed. x86_64 job 147287583189 passed cross-build and executable checks, then reported category Offline Codex probe timed out, stage version-only, elapsed_seconds 14.018, returncode 1, stdout_bytes 0 and stderr_bytes 37. The immediate cause is the existing 10-second probe timeout; cold translation overhead is a hypothesis, not a proven underlying cause. R10 follows Apple's documented sysctl.proc_translated check (https://developer.apple.com/documentation/apple-silicon/about-the-rosetta-translation-environment) and selects a fixed 30-second deadline only for version probes when WinkTerm is a confirmed translated macOS x86_64 process. Native and unknown states and all login-status probes retain 10 seconds. No caller/environment timeout override, retry, changed exit/version assertion, weakened output or cleanup check, or changed runner policy. Adds a deadline unit test and requires that it observe 30 seconds in the actual translated CI process. Logs elapsed time on successful real version/login diagnostics as well. 30 seconds is a bounded engineering choice pending validation, not a measured upper bound or proof of root cause. All four Codex target jobs remain required; native Intel hardware acceptance remains separate. CI pending; no production Worker dispatch or Adapter Boundary advancement.


## M3.2d.4e-R05-R11 — Isolate translated probe hang and fixture spawn contention

R10 a8f10f77ee1576ae9421d45c8034545b8488e417: Rust CI #367 (48015665998) five/six passed; Linux job 147303976945 failed at the first fixture spawn (ETXTBSY/26), 346 library tests passed and one failed; subsequent Linux checks did not run. Codex CI #117 (48015665993) three/four passed; translated job 147303977012 verified the actual 30-second deadline, then timed out again at version-only (33.794 seconds overall). More timeout alone did not resolve it. R11 retains the fixed deadlines and mandatory translated acceptance. Linux fixture uses distinct executable inodes, bounded test-only retries for rejected ETXTBSY spawns (at most ten 20 ms waits), and exact negative error assertions. Concurrent fork descriptor inheritance is a plausible explanation, not independently reproduced. On a translated version failure, run a separately built ARM64 WinkTerm supervising the same pinned x86_64 binary, and a direct native-Python launch of that binary with a fresh private root and fixed environment. Report only numeric/fixed classifications; comparisons occur after failure, never turn it into success and may be affected by prior translation/cache state. No credential use, sign-in, inference, relaxed acceptance or extra timeout escalation. Native Intel hardware acceptance remains separate. CI pending.


## M3.2d.4e-R05-R12 — Upstream hang observation and serde_json security update

R11 de5eff697cd7e94a5e31287c43bda24c02649fa1: Rust CI #368 (48020497317) five/six succeeded, macOS Keychain job 147320098385 cancelled; job log endpoint returned BlobNotFound/404, cause unavailable. Linux job 147320098170 passed all 347 library tests, including fixture correction; its existing non-blocking OSV advisory report nevertheless failed with RUSTSEC-2026-0649, -0650 and -0659 against serde_json 1.0.154. Codex CI #118 (48020497250) three/four passed. x86_64 job 147320096953 reported timeout in translated WinkTerm (33.810 s), native ARM64 WinkTerm (10.225 s), and direct native Python (30.028 s). The direct reproduction rules out WinkTerm as a necessary condition for the hang; root cause still unknown. Upstream openai/codex #23802 and #61288 concern different versions/macOS 26 and are diagnostic leads only. R12 adds read-only codesign verification and a bounded sample of the direct child on its existing timeout path; only fixed marker names and status codes are logged. No signing changes, security-policy bypass, deadline escalation or acceptance relaxation. Independently raises serde_json minimum to 1.0.157 and updates its single lock entry using official crates.io-index checksum and compatible existing dependencies; no cargo resolver was available locally, CI --locked must validate the graph. OSV confirms fixes for -0649 and -0650 in 1.0.157; -0659 public details not yet verified, do not claim clean audit. Existing audit reporting policy unchanged. Both workflows and native macOS jobs must pass; inspect the actual advisory report independently. CI pending.


## M3.2d.4e-R05-R13 — Separate CI translation preparation from compatibility acceptance

R12 68f10f80db79185f38f7ec23c445d3821badd875: Rust CI #369 (48032705224) all six jobs passed, Linux 347 library tests passed, OSV scan 229 locked versions and zero matches. Codex CI #119 (48032705286) initially had both macOS jobs cancelled without downloadable logs; retry also cancelled them without steps. Individual x86_64 retry job 147400627674 reached all build steps, verified translated deadline, then failed the version-only probe (33.704 s); native ARM64 supervisor comparison timed out (10.213 s), codesign --verify --strict returned 0, process sample unavailable, direct version comparison succeeded (27.143 s, exit 0, exact version, no stderr). ARM64 job 147400692584 was cancelled. Translation startup/cache overhead is a plausible but unproven explanation. R13 adds a mandatory CI-only preflight of the verified same x86_64 Codex executable, with a separate private root and fixed sanitized environment, one 90-second bounded direct version attempt, process-group kill on timeout and exact expected version/no stderr. No sign-in or inference. The existing translated WinkTerm version and empty-root login probes must still pass unchanged, with their existing production deadlines and cleanup requirements. Failure of preflight or any actual probe fails CI. The preflight may warm Rosetta caches: this explicitly validates translation-prepared compatibility rather than cold-start latency or native Intel hardware. No change to runner policy, security settings, dependencies or production code. Both workflows must be verified when triggered; no R06 advancement yet.


## M3.2d.4e-R05-R14 — Preserve persisted terminal preference fields and reduction consent

R13 8d789d82febd3aa81265b9ba7846c2edbaaf1320: Codex CI #120 (48050143583) x86_64 job 147421494308 succeeded: isolated translation preparation 65.344 s, WinkTerm version 3.284 s, empty-root login 0.526 s, pinned 0.173.0; Linux and Windows passed, ARM64 job 147421494291 cancelled (log 404). This validates prepared Rosetta compatibility, not cold-start/native Intel acceptance. Rust CI #370 (48050143546) still queued overall, Linux job 147421495450 failed browser backend E2E at the scrollback precondition before sending the PTY growth command; 347 library tests and zero OSV matches passed. macOS Keychain queued at inspection. Existing stage label conflated the precondition with command sending; actual persisted/mounted values not captured. TerminalAppearance used full stale render snapshots in field edits, permitting unrelated preference overwrite on remount/pending storage notification and stale reduction comparisons. R14 patches only the edited field against the current stored snapshot and compares reduction consent to current stored capacity. Adds browser regression for a stale-render font edit and cancelled reduction that looks like an increase in stale UI, plus numeric diagnostics at the exact precondition. Existing real PTY, scrollback growth/eviction and socket assertions remain mandatory. The stale snapshot bug is established from code, but its causation of the observed intermittent failure is not yet proven. No change to Rosetta preparation, production backend, dependencies, runner policy or existing security checks. CI pending.
