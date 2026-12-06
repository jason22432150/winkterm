# Platform Provider and Fixture Worker — M3.2d.4g-R02

Status: provider contract corrected; native implementations and production launch remain disabled.

## Accepted baseline

The previous SandboxRequired/CapabilityReport contract was inconsistent with the accepted same-user independent-process and private-IPC architecture. It has been replaced with a lifecycle capability report. A Worker is a separate local OS process for fault isolation, not a mandatory OS security sandbox. Same-user execution retains ambient filesystem, network and process authority.

`backend-rust/src/worker_platform.rs` now reports:
- inherited private stdin/stdout/stderr pipes;
- controller-owned direct child handle;
- process containment mechanism: POSIX process group, Windows Job Object, or a separately documented/tested equivalent;
- containment assignment before child code can execute;
- ability to terminate the contained process/group;
- direct-child exit observation and pipe-handle closure;
- best-effort tracked-descendant observation, explicitly not a guarantee that all descendants are contained or observable.

Windows Job Object assignment must occur before child code can create descendants. Linux/macOS use an owned process group or equivalent supervised mechanism. These are lifecycle controls, not filesystem or network sandboxes.

## Separation of evidence

Pre-launch `ProviderCapabilities` describe what a provider claims it can do. They do not prove controls were applied to a specific child or that the child exited. `worker_supervisor::ExitEvidence` remains per-run observed cleanup evidence and must be supplied from actual owned handles and cleanup outcomes.

Optional OS hardening is reported separately through `OptionalHardening` and `HardeningState`. Unavailable or unconfigured Landlock/seccomp/App Sandbox/AppContainer, network filtering, CPU quota or memory quota does not reject the accepted baseline and must never be represented as enforced. A specifically requested stronger profile would need its own reviewed admission contract; no such profile is implemented here.

## Validation and tests

`validate_baseline` rejects missing private pipes, direct child ownership, process-group/job containment, pre-exec assignment, group termination, direct-child exit observation and pipe closure. It does not require filesystem restrictions, network restrictions, CPU/memory quotas, or complete descendant enumeration. Eleven tests cover POSIX/Windows/equivalent lifecycle providers, incomplete capabilities, optional hardening separation and honest descendant reporting.

The provider trait's `inspect()` is observational: it must not launch a Worker or run executable probes. Executable path/argv authorization and identity checks belong to the controller's launch preparation, immediately before spawn; they must not be inferred from provider inspection.

## Explicit non-goals and remaining work

No native provider implementation, process launch, IPC listener, Job Object/process-group setup, executable resolver, file/network confinement, resource quota, runtime route, or Python behavior is added. The existing worker-fixture and bounded pipe reader remain test fixtures, not production launch infrastructure. No extra IPC token is introduced.

Next: M3.2d.4h-R08 must integrate actual platform-specific spawn/termination and distinguish direct-child exit, tracked descendants, pipe closure and temporary-data cleanup; run native acceptance separately on Linux, Windows and macOS 15. Production Worker launch remains disabled until the full acceptance checklist passes.
