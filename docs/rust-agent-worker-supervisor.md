# Worker Supervisor Lifecycle Core — M3.2d.4h R01

This increment implements the controller-owned lifecycle model only. It does
not spawn a process, claim OS isolation, enforce CPU/memory limits or terminate
process trees. Runtime launch remains disabled pending native providers.

WorkerRun models Created -> Admitted -> Starting -> Ready -> Running ->
Stopping -> Exited/Failed/Cancelled. Only controller-side methods advance
state. A Worker protocol message cannot directly grant itself admission,
readiness or exit.

A stop request is not cancellation completion. Exited and Cancelled require
evidence that the main process exited, all descendants were reaped, pipes
closed and per-run temporary data cleaned. If evidence is incomplete, the
run remains nonterminal and returns TerminationUnconfirmed.

Eight unit tests cover the legal path, skipped admission, invalid readiness,
idempotent stop, incomplete descendant reaping, request-vs-completion,
cleanup failure and terminal-state handling.

Remaining work: native process-group/Job Object containment, bounded stdout
and stderr draining, deadlines, resource enforcement, crash recovery and
native OS acceptance. No platform is marked sandbox-enforced by this change.

## R02 — Consistent cleanup evidence

R01 passed Rust CI #336 (47617466961, attempt 1) and Codex CI #86
(47617466956, attempt 1) on b87fd37066488d0ece1b026452af401674854d0a;
Linux job 145980766153 passed 261 library tests, including all eight
supervisor, seven provider and twelve protocol tests. Review found that
record_failure did not require temporary-data cleanup despite the stated
invariant. All three terminal outcomes now share one complete-evidence
predicate. Two additional tests cover all missing evidence flags, forced
termination without cleanup, retry with complete evidence and startup/
ready/running failure. Incomplete evidence leaves state and previously
recorded data unchanged. No process launch, OS isolation, resource enforcement
or external API is enabled. Evidence remains a controller-supplied model,
not independent OS proof; native providers must supply verified observations.
R02 CI pending.

## R03 — Output accounting and monotonic deadlines

R02 passed Rust CI #337 (47621507456) and Codex CI #87 (47621507414) on 65d27b8e83a172975299f5f935d3dd7236818c96. R03 adds worker_budget.rs with cumulative stdout/stderr and combined byte limits, sticky output faults, monotonic startup/idle/absolute run deadlines, and eight deterministic tests. Validated activity only refreshes idle after readiness; duplicate readiness does not reset idle. Limits are caller supplied, not production defaults. No actual pipe reader, rate limiter, OS resource enforcement or launcher is connected. Native containment and bounded pipe integration remain open.

## M3.2d.4h-R04 — Bounded fixture pipe reader

R03 verified on cac6bd017626d513066d11cad7bcaee3956eecb7: Rust CI #338 (47630014700) and Codex CI #88 (47630014786), attempt 1, both success. Add worker_pipe.rs with concurrent bounded async reads, cumulative byte accounting, monotonic deadline checks during idle and flood, strict frame/sequence checks, and fixture-only ready observation. Stderr is counted and discarded, never logged. EOF on both streams is not process exit evidence. Five unit tests and one Cargo-built fixture subprocess integration test are added. This is deliberately fixture-only: no production handshake authority, tool dispatch, rate limiting, native containment or supervisor launch. Next R05: integrate stop/cleanup ownership and test abnormal fixture process exits; native containment and measured resource profiles remain open. CI pending.

## M3.2d.4h-R05 — Scrollback browser acceptance repair

