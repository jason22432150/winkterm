//! Windows process lifecycle building block. No shell dispatch is exposed.
//! Assign the process to its private job at creation, not after it starts.
use std::{
    io,
    mem::{size_of, zeroed},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{HANDLE, ERROR_INSUFFICIENT_BUFFER},
    System::{
        JobObjects::{
            CreateJobObjectW, SetInformationJobObject, QueryInformationJobObject,
            TerminateJobObject, JobObjectExtendedLimitInformation,
            JobObjectBasicAccountingInformation, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        },
        Threading::{
            InitializeProcThreadAttributeList, UpdateProcThreadAttribute,
            DeleteProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
            PROC_THREAD_ATTRIBUTE_JOB_LIST, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
        },
    },
};

/// The only owned job handle is non-inheritable and unnamed.
pub struct Job {
    handle: OwnedHandle,
}

impl Job {
    pub fn new() -> io::Result<Self> {
        // SAFETY: null security attributes select a non-inheritable handle;
        // null name requests a new, unnamed job object.
        let raw = unsafe { CreateJobObjectW(null(), null()) };
        if raw.is_null() { return Err(io::Error::last_os_error()); }
        // SAFETY: CreateJobObjectW returned a newly owned handle.
        let job = Self { handle: unsafe { OwnedHandle::from_raw_handle(raw) } };
        // SAFETY: zero is valid for the integer fields of this C struct.
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { zeroed() };
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: initialized struct with its exact byte size; live job.
        if unsafe { SetInformationJobObject(job.raw(), JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    }

    fn raw(&self) -> HANDLE { self.handle.as_raw_handle() }

    pub fn terminate(&self, exit_code: u32) -> io::Result<()> {
        // SAFETY: live job handle; the exit code is an ordinary integer.
        if unsafe { TerminateJobObject(self.raw(), exit_code) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub fn active_processes(&self) -> io::Result<u32> {
        // SAFETY: integer-only output structure, writable at its exact size.
        let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = unsafe { zeroed() };
        if unsafe { QueryInformationJobObject(self.raw(), JobObjectBasicAccountingInformation,
            (&mut info as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
            size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32, null_mut()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(info.ActiveProcesses)
    }

    pub fn creation_attributes(&self) -> io::Result<JobAttributes<'_>> {
        JobAttributes::new(self, None)
    }

    pub(crate) fn stdio_attributes<'a>(&'a self, handles: [&'a OwnedHandle; 3]) -> io::Result<JobAttributes<'a>> {
        JobAttributes::new(self, Some(handles))
    }
}

/// The opaque attribute list and the job handle array must both stay
/// allocated until DeleteProcThreadAttributeList. Borrowing Job prevents
/// closing it before creation completes. Moving this struct does not move
/// its heap allocations.
pub struct JobAttributes<'a> {
    storage: Vec<usize>,
    _job_handles: Box<[HANDLE; 1]>,
    _job: &'a Job,
    stdio: Option<Box<[HANDLE; 3]>>,
    _stdio_owners: Option<[&'a OwnedHandle; 3]>,
}

impl<'a> JobAttributes<'a> {
    fn new(job: &'a Job, handles: Option<[&'a OwnedHandle; 3]>) -> io::Result<Self> {
        let count = if handles.is_some() { 2 } else { 1 };
        let mut bytes = 0usize;
        // SAFETY: the documented first sizing call has no output buffer.
        let first = unsafe { InitializeProcThreadAttributeList(null_mut(), count, 0, &mut bytes) };
        let error = io::Error::last_os_error();
        if first != 0 || error.raw_os_error() != Some(ERROR_INSUFFICIENT_BUFFER as i32)
            || bytes == 0 || bytes > 64 * 1024 {
            return Err(io::Error::other("Invalid process attribute list size"));
        }
        // Word-aligned storage for the opaque Windows structure.
        let mut storage = vec![0usize; bytes.div_ceil(size_of::<usize>())];
        // SAFETY: allocated writable aligned buffer of at least bytes.
        if unsafe { InitializeProcThreadAttributeList(storage.as_mut_ptr().cast(), count, 0, &mut bytes) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let stdio = handles.map(|h| Box::new(h.map(|h| h.as_raw_handle())));
        let mut attributes = Self { storage, _job_handles: Box::new([job.raw()]), _job: job,
            stdio, _stdio_owners: handles };
        // SAFETY: the handle array is heap allocated and outlives the list;
        // the job is borrowed. On error Drop deletes the initialized list.
        if unsafe { UpdateProcThreadAttribute(attributes.raw(), 0,
            PROC_THREAD_ATTRIBUTE_JOB_LIST as usize, attributes._job_handles.as_mut_ptr().cast(),
            size_of::<HANDLE>(), null_mut(), null_mut()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let list = attributes.raw();
        if let Some(handles) = attributes.stdio.as_mut() {
            // SAFETY: the borrowed owners and stable handle array outlive the
            // attribute list. All three handles are inheritable child stdio.
            if unsafe { UpdateProcThreadAttribute(list, 0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize, handles.as_mut_ptr().cast(),
                size_of::<[HANDLE; 3]>(), null_mut(), null_mut()) } == 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(attributes)
    }

    /// For STARTUPINFOEXW.lpAttributeList during CreateProcessW only.
    /// The pointer is invalid after this object's lifetime.
    pub fn raw(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.storage.as_mut_ptr().cast()
    }
}

impl Drop for JobAttributes<'_> {
    fn drop(&mut self) {
        // SAFETY: initialized once; backing allocations still live.
        unsafe { DeleteProcThreadAttributeList(self.raw()); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{os::windows::ffi::OsStrExt, path::PathBuf, time::{Duration, Instant}};
    use windows_sys::Win32::{
        Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT},
        System::{
            JobObjects::IsProcessInJob,
            Threading::{
                CreateProcessW, GetExitCodeProcess, ResumeThread,
                WaitForSingleObject, CREATE_NO_WINDOW, CREATE_SUSPENDED,
                EXTENDED_STARTUPINFO_PRESENT, PROCESS_INFORMATION, STARTUPINFOEXW,
            },
        },
    };

    // Fixed disposable fixture only, not a general command launcher.
    fn suspended_fixture(job: &Job) -> (OwnedHandle, OwnedHandle) {
        let exe = PathBuf::from(std::env::var_os("SystemRoot").expect("Windows SystemRoot"))
            .join("System32").join("cmd.exe");
        assert!(exe.is_absolute() && exe.is_file());
        let application: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
        let mut command: Vec<u16> = "\"cmd.exe\" /d /c exit /b 7".encode_utf16().chain(Some(0)).collect();
        let mut attrs = job.creation_attributes().unwrap();
        // SAFETY: zeroed Win32 startup and output structs.
        let mut startup: STARTUPINFOEXW = unsafe { zeroed() };
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        startup.lpAttributeList = attrs.raw();
        let mut info: PROCESS_INFORMATION = unsafe { zeroed() };
        // SAFETY: terminated strings, initialized attribute list, no inherited
        // handles, explicit executable path, and writable process output.
        let created = unsafe { CreateProcessW(application.as_ptr(), command.as_mut_ptr(),
            null(), null(), 0, CREATE_SUSPENDED | CREATE_NO_WINDOW | EXTENDED_STARTUPINFO_PRESENT,
            null(), null(), &startup.StartupInfo, &mut info) };
        assert_ne!(created, 0, "CreateProcessW with JOB_LIST: {}", io::Error::last_os_error());
        // SAFETY: successful creation transfers both handles.
        let process = unsafe { OwnedHandle::from_raw_handle(info.hProcess) };
        let thread = unsafe { OwnedHandle::from_raw_handle(info.hThread) };
        let mut member = 0;
        // SAFETY: both handles live; member is writable BOOL.
        assert_ne!(unsafe { IsProcessInJob(process.as_raw_handle(), job.raw(), &mut member) }, 0);
        assert_ne!(member, 0, "fixture must be in the job before resume");
        assert_eq!(job.active_processes().unwrap(), 1);
        assert_eq!(unsafe { WaitForSingleObject(process.as_raw_handle(), 0) }, WAIT_TIMEOUT);
        (process, thread)
    }

    fn exit_code(process: &OwnedHandle) -> u32 {
        assert_eq!(unsafe { WaitForSingleObject(process.as_raw_handle(), 5000) }, WAIT_OBJECT_0);
        let mut code = 0;
        assert_ne!(unsafe { GetExitCodeProcess(process.as_raw_handle(), &mut code) }, 0);
        code
    }

    fn wait_empty(job: &Job) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while job.active_processes().unwrap() != 0 {
            assert!(Instant::now() < deadline, "job still has active processes");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn private_job_terminates_suspended_member() {
        let job = Job::new().unwrap();
        assert_eq!(job.active_processes().unwrap(), 0);
        let (process, _thread) = suspended_fixture(&job);
        job.terminate(19).unwrap();
        assert_eq!(exit_code(&process), 19);
        wait_empty(&job);
    }

    #[test]
    fn closing_job_kills_suspended_member() {
        let job = Job::new().unwrap();
        let (process, _thread) = suspended_fixture(&job);
        drop(job);
        let _ = exit_code(&process);
    }

    #[test]
    fn normal_exit_preserves_code_and_releases_member() {
        let job = Job::new().unwrap();
        let (process, thread) = suspended_fixture(&job);
        assert_eq!(unsafe { ResumeThread(thread.as_raw_handle()) }, 1);
        assert_eq!(exit_code(&process), 7);
        wait_empty(&job);
    }
}
