//! Native process lifecycle for the non-privileged Worker fixture only.
//! Production Worker launch, managed authorization and tool dispatch remain disabled.
use crate::ai_local_exec::LocalOutput;
use crate::worker_platform::{
    validate_baseline, HardeningState, OptionalHardening, PlatformProvider,
    ProcessContainment, ProviderCapabilities, ProviderError,
};
use std::{path::Path, time::Duration};
use tokio::{sync::oneshot, task::JoinHandle};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixtureMode {
    Normal,
    ExitBeforeReady,
    ExitAfterReady,
    TruncatedFrame,
    StderrOverflow,
    StallAfterReady,
    SpawnDescendant,
}

impl FixtureMode {
    fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::ExitBeforeReady => "exit-before-ready",
            Self::ExitAfterReady => "exit-after-ready",
            Self::TruncatedFrame => "truncated-frame",
            Self::StderrOverflow => "stderr-overflow",
            Self::StallAfterReady => "stall-after-ready",
            Self::SpawnDescendant => "spawn-descendant",
        }
    }
}

/// Observational provider backed by the native mechanisms used by the fixture
/// launcher. inspect() does not spawn a process or execute a probe.
pub struct NativePlatformProvider;

impl PlatformProvider for NativePlatformProvider {
    fn name(&self) -> &'static str { "winkterm-native-lifecycle" }
    fn version(&self) -> &'static str { env!("CARGO_PKG_VERSION") }

    fn inspect(&self) -> Result<ProviderCapabilities, ProviderError> {
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let containment = ProcessContainment::PosixProcessGroup;
        #[cfg(windows)]
        let containment = ProcessContainment::WindowsJobObject;
        #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
        return Err(ProviderError::Unavailable);

        #[cfg(any(target_os = "linux", target_os = "macos", windows))]
        {
            Ok(ProviderCapabilities {
                provider_name: self.name().to_owned(),
                provider_version: self.version().to_owned(),
                private_stdio_pipes: true,
                direct_child_handle: true,
                process_containment: containment,
                containment_assigned_before_child_exec: true,
                can_terminate_contained_processes: true,
                can_observe_direct_child_exit: true,
                // Windows Job accounting observes all job members. POSIX
                // group cleanup verifies group emptiness but does not retain
                // individual descendant handles.
                can_observe_tracked_descendants: cfg!(windows),
                can_close_pipe_handles: true,
                optional_hardening: OptionalHardening {
                    filesystem_sandbox: HardeningState::NotConfigured,
                    network_filter: HardeningState::NotConfigured,
                    cpu_quota: HardeningState::NotConfigured,
                    memory_quota: HardeningState::NotConfigured,
                },
            })
        }
    }
}

pub struct WorkerFixtureProcess {
    pub result: oneshot::Receiver<Result<LocalOutput, &'static str>>,
    pub supervisor: JoinHandle<()>,
}

/// Start only the repository-built worker-fixture binary with a fixed mode.
/// The executable is never accepted from a remote request and no shell is used.
pub fn start_fixture(
    executable: &Path,
    working_directory: &Path,
    mode: FixtureMode,
    deadline: Duration,
) -> Result<WorkerFixtureProcess, &'static str> {
    #[cfg(windows)]
    let expected_name = "worker-fixture.exe";
    #[cfg(not(windows))]
    let expected_name = "worker-fixture";
    if !executable.is_absolute()
        || !executable.is_file()
        || executable.file_name().and_then(|name| name.to_str())
            .is_none_or(|name| {
                #[cfg(windows)]
                { !name.eq_ignore_ascii_case(expected_name) }
                #[cfg(not(windows))]
                { name != expected_name }
            })
        || !working_directory.is_absolute()
        || !working_directory.is_dir()
        || deadline.is_zero()
    {
        return Err("Invalid Worker fixture launch parameters");
    }

    let provider = NativePlatformProvider;
    let capabilities = provider.inspect().map_err(|_| "Native Worker provider unavailable")?;
    validate_baseline(&capabilities).map_err(|_| "Native Worker lifecycle baseline unavailable")?;

    let (tx, result) = oneshot::channel();
    #[cfg(unix)]
    {
        use std::process::Stdio;
        let mut command = tokio::process::Command::new(executable);
        command.arg(mode.as_str())
            .current_dir(working_directory)
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let child = crate::ai_local_exec::spawn_group(command)
            .map_err(|_| "Cannot start native Worker fixture")?;
        let supervisor = tokio::spawn(crate::ai_local_exec::supervise_group(
            child, deadline, tx, None,
        ));
        Ok(WorkerFixtureProcess { result, supervisor })
    }
    #[cfg(windows)]
    {
        let child = crate::ai_windows_exec::spawn_worker_fixture(
            executable, working_directory, mode.as_str(),
        ).map_err(|_| "Cannot start native Worker fixture")?;
        let supervisor = tokio::spawn(crate::ai_windows_exec::supervise(child, deadline, tx));
        Ok(WorkerFixtureProcess { result, supervisor })
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (mode, tx);
        Err("Native Worker fixture is unsupported on this platform")
    }
}