R04 d31944dacf7a52c818c2950b1374cf31fa34e164 passed Codex #89 (47630765369), and Rust #339 (47630765340) passed five of six jobs. Linux job 146022554693 passed 276 library tests, the actual fixture pipe integration, Clippy, advisory report, release build and preceding live acceptance; failed at Browser credential vault and VNC E2E, stage real PTY scrollback growth (20-second timeout), skipping subsequent AI browser E2E. The broad stage did not identify focus, input delivery, marker or buffer metrics as the exact failing predicate. R05 adds visible textarea/document focus verification, a real shell roundtrip with a distinct non-echoable ready marker, one actual Enter frame per fixture command, separate completion-marker and buffer-metric stages, and numeric-only failure diagnostics. Keeps 1400-line PTY output, minimum baseY 1300, exact 1000-line eviction, no history restoration and socket continuity assertions. No retries of the growth mutation, no longer wait timeout, no runtime changes or disabled tests. Input synchronization is a hypothesis; CI must validate. Previous R05 cleanup work is deferred to R06 after both required CIs succeed.

## M3.2d.4h-R06 — Fixture direct-child termination and reaping

R05 verified on 2c7d9cfe04c40d74a414fae0c9abbda3d889817d: Rust CI #340 (47631773818) and Codex CI #90 (47631773774), attempt 1, all ten jobs successful. Linux log confirms 276 library tests and the real PTY marker, scrollback growth, eviction and no-restoration stages. This is consistent with the R05 synchronization hypothesis, not proof of the original timeout cause. R06 refactors the existing fixture integration test into a single child-owning harness with bounded wait, explicit start_kill/wait, cancellation handling and direct-child exit-status observation. Adds fixed non-privileged fixture modes for early exit, nonzero exit after ready, truncated framing, stderr overflow and idle stall; retains normal behavior. Seven integration tests (six new) exercise real subprocess cleanup and distinguish pipe EOF from successful exit. Cleanup failure remains an error; kill_on_drop is only a fallback. No production process launch, descendant reaping guarantee, OS sandbox, runtime route, dependency or Python change. Native lifecycle containment, full protocol correlation and managed authorization remain unimplemented. Before any native provider is implemented, reconcile earlier mandatory OS sandbox wording with the accepted separate-process/IPC baseline: OS sandbox hardening is an optional architecture decision, not established by the fixture. Do not describe a same-user process as a sandbox. Next R07: review and reconcile the launch/provider contract before native process supervision. CI pending.

## M3.2d.4h-R07 — Terminal appearance reset race repair

R06 92e9315371eab117d0cf91ab4382466b9a75e624 passed Codex #91 (47634692345), Rust #341 (47634692195) five of six jobs; Linux job 146035004612 passed all seven direct-child fixture tests, compile, Clippy, advisory report, release build and preceding live tests. Browser credential vault and VNC E2E failed at reset appearance keeps behavior settings (20-second timeout); subsequent AI browser E2E skipped. The stage covered both persistence and rendering, so the exact timed-out predicate was not recorded. Code review confirmed a stale-render overwrite risk: reset used behavior fields from React's render snapshot instead of latest persisted preferences. R07 reads current normalized storage at reset time, adds a deterministic stale-render regression (unnotified fixture storage write, asserts previous UI state, reset must preserve all four newer behavior values), and splits split-terminal reset acceptance into mounted-control precondition, persisted settings, updated controls and both actual rendered font sizes. Diagnostics contain only preference booleans/numbers and visible font sizes. No weakened checks, longer timeout, disabled security tests, new dependencies, Worker runtime or Python changes. The stale-render issue is confirmed by inspection; its causal relation to CI #341 remains unproven pending repeat validation. Other field edits retain their existing snapshot semantics; review separately if necessary. Next R08: reconcile mandatory OS sandbox design/provider with accepted independent process/IPC architecture, only after current required CIs pass. CI pending.

## Architecture correction (M3.2d.4d-R02)

R07 CI #342 (47635548628) and #92 (47635548623) passed on 727f1aa04221d99106cd13ed1c20116875f58bd0, attempt 1. The historical mandatory sandbox gate is superseded by [the accepted independent-process/IPC contract](rust-agent-worker-sandbox.md). Existing lifecycle/budget/pipe models and fixture tests remain experimental; they do not prove OS containment or complete process-tree cleanup. Reconcile provider and protocol acceptance before native launch. The model also needs to separate confirmed process exit from temporary cleanup pending, and preserve stopping on unconfirmed termination. No production gate is removed by this documentation correction.
