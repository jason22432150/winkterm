# Agent Worker Launch Sandbox — M3.2d.4d

**Status:** platform design contract; documentation only  
**Revision:** R01  
**Date:** 2026-12-06  
**Depends on:** [Agent Worker Protocol v1](rust-agent-worker-protocol.md), [External Agent scope](rust-external-agent-scope.md)

This milestone specifies how the Rust controller may resolve and launch a
Worker, constrain its inherited authority, deliver run-scoped secrets,
enforce resource limits and prove process-tree shutdown. It does not add a
launcher, sandbox implementation, dependency, privilege, endpoint or
automatic installer. A Worker must remain disabled until the selected
platform provider passes the acceptance tests in this document.

## 1. Security objectives and threat model

Treat Worker code, Agent prompts, workspace files, tool output and all
Worker-produced messages as untrusted. A Worker may be compromised, may
spawn descendants, may intentionally flood pipes, may attempt to read
unrelated files or credentials, may bind a listener, and may ignore shutdown.

The launch boundary must:

1. Give a Worker only its selected executable, explicit arguments, minimal
   environment, one resolved workspace grant and explicitly approved
   capabilities.
2. Keep WinkTerm account credentials, SSH vault plaintext, API keys not
   assigned to that Worker, browser tickets, signing keys and unrelated
   process handles outside the Worker.
3. Prevent accidental shell interpolation, inherited secret leakage,
   unbounded process trees, unbounded output and orphaned descendants.
4. Make the effective isolation level observable and machine-readable.
5. Fail closed when a required control is unavailable. A weaker launch must
   never be labelled sandboxed or silently substituted.

The design does not claim to stop kernel exploits, privileged administrators,
physical access, malicious OS extensions, or a compromised host. OS sandbox
controls are defense-in-depth, not a substitute for keeping the host patched.

## 2. Launch admission and executable resolution

The controller accepts a configured Worker definition, not an arbitrary
shell command. A definition contains:

- Worker kind and adapter identifier;
- absolute executable path or a managed, explicitly registered installation;
- expected executable identity/version constraints;
- argument vector as separate strings;
- requested capability profile;
- resolved Workspace grant and optional read-only/read-write mode;
- explicit network profile;
- resource profile and startup/task deadlines.

Resolution rules:

1. Do not invoke a shell, command interpreter, sh -c, PowerShell -Command,
   batch file or shell-escaped command string. Use a native process API with
   an argument vector.
2. Do not trust ambient PATH lookup. Resolve to an absolute path during
   configuration and persist the selected path and observed version.
3. Resolve symlinks and inspect the final target. Require a regular executable
   file; reject directories, device nodes, unexpected reparse points and
   paths outside the configured executable roots.
4. Record canonical path, file identity (where the OS provides it), size,
   modification metadata, version output and optional SHA-256. Revalidate
   identity immediately before launch; if the target changed, block launch
   and require re-approval. Hash/version metadata is evidence, not a
   publisher signature.
5. Never download, update, replace, chmod or install an external Agent
   automatically. Installation and updates remain user-controlled.
6. Do not infer trust from an executable filename such as codex, claude,
   python or node. The configured identity and selected adapter determine
   the launch policy.
7. Reject NUL and control characters in executable paths and arguments;
   bound argument count and total encoded argument bytes.
8. Keep secrets out of argv. argv may be visible to same-user process
   inspection tools and crash/diagnostic reports.

A configured runtime such as Python or Node is a Worker executable only
when its script/module entry point is explicitly configured and verified.
The controller must not append untrusted shell fragments or evaluate
workspace text as a launch command.

## 3. Working directory and filesystem grants

The controller resolves the Workspace root before launch and passes only
that canonical root as the Worker working directory. A path string supplied
by the Worker is never itself proof of a grant.

- Default Workspace access is read-only.
- Write access is a separate capability and is granted only for the selected
  Workspace; it does not grant access to the user's home directory,
  application data, SSH vault, browser profiles, other repositories or
  arbitrary absolute paths.
- Temporary files use a per-run directory with restrictive owner-only
  permissions and unpredictable names. Remove it only after descendants
  are confirmed stopped; retain minimal sanitized failure metadata if
  cleanup fails.
- Reject path traversal, symlink escapes, junction/reparse-point escapes
  and hard-link surprises. Canonicalize and enforce boundaries at the
  filesystem operation, not only at initial path selection.
- Workspace grants do not imply permission to read secrets found in files.
  Secret redaction and managed-tool Policy remain independent controls.
