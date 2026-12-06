//! Platform sandbox provider contract and fail-closed admission.
use std::fmt;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IsolationProfile { SandboxRequired, RestrictedProcess, TrustedLocal }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IsolationLevel { SandboxEnforced, RestrictedProcess, TrustedLocal, Unavailable }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilesystemMode { Denied, WorkspaceAndRunTemp, Unrestricted, Unknown }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessTreeMode { ContainedAndReaped, ParentOnly, Unknown }
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkMode { None, OutboundApproved, Unrestricted, Unknown }
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceControls {
 pub memory_limit_enforced: bool, pub cpu_limit_enforced: bool,
 pub process_count_limit_enforced: bool, pub wall_clock_deadline_enforced: bool,
 pub output_limit_enforced: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CapabilityReport {
 pub provider_name: String, pub provider_version: String, pub isolation_level: IsolationLevel,
 pub filesystem: FilesystemMode, pub process_tree: ProcessTreeMode,
 pub resources: ResourceControls, pub network: NetworkMode,
 pub executable_identity_verified: bool, pub unavailable_controls: Vec<String>,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequiredControls {
 pub filesystem: FilesystemMode, pub process_tree: ProcessTreeMode,
 pub resources: ResourceControls, pub network: NetworkMode, pub executable_identity: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdmissionError {
 ProviderUnavailable, InvalidProviderReport, IsolationLevelInsufficient,
 FilesystemControlMissing, ProcessTreeControlMissing,
 ResourceControlMissing(&'static str), NetworkPolicyMismatch, ExecutableIdentityUnverified,
}
impl fmt::Display for AdmissionError { fn fmt(&self, f:&mut fmt::Formatter<'_>)->fmt::Result { write!(f,"{self:?}") } }
impl std::error::Error for AdmissionError {}
/// Observational only: implementations must not start a Worker during inspection.
pub trait PlatformProvider: Send + Sync {
 fn name(&self)-> &'static str;
 fn version(&self)-> &'static str;
 fn inspect(&self, profile:IsolationProfile)->Result<CapabilityReport,AdmissionError>;
}
/// Validates a provider report before a future launcher may spawn a process.
pub fn validate_admission(profile:IsolationProfile, report:&CapabilityReport, required:&RequiredControls)->Result<(),AdmissionError>{
 if report.provider_name.trim().is_empty() || report.provider_version.trim().is_empty(){return Err(AdmissionError::InvalidProviderReport);}
 if !report.unavailable_controls.is_empty() || report.isolation_level==IsolationLevel::Unavailable{return Err(AdmissionError::ProviderUnavailable);}
 if profile==IsolationProfile::SandboxRequired && report.isolation_level!=IsolationLevel::SandboxEnforced{return Err(AdmissionError::IsolationLevelInsufficient);}
 if report.filesystem!=required.filesystem || report.filesystem==FilesystemMode::Unknown{return Err(AdmissionError::FilesystemControlMissing);}
 if report.process_tree!=required.process_tree || report.process_tree!=ProcessTreeMode::ContainedAndReaped{return Err(AdmissionError::ProcessTreeControlMissing);}
 let a=&report.resources; let r=&required.resources;
 if r.memory_limit_enforced&&!a.memory_limit_enforced{return Err(AdmissionError::ResourceControlMissing("memory"));}
 if r.cpu_limit_enforced&&!a.cpu_limit_enforced{return Err(AdmissionError::ResourceControlMissing("cpu"));}
 if r.process_count_limit_enforced&&!a.process_count_limit_enforced{return Err(AdmissionError::ResourceControlMissing("process_count"));}
 if r.wall_clock_deadline_enforced&&!a.wall_clock_deadline_enforced{return Err(AdmissionError::ResourceControlMissing("wall_clock"));}
 if r.output_limit_enforced&&!a.output_limit_enforced{return Err(AdmissionError::ResourceControlMissing("output"));}
 if report.network!=required.network || report.network==NetworkMode::Unknown{return Err(AdmissionError::NetworkPolicyMismatch);}
 if required.executable_identity&&!report.executable_identity_verified{return Err(AdmissionError::ExecutableIdentityUnverified);}
 Ok(())
}
#[cfg(test)]
mod tests{
 use super::*;
 fn required()->RequiredControls{RequiredControls{filesystem:FilesystemMode::WorkspaceAndRunTemp,process_tree:ProcessTreeMode::ContainedAndReaped,resources:ResourceControls{memory_limit_enforced:true,cpu_limit_enforced:true,process_count_limit_enforced:true,wall_clock_deadline_enforced:true,output_limit_enforced:true},network:NetworkMode::None,executable_identity:true}}
 fn report()->CapabilityReport{CapabilityReport{provider_name:"test-provider".into(),provider_version:"fixture-1".into(),isolation_level:IsolationLevel::SandboxEnforced,filesystem:FilesystemMode::WorkspaceAndRunTemp,process_tree:ProcessTreeMode::ContainedAndReaped,resources:required().resources,network:NetworkMode::None,executable_identity_verified:true,unavailable_controls:vec![]}}
 #[test] fn accepts_complete_report(){assert_eq!(validate_admission(IsolationProfile::SandboxRequired,&report(),&required()),Ok(()));}
 #[test] fn rejects_restricted_profile(){let mut r=report();r.isolation_level=IsolationLevel::RestrictedProcess;assert_eq!(validate_admission(IsolationProfile::SandboxRequired,&r,&required()),Err(AdmissionError::IsolationLevelInsufficient));}
 #[test] fn rejects_missing_process_tree(){let mut r=report();r.process_tree=ProcessTreeMode::ParentOnly;assert_eq!(validate_admission(IsolationProfile::SandboxRequired,&r,&required()),Err(AdmissionError::ProcessTreeControlMissing));}
 #[test] fn rejects_missing_memory_limit(){let mut r=report();r.resources.memory_limit_enforced=false;assert_eq!(validate_admission(IsolationProfile::SandboxRequired,&r,&required()),Err(AdmissionError::ResourceControlMissing("memory")));}
 #[test] fn rejects_unknown_network(){let mut r=report();r.network=NetworkMode::Unknown;assert_eq!(validate_admission(IsolationProfile::SandboxRequired,&r,&required()),Err(AdmissionError::NetworkPolicyMismatch));}
 #[test] fn rejects_unverified_executable(){let mut r=report();r.executable_identity_verified=false;assert_eq!(validate_admission(IsolationProfile::SandboxRequired,&r,&required()),Err(AdmissionError::ExecutableIdentityUnverified));}
 #[test] fn rejects_unavailable_control(){let mut r=report();r.unavailable_controls.push("network-filter".into());assert_eq!(validate_admission(IsolationProfile::SandboxRequired,&r,&required()),Err(AdmissionError::ProviderUnavailable));}
}
