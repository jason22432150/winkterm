# Agent Worker process isolation and supervision — M3.2d.4d R02

Status: corrected design contract; implementation and native acceptance pending.
Historical R01: commit 41883e0660e2bb98ae937f84574427e5586e3fe3.
This filename is retained for existing links. The R01 mandatory OS sandbox
design is superseded, not an additional requirement.

## 1. Authority and accepted architecture

Source: WinkTerm_AI_Implementation_Handoff_v1.md (2026-11-13), a summary of
121 accepted decisions, especially #039, #040, #008, #010, #070, #73,
#77, #80–85 and #104–108.

- Worker/plugin: independent local OS process and IPC for fault isolation,
  not a mandatory OS security sandbox. Same-user execution has ambient
  filesystem/network/process authority under the OS account. It is not
  appropriate to run arbitrary untrusted executables as if they were isolated.
- Local IPC uses inherited private pipes for child communication, and OS
  ACLs on future Named Pipe/Unix Socket endpoints. No additional IPC token.
  Controller-side run binding and IDs are not bearer credentials.
- Default Agent workspace is a Git Worktree; shared directories are allowed
  when configured. Neither cwd nor Worktree confines OS file access.
- Managed Tool requests always pass the authoritative Policy Engine, including
  exact-context approval, global Deny precedence and live lease checks.
  This controls WinkTerm-managed operations, not all OS actions.
- Native external CLI Agents use their PTY; do not interpret private CLI
  events or promise interception of native tools. Structured Worker
  events apply to managed Worker adapters.
- Closing the GUI alone does not end a run that meets its authorized
  lifecycle conditions. No available interactive approval surface means
  deny operations that need approval immediately, not background queuing.
- OS Sandbox hardening (Landlock, seccomp, namespaces, cgroups, App Sandbox,
  AppContainer or dedicated accounts) is not a baseline requirement.
  Any optional addition requires a separate reviewed decision and measured
  platform evidence; never silently claim it is enabled.

The previous provider interface and fixture code are experimental and remain
unconnected to production launch. Existing safety checks must not be removed
merely to enable launch. Replace the incompatible admission contract before
implementing a native provider. No public execution endpoint is authorized.

## 2. Launch and executable identity

Accept an explicitly configured executable and argv, not a shell command or
an executable supplied by a remote request. Resolve an absolute path and
check platform compatibility, file identity and configured permissions
before launch. Recheck as close to spawn as practicable; do not claim these
checks eliminate same-user replacement races. Version probes execute code:
only use authorized executables with bounded output and deadlines. Never
automatically install, download or change runtime environments.

Use a controller-owned process handle, fresh run identity, private stdin/
stdout/stderr and explicit working directory. Limit inherited handles and
environment to what the configured runtime actually needs. Do not pass
WinkTerm access keys, SSH vault plaintext, unrelated provider credentials
or browser tickets. Do not claim an environment allowlist prevents same-UID
access to files, credential helpers, keychains or other OS resources.
WinkTerm-managed secrets stay with the appropriate adapter; any explicitly
authorized provider secret must be scoped to its Agent/Worker and masked.
No extra handshake secret or IPC token. Never export the managed vault.

## 3. Workspace and network

Resolve Workspace identity and configured Worktree/shared-directory choice.
Managed filesystem operations validate canonical target paths, scope and
authorization at dispatch, including traversal and link handling appropriate
to the adapter. Do not advertise stronger confinement than can be enforced;
remote path resolution and concurrent replacement have limitations.
The Worker's working directory is not a filesystem security boundary.

Managed network calls follow registered capabilities and Policy; same-user
Worker ambient network access is not thereby restricted. No Worker protocol
listener is exposed to LAN or the Internet in this increment. Any optional
OS-enforced network policy must be independently verified, never inferred
from an environment or managed Tool policy.

## 4. Native process lifecycle

Linux/macOS: use owned child handles and a dedicated process group or
equivalent supervised mechanism. Windows: evaluate Job Objects with
assignment before descendants can start and kill-on-close where applicable.
These are lifecycle controls, not filesystem or network sandboxes. Keep
macOS 15 build baseline; no privileged installation or mandatory separate UID.

Report actual support, applied controls and observed termination separately.
Do not treat an inspection report as evidence that a future process was
contained or reaped. Fail closed if a required lifecycle/IPC control for the
configured baseline cannot be provided; optional unavailable OS hardening
must not deny the accepted baseline merely because it is not a sandbox.
Never downgrade a specifically approved stronger profile silently.

Bound concurrent runs, protocol frames, outstanding requests, queue sizes,
output retention, startup/idle/run deadlines and diagnostic reads. Select
production values from measurements; initial parser/fixture bounds are
provisional. CPU, memory, process count and disk quotas must not be labelled
enforced unless measured native controls actually enforce them. Avoid
enterprise-style infrastructure for personal use.

## 5. Stop, cancellation and cleanup

Distinguish Stop Generation, Cancel Task, Interrupt Terminal, Stop Subagent
and Kill Worker. Do not automatically replay, restore or retry an uncertain
mutation or crashed task. Unknown restart requires manual confirmation.
GUI detach and Worker transport failure are different events.

1. Stop admission and revoke controller-side run authority.
2. Send a graceful-stop command while its command pipe is still usable;
   drain bounded output, then close the command side as appropriate.
3. After the grace deadline, terminate the owned process/group/job if needed.
   Wait for the direct child and record actual tracked descendant status.
4. Close handles and clean per-run temporary data. Record cleanup failure
   separately from process exit, without pretending termination is confirmed.
5. Release resources based on actual ownership/cleanup evidence; do not
   reuse a stale process ID or mark cancellation complete on a signal alone.

Keep termination_unconfirmed as a nonterminal stopping observation when
required process evidence is missing. Distinguish cleanup pending from
confirmed process exit. A process may detach/escape a group or run remotely;
do not guarantee all such descendants or remote SSH commands are killed.
Controller abnormal death requires a tested local lifecycle mechanism,
not a promise based on the parent PID. Terminal Service/Session Host
requirements are separate from Agent Worker lifecycle.

## 6. Acceptance and release gates

Before enabling any real Worker, verify configured executable/argv, private
IPC and OS permissions where applicable, run binding, current authorization,
exact approval, user-priority input arbitration, protocol lifecycle and
request correlation, queue/output/deadline bounds, absence of deliberately
inherited secret canaries, graceful/forced termination, direct-child
reaping, tracked descendant behavior, controller loss and honest failure
reporting. Verify native Linux, Windows and macOS 15 behavior separately.
Fixture tests and cross-compilation alone are insufficient.

Known secret fields must be excluded and known values masked in managed
logs/context/results/exports; arbitrary untrusted output is not guaranteed
secret-free. Raw terminal PTY output is not a redacted audit log.
No sandbox escape tests are required for a same-user process baseline
that makes no OS sandbox claim. Do not claim ambient access is blocked.
Optional hardened profiles require separate negative tests of their
actually enforced controls.

## 7. Implementation order

M3.2d.4e: reconcile managed authorization contract.
M3.2d.4f: complete parser/state-machine and logical request correlation.
M3.2d.4g: replace experimental mandatory-sandbox provider contract with
honest process/IPC lifecycle evidence and keep fixture coverage.
M3.2d.4h: integrate bounded pipes and native supervision only after the
earlier contracts are reconciled; production launch remains disabled
pending acceptance. M3.2d.4i: MCP stdio adapter over accepted Registry.

This correction changes documentation only. No permission, dependency,
route, process launch, Python behavior or existing CI requirement changes.
