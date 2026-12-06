# Platform Provider and Fixture Worker — M3.2d.4g

This increment introduces only a platform-neutral provider contract and a
non-privileged protocol fixture. It does not implement Linux Landlock/seccomp,
macOS App Sandbox, Windows Job Objects/AppContainer, process supervision,
filesystem isolation or production Worker launch.

backend-rust/src/worker_platform.rs defines isolation profiles/levels,
filesystem/process-tree/network capability enums, resource controls,
structured capability reports, and an observational PlatformProvider trait.
The inspect method must not spawn a Worker.

validate_admission rejects incomplete or weaker-than-required reports.
SandboxRequired accepts only SandboxEnforced reports with every requested
control, verified executable identity and no unavailable controls. Unknown
capabilities fail closed. No native provider currently claims compliance.

The worker-fixture binary emits one framed worker.ready event and drains
stdin using bounded 64 KiB reads until EOF. It does not execute commands,
invoke tools, read workspace files, spawn descendants or accept network
connections. Its fixed test run ID is not suitable for production.

Seven provider tests cover full admission and rejection of restricted
isolation, missing process-tree containment, missing memory limit, unknown
network mode, unverified executable identity and unavailable controls.
Native OS sandbox acceptance remains M3.2d.4h.

## R02 architecture correction — superseding admission requirements

The above describes historical experimental code, not the accepted production contract. Mandatory SandboxRequired admission is inconsistent with decision #039. The current provider does not implement native enforcement and must not be used to enable Worker launch. Reopen M3.2d.4g to distinguish same-user process/IPC lifecycle controls from optional OS hardening and observed exit evidence from pre-launch capability inspection. Keep fail-closed managed authorization and native lifecycle gates. No additional IPC token. See [corrected contract](rust-agent-worker-sandbox.md).