- If the platform provider cannot enforce the requested filesystem scope,
  deny sandbox-required launch. Do not treat a changed HOME or working
  directory as a filesystem sandbox.

The implementation must use race-resistant OS primitives where available
(open relative to a trusted directory handle, no-follow semantics, stable
file identity). A canonicalize-then-open sequence alone is not sufficient
against concurrent path replacement.

## 4. Environment and inherited handles

Construct a fresh environment from a versioned allowlist. Never inherit the
entire parent environment.

Allowed baseline values are limited to values needed for process startup,
such as a controlled PATH containing only approved runtime directories,
locale/encoding, temporary directory, HOME pointing to a per-run profile,
and platform-required system variables. Exact keys are platform-specific
and must be reviewed in code.

Deny by default, including common ambient credentials and control channels:
SSH_AUTH_SOCK, cloud credential variables, package registry tokens,
Git credential helpers, GH_TOKEN, GITHUB_TOKEN, OPENAI_API_KEY, provider API
keys, proxy variables, shell startup variables, dynamic-loader injection
variables, debugging/instrumentation variables and inherited
application-specific secrets. A capability may add one narrowly scoped
value only after Policy approval and redaction tests.

- Never copy the parent environment wholesale and then delete a short deny
  list; new variables added by the OS or another app could leak later.
- Do not inherit stdin/stdout/stderr handles other than the three explicit
  Worker pipes. Mark all other descriptors/handles close-on-exec or
  non-inheritable.
- Do not inherit SSH agent sockets, browser debugging sockets, keychain
  sessions, listening sockets, database handles or the controller's
  administrative IPC handles.
- Set a minimal controlled HOME and XDG directories. This does not imply
  that the OS sandbox can prevent all same-user file access.
- stderr is untrusted diagnostic text. Apply byte/rate limits and redact
  before logging or UI display.

External Agent login credentials are not imported, copied or discovered by
WinkTerm. If a user deliberately configures an external CLI that already
uses its own login state, the controller must make the resulting access
scope explicit; the default isolated profile must not silently expose the
user's normal CLI credential directory.

## 5. Run-scoped secret delivery

Secrets are split into two classes:

**WinkTerm-managed secrets** (SSH credentials, saved API keys, access tokens
and approval capabilities) remain inside the Rust service and are consumed
only by Managed Tools. A Worker receives typed Tool results, never saved
SSH plaintext or a general account token.

**Explicit external-runtime secrets** are not discovered or copied by
WinkTerm. If a future adapter needs a provider secret, it must be separately
configured, scoped to one Agent/Worker/run, approved, redacted and revocable.

If a run-scoped capability is required for the protocol handshake:

- deliver it through a dedicated one-time private pipe/handle after spawn,
  not argv, environment, command-line metadata or a shared file;
- ensure only the intended child inherits the delivery handle, then close
  the parent's duplicate and all unrelated copies;
- bind it to protocol version, run_id, worker_id, owner, capability set and
  expiry; reject replay and use from another run;
- never reuse the normal account token; never persist the raw capability;
- revoke it at shutdown, authorization/lease revocation or expiry;
- keep diagnostic output limited to a boolean/opaque reference, never bytes.

If the OS cannot guarantee private handle inheritance and cleanup, do not
deliver the capability. The controller can still run a Worker with no
privileged Tool capability only if that restricted mode is explicitly
supported and labelled accurately.

## 6. Platform containment providers

The Rust implementation uses a platform provider interface. The provider
reports each enforced control independently; a generic sandboxed=true
flag is not sufficient. The required controls are executable identity,
filesystem scope, process-tree containment, resource limits, environment/
handle isolation and network policy.

### Linux

Target controls:

- Unprivileged process identity; never launch as root merely to create a
  sandbox. A dedicated per-run UID is preferred when deployment can create
  and manage it safely.
- Landlock filesystem rules for the minimum read/write paths where the
  running kernel and ABI support the required rules.
- no_new_privs before exec and a reviewed seccomp-BPF profile to reduce
  syscall surface; do not claim seccomp alone provides filesystem isolation.
- Namespaces (user, mount, PID and network as required) only when available
  and configured without granting the Worker extra capabilities.
- cgroup v2 limits for memory, CPU, process count and aggregate accounting
  where the host exposes a writable delegated subtree.
- A process supervisor that tracks and reaps the full child process tree.

