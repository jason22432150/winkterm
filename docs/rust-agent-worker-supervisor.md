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
