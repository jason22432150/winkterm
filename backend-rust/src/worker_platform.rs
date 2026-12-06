//! Platform provider contract for the accepted same-user process/IPC baseline.
//! This module reports lifecycle capabilities; it does not claim OS sandboxing.
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessContainment {
    /// No group/job boundary; direct-child management only.
    DirectChildOnly,
    /// POSIX process group configured as part of spawn.
    PosixProcessGroup,
    /// Windows Job Object assigned before child code can create descendants.
    WindowsJobObject,
    /// Another explicitly documented and tested native mechanism.
    EquivalentSupervised,
    Unavailable,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HardeningState {
    NotConfigured,
    VerifiedEnforced,
    Unavailable,
    Unknown,
}

/// Optional OS hardening is informational and never a baseline admission gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OptionalHardening {
    pub filesystem_sandbox: HardeningState,
    pub network_filter: HardeningState,
    pub cpu_quota: HardeningState,
    pub memory_quota: HardeningState,
}

impl Default for OptionalHardening {
    fn default() -> Self {
        Self {
            filesystem_sandbox: HardeningState::NotConfigured,
            network_filter: HardeningState::NotConfigured,
            cpu_quota: HardeningState::NotConfigured,
            memory_quota: HardeningState::NotConfigured,
        }
    }
}

/// Pre-launch capability observations only. These fields do not prove that a
/// particular child was launched with the controls or later terminated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderCapabilities {
    pub provider_name: String,
    pub provider_version: String,
    pub private_stdio_pipes: bool,
    pub direct_child_handle: bool,
    pub process_containment: ProcessContainment,
    pub containment_assigned_before_child_exec: bool,
    pub can_terminate_contained_processes: bool,
    pub can_observe_direct_child_exit: bool,
    /// Best-effort observation of descendants the provider can actually track;
    /// false does not claim descendants cannot escape or exist.
    pub can_observe_tracked_descendants: bool,
    pub can_close_pipe_handles: bool,
    pub optional_hardening: OptionalHardening,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderError {
    Unavailable,
    InvalidReport,
}

impl fmt::Display for ProviderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for ProviderError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdmissionError {
    InvalidProviderReport,
    PrivatePipesUnavailable,
    DirectChildHandleUnavailable,
    ProcessContainmentUnavailable,
    ContainmentNotAssignedBeforeExec,
    GroupTerminationUnavailable,
    DirectChildExitUnobservable,
    PipeClosureUnavailable,
}

/// Inspection is observational and must not start a Worker or execute probes.
pub trait PlatformProvider: Send + Sync {
    fn name(&self) -> &'static str;
    fn version(&self) -> &'static str;
    fn inspect(&self) -> Result<ProviderCapabilities, ProviderError>;
}