Availability differs by kernel, container policy and host configuration.
If Landlock, seccomp, namespace or cgroup controls required by the selected
profile are unavailable, deny that profile. Do not silently run unsandboxed
or request broad root privileges to make it work.

### macOS (project baseline: macOS 15)

- Do not use sandbox-exec as the production sandbox provider. It is
  deprecated by the macOS manual.
- App Sandbox is the supported Apple security model for restricting app
  access. A child process inherits the parent's sandbox; therefore the
  signed host/helper entitlement and packaging model must be designed and
  tested together.
- The current repository's native packaging/signing/entitlements must be
  audited before claiming App Sandbox enforcement. A normal unsandboxed
  desktop process cannot create a trustworthy per-child filesystem sandbox
  merely by changing HOME, cwd or environment variables.
- Do not assume a security-scoped bookmark or user-selected folder grant
  can be reduced to a narrower arbitrary child-process ACL without testing.
- If the delivered host/helper cannot enforce the required Workspace and
  network scope, sandbox-required Worker launch remains disabled on macOS.
  A separately labelled trusted-local mode may be considered only after an
  explicit product decision and clear disclosure; it is not equivalent to
  sandbox mode.

macOS 15 is the native build/acceptance baseline. Do not raise the minimum
macOS version as part of this task.

### Windows

- Use a Job Object for process-tree membership, accounting, resource limits
  and kill-on-job-close. Assign the process before it can create descendants;
  do not allow breakaway unless a separately reviewed design requires it.
- Job Objects alone do not provide filesystem, registry or network
  isolation. A sandbox-required profile also needs an AppContainer or
  equivalent restricted token/ACL design with explicit capabilities and
  access to only the per-run and selected Workspace resources.
- Default network capability is denied. If a Worker needs outbound access,
  grant only the reviewed AppContainer network capability; this is not a
  per-domain allowlist.
- If the process cannot be assigned to the Job Object before it can spawn
  children, or the required AppContainer ACL/capabilities cannot be applied,
  deny sandbox-required launch.

### Cross-platform rule

A platform provider must return a structured capability report:
provider name/version, enforced filesystem mode, process-tree mode,
resource controls, network mode, executable identity result and any
unavailable controls. Admission compares this report to the requested
profile. Any missing required control means deny before the Worker starts.

## 7. Network policy

Network access is a separate capability, not an automatic side effect of
launching an Agent.

Profiles:

- none: no network access; default for local fixtures and protocol tests.
- outbound-approved: outbound connectivity only through an explicitly
  approved platform/network policy. No inbound listener or server socket.
- external-agent: outbound access needed by a configured external CLI;
  user must enable it and understand that the CLI may contact its provider.

Do not describe outbound-approved as a domain allowlist unless the
platform provider actually enforces destinations. Windows AppContainer
network capability and macOS App Sandbox network-client entitlement are
coarse capabilities; they do not independently guarantee per-domain
filtering. Linux network namespaces alone also do not define a safe egress
policy. If destination-level enforcement is required, a separately
controlled egress broker/firewall design is necessary.

Block inbound listening by default where the OS provider supports it.
Never expose a Worker protocol listener to LAN/WireGuard or the public
Internet in this milestone. Do not inherit proxy credentials or ambient
proxy configuration.

## 8. Resource limits and queue policy

The supervisor must enforce and report, at minimum:

- maximum simultaneous Worker processes globally and per owner;
- maximum descendants/process count;
- memory and CPU budget;
- wall-clock startup, idle and task deadlines;
- maximum stdout/stderr bytes per second and total retained diagnostic bytes;
- protocol frame size, outstanding request count and event queue capacity;
- temporary storage quota and cleanup outcome.

Numeric production defaults are intentionally not invented here. They must
be selected from measured supported-host baselines and written into a
versioned resource profile before the first runtime launch is enabled.
Limits must be enforced by the OS where available, with controller-side
accounting as defense-in-depth. A controller-only timer is not a memory or
CPU sandbox.

On limit breach: stop new Tool admission, revoke the run capability, emit a
sanitized reason, request graceful shutdown and escalate to forced process
tree termination after the configured grace period. Never silently truncate
protocol frames or continue with partially applied limits.

## 9. Shutdown, cancellation and reaping

The controller owns a supervisor handle for the entire process tree.

1. Mark the run stopping; reject new Task and Tool requests.
2. Revoke run-scoped capabilities and close the command side of the protocol.
3. Send the versioned graceful-stop command and wait for the configured
   grace period while continuing to drain bounded stdout/stderr.
