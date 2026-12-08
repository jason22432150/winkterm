//! Controller-owned Worker lifecycle model.
//! This module does not spawn processes. Runtime launch remains gated on
//! verified same-user process/IPC lifecycle support and native acceptance.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunState {
    Created, Admitted, Starting, Ready, Running, Stopping,
    Exited, Failed, Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    UserRequested, DeadlineExceeded, ProtocolViolation,
    OutputLimitExceeded, AuthorizationRevoked, OwnerDeleted,
    ControllerShutdown, StartupFailure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExitEvidence {
    pub main_process_exited: bool,
    pub descendants_reaped: bool,
    pub pipes_closed: bool,
    pub temporary_data_cleaned: bool,
    pub forced_termination: bool,
}

impl ExitEvidence {
    // Forced termination is descriptive, not a substitute for cleanup.
    fn is_complete(&self) -> bool {
        self.main_process_exited
            && self.descendants_reaped
            && self.pipes_closed
            && self.temporary_data_cleaned
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LifecycleError {
    InvalidTransition { from: RunState, to: RunState },
    TerminationUnconfirmed,
    AlreadyTerminal,
}

impl fmt::Display for LifecycleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { write!(f, "{self:?}") }
}
impl std::error::Error for LifecycleError {}

#[derive(Debug, Clone)]
pub struct WorkerRun {
    state: RunState,
    stop_reason: Option<StopReason>,
    exit_evidence: Option<ExitEvidence>,
}

impl Default for WorkerRun {
    fn default() -> Self { Self::new() }
}

impl WorkerRun {
    pub fn new() -> Self {
        Self { state: RunState::Created, stop_reason: None, exit_evidence: None }
    }

    pub fn state(&self) -> RunState { self.state }
    pub fn stop_reason(&self) -> Option<StopReason> { self.stop_reason }
    pub fn exit_evidence(&self) -> Option<ExitEvidence> { self.exit_evidence }

    /// Called only by the controller after provider admission succeeds.
    pub fn admit(&mut self) -> Result<(), LifecycleError> {
        self.transition(RunState::Admitted)
    }

    /// Called only after the platform launcher reports a configured process group/job.
    pub fn mark_starting(&mut self) -> Result<(), LifecycleError> {
        self.transition(RunState::Starting)
    }

    /// A Worker message alone cannot call this method; the controller must
    /// validate the protocol handshake and capability negotiation first.
    pub fn mark_ready(&mut self) -> Result<(), LifecycleError> {
        self.transition(RunState::Ready)
    }

    pub fn mark_running(&mut self) -> Result<(), LifecycleError> {
        self.transition(RunState::Running)
    }

    pub fn request_stop(&mut self, reason: StopReason) -> Result<(), LifecycleError> {
        if matches!(self.state, RunState::Exited | RunState::Failed | RunState::Cancelled) {
            return Err(LifecycleError::AlreadyTerminal);
        }
        if self.state == RunState::Stopping {
            return Ok(());
        }
        self.stop_reason = Some(reason);
        self.transition(RunState::Stopping)
    }

    /// Terminal states require proof that the process tree, pipes and
    /// per-run temporary data have all been cleaned up.
    pub fn record_exit(&mut self, evidence: ExitEvidence) -> Result<(), LifecycleError> {
        if self.state != RunState::Stopping {
            return Err(LifecycleError::InvalidTransition { from: self.state, to: RunState::Exited });
        }
        if !evidence.is_complete() {
            return Err(LifecycleError::TerminationUnconfirmed);
        }
        self.exit_evidence = Some(evidence);
        self.transition(RunState::Exited)
    }

    /// Startup/runtime failure is recorded only after cleanup evidence exists.
    pub fn record_failure(&mut self, evidence: ExitEvidence) -> Result<(), LifecycleError> {
        if !matches!(self.state, RunState::Starting | RunState::Ready | RunState::Running | RunState::Stopping) {
            return Err(LifecycleError::InvalidTransition { from: self.state, to: RunState::Failed });
        }
        if !evidence.is_complete() {
            return Err(LifecycleError::TerminationUnconfirmed);
        }
        self.exit_evidence = Some(evidence);
        self.transition(RunState::Failed)
    }

    /// Cancellation is not complete merely because a stop request was sent.
    pub fn record_cancelled(&mut self, evidence: ExitEvidence) -> Result<(), LifecycleError> {
        if self.state != RunState::Stopping {
            return Err(LifecycleError::InvalidTransition { from: self.state, to: RunState::Cancelled });
        }
        if !evidence.is_complete() {
            return Err(LifecycleError::TerminationUnconfirmed);
        }
        self.exit_evidence = Some(evidence);
        self.transition(RunState::Cancelled)
    }