/// Validate only the accepted independent-process/IPC lifecycle baseline.
/// This deliberately makes no filesystem/network sandbox or CPU/memory quota
/// claim. Optional hardening is reported separately and never gates baseline.
pub fn validate_baseline(report: &ProviderCapabilities) -> Result<(), AdmissionError> {
    if report.provider_name.trim().is_empty() || report.provider_version.trim().is_empty() {
        return Err(AdmissionError::InvalidProviderReport);
    }
    if !report.private_stdio_pipes {
        return Err(AdmissionError::PrivatePipesUnavailable);
    }
    if !report.direct_child_handle {
        return Err(AdmissionError::DirectChildHandleUnavailable);
    }
    if !matches!(
        report.process_containment,
        ProcessContainment::PosixProcessGroup
            | ProcessContainment::WindowsJobObject
            | ProcessContainment::EquivalentSupervised
    ) {
        return Err(AdmissionError::ProcessContainmentUnavailable);
    }
    if !report.containment_assigned_before_child_exec {
        return Err(AdmissionError::ContainmentNotAssignedBeforeExec);
    }
    if !report.can_terminate_contained_processes {
        return Err(AdmissionError::GroupTerminationUnavailable);
    }
    if !report.can_observe_direct_child_exit {
        return Err(AdmissionError::DirectChildExitUnobservable);
    }
    if !report.can_close_pipe_handles {
        return Err(AdmissionError::PipeClosureUnavailable);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn baseline() -> ProviderCapabilities {
        ProviderCapabilities {
            provider_name: "fixture-provider".into(),
            provider_version: "test-1".into(),
            private_stdio_pipes: true,
            direct_child_handle: true,
            process_containment: ProcessContainment::PosixProcessGroup,
            containment_assigned_before_child_exec: true,
            can_terminate_contained_processes: true,
            can_observe_direct_child_exit: true,
            can_observe_tracked_descendants: false,
            can_close_pipe_handles: true,
            optional_hardening: OptionalHardening::default(),
        }
    }

    #[test]
    fn accepts_same_user_process_lifecycle_baseline_without_sandbox_claim() {
        assert_eq!(validate_baseline(&baseline()), Ok(()));
    }

    #[test]
    fn accepts_windows_job_object_when_assigned_before_child_exec() {
        let mut report = baseline();
        report.process_containment = ProcessContainment::WindowsJobObject;
        assert_eq!(validate_baseline(&report), Ok(()));
    }

    #[test]
    fn accepts_documented_equivalent_supervision() {
        let mut report = baseline();
        report.process_containment = ProcessContainment::EquivalentSupervised;
        assert_eq!(validate_baseline(&report), Ok(()));
    }

    #[test]
    fn rejects_empty_provider_identity() {
        let mut report = baseline();
        report.provider_name.clear();
        assert_eq!(validate_baseline(&report), Err(AdmissionError::InvalidProviderReport));
    }

    #[test]
    fn rejects_missing_private_pipes_or_child_handle() {
        let mut report = baseline();
        report.private_stdio_pipes = false;
        assert_eq!(validate_baseline(&report), Err(AdmissionError::PrivatePipesUnavailable));
        let mut report = baseline();
        report.direct_child_handle = false;
        assert_eq!(validate_baseline(&report), Err(AdmissionError::DirectChildHandleUnavailable));
    }

    #[test]
    fn rejects_direct_child_only_or_unknown_containment() {
        for containment in [ProcessContainment::DirectChildOnly, ProcessContainment::Unknown, ProcessContainment::Unavailable] {
            let mut report = baseline();
            report.process_containment = containment;
            assert_eq!(validate_baseline(&report), Err(AdmissionError::ProcessContainmentUnavailable));
        }
    }

    #[test]
    fn rejects_containment_assigned_after_child_can_execute() {
        let mut report = baseline();
        report.containment_assigned_before_child_exec = false;
        assert_eq!(validate_baseline(&report), Err(AdmissionError::ContainmentNotAssignedBeforeExec));
    }

    #[test]
    fn rejects_missing_group_termination_or_direct_exit_observation() {
        let mut report = baseline();
        report.can_terminate_contained_processes = false;
        assert_eq!(validate_baseline(&report), Err(AdmissionError::GroupTerminationUnavailable));
        let mut report = baseline();
        report.can_observe_direct_child_exit = false;
        assert_eq!(validate_baseline(&report), Err(AdmissionError::DirectChildExitUnobservable));
    }

    #[test]
    fn rejects_unavailable_pipe_closure() {
        let mut report = baseline();
        report.can_close_pipe_handles = false;
        assert_eq!(validate_baseline(&report), Err(AdmissionError::PipeClosureUnavailable));
    }

    #[test]
    fn optional_hardening_does_not_gate_baseline_or_claim_enforcement() {
        let mut report = baseline();
        report.optional_hardening = OptionalHardening {
            filesystem_sandbox: HardeningState::Unavailable,
            network_filter: HardeningState::Unknown,
            cpu_quota: HardeningState::NotConfigured,
            memory_quota: HardeningState::NotConfigured,
        };
        assert_eq!(validate_baseline(&report), Ok(()));
    }

    #[test]
    fn descendant_observation_is_reported_not_promised() {
        let mut report = baseline();
        report.can_observe_tracked_descendants = false;
        assert_eq!(validate_baseline(&report), Ok(()));
        report.can_observe_tracked_descendants = true;
        assert_eq!(validate_baseline(&report), Ok(()));
    }
}