4. If the process remains alive, terminate the complete contained process
   tree using the platform provider.
5. Wait for process exit and reap every tracked child. Close all pipes and
   release resource permits only after exit/reaping is confirmed.
6. Remove the per-run temporary profile and files. If cleanup fails, report
   an opaque cleanup warning and retain only minimal metadata.
7. Record whether the main process exited, descendants were reaped, forced
   termination was used and cleanup succeeded.

A cancellation request is not a completed cancellation. If the provider
cannot prove descendants are gone, report termination_unconfirmed and
keep the run in a nonterminal stopping/failed state. Never mark the run
cancelled merely because the parent PID exited.

This contract covers local Worker descendants. It cannot promise termination
of detached remote SSH commands or processes launched outside the managed
process tree; those require separate remote execution handles and explicit
reconciliation.

## 10. Isolation levels and user-visible status

Expose one of these statuses, derived from provider evidence:

| Status | Meaning | Eligible for privileged Managed Tools |
|---|---|---|
| sandbox-enforced | All controls required by selected profile are active and verified | Yes, subject to Policy and approval |
| restricted-process | Environment/handles/process supervision only; no complete OS filesystem boundary | No |
| trusted-local | Explicitly approved unsandboxed local execution | No by default; separate future decision |
| unavailable | Required provider or control unavailable | No; launch denied |

The first runtime release should enable only sandbox-enforced profiles.
Do not silently downgrade to restricted-process or trusted-local.
If a user chooses a future trusted-local mode, the UI must disclose that
same-user files and credentials may be accessible; it cannot be called a
sandbox and must not receive elevated WinkTerm Managed Tool privileges.

## 11. Acceptance criteria

Before a platform is marked sandbox-enforced, automated and native tests
must demonstrate:

1. A malicious fixture cannot read a canary file outside its granted
   Workspace or write outside its per-run temporary directory.
2. Symlink, junction/reparse-point, traversal and concurrent path replacement
   attempts do not escape the Workspace boundary.
3. Parent environment canaries, SSH agent sockets, inherited handles and
   unrelated credentials are absent from the Worker.
4. Secrets do not appear in argv, environment, stdout/stderr, logs, crash
   metadata or exported diagnostics.
5. Shell metacharacters in arguments are passed as data and never executed.
6. A fixture cannot bind an inbound listener when the selected profile
   denies it; outbound tests match the declared network capability.
7. Memory, CPU, process-count, output-rate, frame and temporary-storage
   limits are enforced and observable.
8. A fixture that forks/spawns grandchildren and ignores graceful stop is
   fully terminated and reaped; permits are not released early.
9. Startup failure, controller crash/restart, cancellation and pipe closure
   leave no untracked child process or reusable run capability.
10. Missing platform features cause admission denial, not silent fallback.
11. Existing local terminal, SSH terminal, SFTP, AI and Python deployment
    behavior remains unchanged.
12. Native macOS 15, Linux and Windows acceptance runs are separately
    recorded. Cross-compilation alone does not prove sandbox enforcement.

## 12. Follow-up implementation sequence

- **M3.2d.4e:** Managed Tool Registry schemas, capability/risk classes,
  Policy evaluation and exact-context single-use approval.
- **M3.2d.4f:** protocol parser/state machine and adversarial protocol tests.
- **M3.2d.4g:** platform provider interfaces and a minimal fixture Worker;
  begin with the platform whose required controls can be proven end-to-end.
- **M3.2d.4h:** local Worker supervisor, process-tree lifecycle, resource
  enforcement and native sandbox tests; feature remains disabled on any
  platform without verified containment.
- **M3.2d.4i:** MCP stdio adapter over the accepted Managed Tool Registry.

## 13. Platform references

- Apple App Sandbox: https://developer.apple.com/documentation/security/app-sandbox
- Apple sandbox file access: https://developer.apple.com/documentation/security/accessing-files-from-the-macos-app-sandbox
- macOS sandbox-exec manual (deprecated): https://man.freebsd.org/cgi/man.cgi?apropos=0&manpath=macOS+27.0&query=sandbox-exec&sektion=1
- Linux cgroup v2: https://docs.kernel.org/admin-guide/cgroup-v2.html
- Windows Job Objects: https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects
- Windows AppContainer isolation: https://learn.microsoft.com/en-us/windows/win32/secauthz/appcontainer-isolation

No Worker launcher, runtime dependency, route, privilege, credential,
deployment configuration or Python behavior is changed by M3.2d.4d.