    fn transition(&mut self, to: RunState) -> Result<(), LifecycleError> {
        let allowed = matches!(
            (self.state, to),
            (RunState::Created, RunState::Admitted)
            | (RunState::Admitted, RunState::Starting)
            | (RunState::Starting, RunState::Ready)
            | (RunState::Ready, RunState::Running)
            | (RunState::Created, RunState::Stopping)
            | (RunState::Admitted, RunState::Stopping)
            | (RunState::Starting, RunState::Stopping)
            | (RunState::Ready, RunState::Stopping)
            | (RunState::Running, RunState::Stopping)
            | (RunState::Starting, RunState::Failed)
            | (RunState::Ready, RunState::Failed)
            | (RunState::Running, RunState::Failed)
            | (RunState::Stopping, RunState::Failed)
            | (RunState::Stopping, RunState::Exited)
            | (RunState::Stopping, RunState::Cancelled)
        );
        if !allowed {
            return Err(LifecycleError::InvalidTransition { from: self.state, to });
        }
        self.state = to;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn evidence() -> ExitEvidence {
        ExitEvidence { main_process_exited: true, descendants_reaped: true,
            pipes_closed: true, temporary_data_cleaned: true, forced_termination: false }
    }
    fn running() -> WorkerRun {
        let mut run=WorkerRun::new(); run.admit().unwrap(); run.mark_starting().unwrap();
        run.mark_ready().unwrap(); run.mark_running().unwrap(); run
    }
    #[test] fn follows_controller_owned_happy_path() {
        let mut run=running(); run.request_stop(StopReason::UserRequested).unwrap();
        run.record_exit(evidence()).unwrap(); assert_eq!(run.state(),RunState::Exited);
    }
    #[test] fn rejects_skipping_admission() {
        let mut run=WorkerRun::new();
        assert!(matches!(run.mark_starting(),Err(LifecycleError::InvalidTransition{..})));
    }
    #[test] fn rejects_worker_ready_before_start() {
        let mut run=WorkerRun::new(); run.admit().unwrap(); run.mark_starting().unwrap();
        assert!(matches!(run.mark_running(),Err(LifecycleError::InvalidTransition{..})));
    }
    #[test] fn stop_request_is_idempotent() {
        let mut run=running(); run.request_stop(StopReason::UserRequested).unwrap();
        assert_eq!(run.request_stop(StopReason::ControllerShutdown),Ok(()));
        assert_eq!(run.stop_reason(),Some(StopReason::UserRequested));
    }
    #[test] fn cancellation_requires_reaping_evidence() {
        let mut run=running(); run.request_stop(StopReason::UserRequested).unwrap();
        let mut partial=evidence(); partial.descendants_reaped=false;
        assert_eq!(run.record_cancelled(partial),Err(LifecycleError::TerminationUnconfirmed));
        assert_eq!(run.state(),RunState::Stopping);
    }
    #[test] fn cancellation_is_not_completed_by_request() {
        let mut run=running(); run.request_stop(StopReason::UserRequested).unwrap();
        assert_eq!(run.state(),RunState::Stopping);
    }
    #[test] fn cleanup_failure_prevents_terminal_exit() {
        let mut run=running(); run.request_stop(StopReason::UserRequested).unwrap();
        let mut partial=evidence(); partial.temporary_data_cleaned=false;
        assert_eq!(run.record_exit(partial),Err(LifecycleError::TerminationUnconfirmed));
    }
    #[test]
    fn every_terminal_outcome_requires_all_cleanup_evidence() {
        let complete = evidence();
        let incomplete = [
            ExitEvidence { main_process_exited: false, ..complete },
            ExitEvidence { descendants_reaped: false, ..complete },
            ExitEvidence { pipes_closed: false, ..complete },
            ExitEvidence { temporary_data_cleaned: false, ..complete },
            ExitEvidence { temporary_data_cleaned: false, forced_termination: true, ..complete },
        ];
        for (record, expected) in [
            (WorkerRun::record_exit as fn(&mut WorkerRun, ExitEvidence) -> Result<(), LifecycleError>, RunState::Exited),
            (WorkerRun::record_failure, RunState::Failed),
            (WorkerRun::record_cancelled, RunState::Cancelled),
        ] {
            let mut run = running();
            run.request_stop(StopReason::ControllerShutdown).unwrap();
            for partial in incomplete {
                assert_eq!(record(&mut run, partial), Err(LifecycleError::TerminationUnconfirmed));
                assert_eq!(run.state(), RunState::Stopping);
                assert_eq!(run.exit_evidence(), None);
                assert_eq!(run.stop_reason(), Some(StopReason::ControllerShutdown));
            }
            record(&mut run, complete).unwrap();
            assert_eq!(run.state(), expected);
            assert_eq!(run.exit_evidence(), Some(complete));
        }
    }

    #[test]
    fn failure_cleanup_is_required_during_startup_ready_and_running() {
        let mut startup = WorkerRun::new();
        startup.admit().unwrap();
        startup.mark_starting().unwrap();
        let mut ready = startup.clone();
        ready.mark_ready().unwrap();
        for mut run in [startup, ready, running()] {
            let previous = run.state();
            let partial = ExitEvidence { temporary_data_cleaned: false, ..evidence() };
            assert_eq!(run.record_failure(partial), Err(LifecycleError::TerminationUnconfirmed));
            assert_eq!(run.state(), previous);
            assert_eq!(run.exit_evidence(), None);
            run.request_stop(StopReason::StartupFailure).unwrap();
            run.record_failure(evidence()).unwrap();
            assert_eq!(run.state(), RunState::Failed);
        }
    }

    #[test] fn terminal_state_rejects_new_stop() {
        let mut run=running(); run.request_stop(StopReason::UserRequested).unwrap();
        run.record_exit(evidence()).unwrap();
        assert_eq!(run.request_stop(StopReason::ControllerShutdown),Err(LifecycleError::AlreadyTerminal));
    }
}
