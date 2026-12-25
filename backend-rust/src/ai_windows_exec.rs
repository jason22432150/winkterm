//! Independent Windows shell, owned by a private creation-time Job Object.
//! This is not a sandbox. It never writes to an existing interactive PTY.
use crate::{ai_local_exec::{LocalOutput, MAX_PIPE_BYTES}, ai_windows_job::Job};
use std::{
    ffi::OsString,
    io,
    mem::{size_of, zeroed},
    os::windows::{ffi::{OsStrExt, OsStringExt}, io::{AsRawHandle, FromRawHandle, OwnedHandle}},
    path::{Component, Path, PathBuf, Prefix},
    ptr::{null, null_mut},
    time::Duration,
};
use tokio::{sync::oneshot, time::Instant};
use windows_sys::Win32::{
    Foundation::{HANDLE, ERROR_BROKEN_PIPE, ERROR_NO_DATA, HANDLE_FLAG_INHERIT,
        SetHandleInformation, WAIT_OBJECT_0, WAIT_TIMEOUT},
    Security::SECURITY_ATTRIBUTES,
    Storage::FileSystem::ReadFile,
    System::{
        Pipes::{CreatePipe, PeekNamedPipe},
        SystemInformation::{GetSystemDirectoryW, GetWindowsDirectoryW},
        Threading::{CreateProcessW, GetExitCodeProcess, WaitForSingleObject,
            CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, EXTENDED_STARTUPINFO_PRESENT,
            PROCESS_INFORMATION, STARTUPINFOEXW, STARTF_USESTDHANDLES},
    },
};

const POLL: Duration = Duration::from_millis(20);
const CLEANUP_EXIT: u32 = 1;

fn wide(path: &Path) -> io::Result<Vec<u16>> {
    let mut value: Vec<u16> = path.as_os_str().encode_wide().collect();
    if value.contains(&0) { return Err(io::Error::other("Invalid Windows path")); }
    value.push(0);
    Ok(value)
}

fn system_directory(windows_root: bool) -> io::Result<PathBuf> {
    let mut value = vec![0u16; 32768];
    // SAFETY: writable UTF-16 storage with the specified capacity.
    let len = unsafe {
        if windows_root { GetWindowsDirectoryW(value.as_mut_ptr(), value.len() as u32) }
        else { GetSystemDirectoryW(value.as_mut_ptr(), value.len() as u32) }
    } as usize;
    if len == 0 || len >= value.len() { return Err(io::Error::other("Windows directory unavailable")); }
    let path = PathBuf::from(OsString::from_wide(&value[..len]));
    if !path.is_absolute() { return Err(io::Error::other("Invalid Windows directory")); }
    Ok(path)
}

fn environment(system: &Path, root: &Path, shell: &Path) -> Vec<u16> {
    // Case-insensitive sorted, explicit Unicode environment; never inherit
    // tokens, agent sockets, proxy settings or the backend's PATH.
    let mut result = Vec::new();
    for (key, value) in [("COMSPEC", shell), ("PATH", system), ("SystemRoot", root), ("WINDIR", root)] {
        result.extend(key.encode_utf16());
        result.push(b'=' as u16);
        result.extend(value.as_os_str().encode_wide());
        result.push(0);
    }
    result.push(0);
    result
}

fn pipe(child_reads: bool) -> io::Result<(OwnedHandle, OwnedHandle)> {
    let attrs = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: null_mut(), bInheritHandle: 1 };
    let (mut read, mut write): (HANDLE, HANDLE) = (null_mut(), null_mut());
    // SAFETY: initialized attributes and writable output handles.
    if unsafe { CreatePipe(&mut read, &mut write, &attrs, 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: successful CreatePipe transfers both handles.
    let read = unsafe { OwnedHandle::from_raw_handle(read) };
    let write = unsafe { OwnedHandle::from_raw_handle(write) };
    let parent = if child_reads { &write } else { &read };
    // SAFETY: live parent handle, clear inheritance only.
    if unsafe { SetHandleInformation(parent.as_raw_handle(), HANDLE_FLAG_INHERIT, 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((read, write))
}

struct OutputPipe {
    handle: OwnedHandle,
    bytes: Vec<u8>,
    eof: bool,
}

impl OutputPipe {
    fn new(handle: OwnedHandle) -> Self { Self { handle, bytes: Vec::new(), eof: false } }

    /// Exactly one reader per pipe; only read bytes already available.
    /// Bound each polling iteration so a flooding child cannot starve cancel.
    fn drain(&mut self) -> Result<(), &'static str> {
        if self.eof { return Ok(()); }
        let mut buffer = [0u8; 4096];
        for _ in 0..4 {
            let mut available = 0u32;
            // SAFETY: live pipe, only the available-byte output is requested.
            if unsafe { PeekNamedPipe(self.handle.as_raw_handle(), null_mut(), 0,
                null_mut(), &mut available, null_mut()) } == 0 {
                return self.pipe_error();
            }
            if available == 0 { return Ok(()); }
            let n = (available as usize).min(buffer.len());
            if n > MAX_PIPE_BYTES.saturating_sub(self.bytes.len()) {
                return Err("Local command output limit exceeded");
            }
            let mut actual = 0u32;
            // SAFETY: sole reader; n bytes were already available and fit
            // the writable buffer. Anonymous pipes use synchronous byte IO.
            if unsafe { ReadFile(self.handle.as_raw_handle(), buffer.as_mut_ptr(),
                n as u32, &mut actual, null_mut()) } == 0 {
                return self.pipe_error();
            }
            if actual == 0 { self.eof = true; return Ok(()); }
            if actual as usize > n { return Err("Local command output unavailable"); }
            self.bytes.extend_from_slice(&buffer[..actual as usize]);
        }
        Ok(())
    }

    fn pipe_error(&mut self) -> Result<(), &'static str> {
        let errno = io::Error::last_os_error().raw_os_error();
        if errno == Some(ERROR_BROKEN_PIPE as i32) || errno == Some(ERROR_NO_DATA as i32) {
            self.eof = true;
            Ok(())
        } else { Err("Local command output unavailable") }
    }
}

pub(crate) struct WindowsChild {
    job: Job,
    process: OwnedHandle,
    stdout: OutputPipe,
    stderr: OutputPipe,
}

impl WindowsChild {
    fn exit_code(&self) -> Result<Option<i32>, &'static str> {
        // SAFETY: live process handle; zero wait is nonblocking.
        match unsafe { WaitForSingleObject(self.process.as_raw_handle(), 0) } {
            WAIT_TIMEOUT => Ok(None),
            WAIT_OBJECT_0 => {
                let mut code = 0u32;
                // SAFETY: signaled process and writable DWORD. Do not infer
                // termination from STILL_ACTIVE, which is also a valid code.
                if unsafe { GetExitCodeProcess(self.process.as_raw_handle(), &mut code) } == 0 {
                    return Err("Local command wait failed");
                }
                Ok(Some(code as i32))
            }
            _ => Err("Local command wait failed"),
        }
    }

    fn terminate_remaining(&self) -> Result<(), &'static str> {
        if self.job.active_processes().map_err(|_| "Local job accounting failed")? != 0 {
            self.job.terminate(CLEANUP_EXIT).map_err(|_| "Local job cleanup failed")?;
        }
        Ok(())
    }

    /// Job accounting and direct-child process signaling are separate
    /// observations. Confirm the owned process handle is signaled as well.
    async fn wait_for_direct_exit(&self) -> Result<(), &'static str> {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if self.exit_code()?.is_some() {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err("Local direct process exit unconfirmed");
            }
            tokio::time::sleep(POLL).await;
        }
    }
}

fn spawn_inner(command: &str, cwd: &Path) -> io::Result<WindowsChild> {
    // cmd.exe cannot reliably honor UNC current directories. Only ordinary
    // absolute drive paths are accepted; do not silently substitute a cwd.
    if !cwd.is_absolute() || !matches!(cwd.components().next(),
        Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_))) {
        return Err(io::Error::other("Unsupported Windows execution directory"));
    }
    if command.contains('\0') { return Err(io::Error::other("Invalid command")); }
    let system = system_directory(false)?;
    let root = system_directory(true)?;
    let shell = system.join("cmd.exe");
    let application = wide(&shell)?;
    let cwd = wide(cwd)?;
    let env = environment(&system, &root, &shell);
    // /D disables AutoRun, /V:OFF disables delayed expansion, /S strips
    // our outer quotes. The approved command itself is shell syntax.
    let line: Vec<u16> = format!("\"cmd.exe\" /D /S /V:OFF /C \"{command}\"")
        .encode_utf16().chain(Some(0)).collect();
    spawn_native(application, cwd, env, line, None)
}

fn spawn_native(application: Vec<u16>, cwd: Vec<u16>, env: Vec<u16>,
    line: Vec<u16>, input: Option<&[u8]>) -> io::Result<WindowsChild> {
    spawn_native_inner(application,cwd,env,line,input,false).map(|(child,_)| child)
}

fn spawn_native_inner(application: Vec<u16>, cwd: Vec<u16>, mut env: Vec<u16>,
    mut line: Vec<u16>, input: Option<&[u8]>, keep_stdin: bool) -> io::Result<(WindowsChild,Option<OwnedHandle>)> {
    let job = Job::new()?;
    let (stdin, stdin_parent) = pipe(true)?;
    if let Some(input) = input {
        // Only a tiny fixed offline fixture prompt is supported here. Never
        // synchronously feed arbitrary user input to an anonymous pipe.
        if input.len() > 128 { return Err(io::Error::other("Fixture input too large")); }
        use windows_sys::Win32::Storage::FileSystem::WriteFile;
        let mut written = 0;
        // SAFETY: empty pipe, bounded input, live handle and writable count.
        if unsafe { WriteFile(stdin_parent.as_raw_handle(), input.as_ptr(),
            input.len() as u32, &mut written, null_mut()) } == 0 ||
            written as usize != input.len() {
            return Err(io::Error::other("Fixture stdin write failed"));
        }
    }
    let stdin_parent = keep_stdin.then_some(stdin_parent);
    let (stdout, stdout_child) = pipe(false)?;
    let (stderr, stderr_child) = pipe(false)?;
    // The explicit handle list admits only these three inheritable handles.
    let mut attributes = job.stdio_attributes([&stdin, &stdout_child, &stderr_child])?;
    // SAFETY: zero is a valid initial value for these Win32 structs.
    let mut startup: STARTUPINFOEXW = unsafe { zeroed() };
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.StartupInfo.hStdInput = stdin.as_raw_handle();
    startup.StartupInfo.hStdOutput = stdout_child.as_raw_handle();
    startup.StartupInfo.hStdError = stderr_child.as_raw_handle();
    startup.lpAttributeList = attributes.raw();
    let mut info: PROCESS_INFORMATION = unsafe { zeroed() };
    // SAFETY: all pointers reference live, initialized storage; the command
    // line and environment are terminated. The job and stdio attributes
    // remain live through creation. There is no uncontained fallback.
    if unsafe { CreateProcessW(application.as_ptr(), line.as_mut_ptr(), null(), null(), 1,
        CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT | EXTENDED_STARTUPINFO_PRESENT,
        env.as_mut_ptr().cast(), cwd.as_ptr(), &startup.StartupInfo, &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: successful CreateProcessW returned owned process/thread handles.
    let process = unsafe { OwnedHandle::from_raw_handle(info.hProcess) };
    let thread = unsafe { OwnedHandle::from_raw_handle(info.hThread) };
    drop(attributes);
    drop(thread);
    // Closing the stdin writer produces EOF; close all parent copies of
    // child pipe ends so output EOF reflects the child/job lifetime.
    drop((stdin, stdout_child, stderr_child));
    Ok((WindowsChild { job, process, stdout: OutputPipe::new(stdout), stderr: OutputPipe::new(stderr) },stdin_parent))
}

// Create a fresh directory with a protected DACL for the current token
// user; never modify ACLs on an existing path. Read back owner and DACL
// before using it. A trusted local parent and binary remain prerequisites.
pub(crate) fn prepare_codex_root(root: &Path) -> io::Result<PathBuf> {
    codex_root(root, true, true)
}

pub(crate) fn verify_codex_root(root: &Path) -> io::Result<PathBuf> {
    codex_root(root, false, true)
}

pub(crate) fn prepare_private_directory(root: &Path) -> io::Result<PathBuf> {
    codex_root(root, true, false)
}

fn codex_root(root: &Path, create: bool, children: bool) -> io::Result<PathBuf> {
    use std::{ffi::c_void, os::windows::fs::MetadataExt};
    use windows_sys::Win32::{
        Foundation::{LocalFree, ERROR_INSUFFICIENT_BUFFER},
        Security::{GetTokenInformation, TokenUser, TOKEN_QUERY, TOKEN_USER,
            GetSecurityDescriptorControl, GetAce, EqualSid, IsValidSid, ACL, ACCESS_ALLOWED_ACE},
        Security::Authorization::{ConvertSidToStringSidW,
            ConvertStringSecurityDescriptorToSecurityDescriptorW, GetNamedSecurityInfoW, SE_FILE_OBJECT},
        Storage::FileSystem::CreateDirectoryW,
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };
    struct Allocation(*mut c_void);
    impl Drop for Allocation {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: allocation returned by a LocalFree-owning Win32 API.
                unsafe { LocalFree(self.0); }
            }
        }
    }
    fn rejected() -> io::Error { io::Error::other("Offline Codex directory security unavailable") }
    if !root.is_absolute() { return Err(rejected()); }
    let name = root.file_name().ok_or_else(rejected)?;
    let parent = root.parent().ok_or_else(rejected)?.canonicalize()?;
    if !matches!(parent.components().next(), Some(Component::Prefix(p))
        if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))) {
        return Err(rejected());
    }
    let root = parent.join(name);
    // SAFETY: current process pseudo-handle and writable token output.
    let mut raw = null_mut();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw) } == 0 {
        return Err(rejected());
    }
    let token = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut needed = 0u32;
    // SAFETY: the zero-length query writes the required buffer size.
    if unsafe { GetTokenInformation(token.as_raw_handle(), TokenUser, null_mut(), 0, &mut needed) } != 0
        || io::Error::last_os_error().raw_os_error() != Some(ERROR_INSUFFICIENT_BUFFER as i32)
        || needed < size_of::<TOKEN_USER>() as u32 || needed > 65536 {
        return Err(rejected());
    }
    // Aligned storage for TOKEN_USER and its in-buffer SID.
    let mut data = vec![0usize; (needed as usize).div_ceil(size_of::<usize>())];
    if unsafe { GetTokenInformation(token.as_raw_handle(), TokenUser, data.as_mut_ptr().cast(),
        needed, &mut needed) } == 0 { return Err(rejected()); }
    // SAFETY: successful TokenUser query supplies a live SID in data.
    let sid = unsafe { (*data.as_ptr().cast::<TOKEN_USER>()).User.Sid };
    if sid.is_null() || unsafe { IsValidSid(sid) } == 0 { return Err(rejected()); }
    let mut sid_text = null_mut();
    if unsafe { ConvertSidToStringSidW(sid, &mut sid_text) } == 0 || sid_text.is_null() {
        return Err(rejected());
    }
    let _sid_text = Allocation(sid_text.cast());
    let mut len = 0;
    // SAFETY: Win32 returns a NUL-terminated SID string.
    while len < 256 && unsafe { *sid_text.add(len) } != 0 { len += 1; }
    if len == 256 { return Err(rejected()); }
    let sid_string = String::from_utf16(unsafe { std::slice::from_raw_parts(sid_text, len) })
        .map_err(|_| rejected())?;
    let sddl: Vec<u16> = format!("O:{sid_string}D:P(A;OICI;FA;;;{sid_string})")
        .encode_utf16().chain(Some(0)).collect();
    let mut descriptor = null_mut();
    if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), 1,
        &mut descriptor, null_mut()) } == 0 || descriptor.is_null() { return Err(rejected()); }
    let _descriptor = Allocation(descriptor);
    let attributes = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor, bInheritHandle: 0 };
    let create_private = |path: &Path| -> io::Result<()> {
        let name = wide(path)?;
        // No fallback to inherited/default ACL or existing directory.
        if create && unsafe { CreateDirectoryW(name.as_ptr(), &attributes) } == 0 { return Err(rejected()); }
        let metadata = std::fs::symlink_metadata(path)?;
        if !metadata.is_dir() || metadata.file_attributes() & 0x400 != 0 { return Err(rejected()); }
        let mut owner = null_mut();
        let mut dacl: *mut ACL = null_mut();
        let mut actual = null_mut();
        // OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION.
        if unsafe { GetNamedSecurityInfoW(name.as_ptr(), SE_FILE_OBJECT, 5,
            &mut owner, null_mut(), &mut dacl, null_mut(), &mut actual) } != 0 {
            return Err(rejected());
        }
        let _actual = Allocation(actual);
        let mut control = 0u16;
        let mut revision = 0u32;
        // Require explicit protected DACL, current owner, and exactly one
        // access-allowed ACE for that user, with full/inheritable rights.
        if actual.is_null() || owner.is_null() || dacl.is_null() ||
            unsafe { EqualSid(owner, sid) } == 0 ||
            unsafe { GetSecurityDescriptorControl(actual, &mut control, &mut revision) } == 0 ||
            control & 0x1004 != 0x1004 || unsafe { (*dacl).AceCount } != 1 {
            return Err(rejected());
        }
        let mut ace = null_mut();
        if unsafe { GetAce(dacl, 0, &mut ace) } == 0 || ace.is_null() { return Err(rejected()); }
        // SAFETY: successful GetAce returns an ACE within the live DACL.
        let ace = unsafe { &*ace.cast::<ACCESS_ALLOWED_ACE>() };
        if ace.Header.AceType != 0 || ace.Header.AceFlags != 3 || ace.Mask != 0x1f01ff ||
            (ace.Header.AceSize as usize) < size_of::<ACCESS_ALLOWED_ACE>() ||
            unsafe { EqualSid((&ace.SidStart as *const u32).cast_mut().cast(), sid) } == 0 {
            return Err(rejected());
        }
        Ok(())
    };
    create_private(&root)?;
    if children { for name in ["home", "codex", "work", "tmp"] { create_private(&root.join(name))?; } }
    Ok(root)
}

pub(crate) fn spawn_codex_probe(binary: &Path, root: &Path, login_status: bool) -> io::Result<WindowsChild> {
    let system = system_directory(false)?;
    let windows = system_directory(true)?;
    let home = root.join("home");
    let codex = root.join("codex");
    let work = root.join("work");
    let temp = root.join("tmp");
    let mut env = Vec::new();
    for (key, value) in [("CODEX_HOME",&codex), ("HOME",&home), ("PATH",&system),
        ("SystemRoot",&windows), ("TEMP",&temp), ("TMP",&temp), ("USERPROFILE",&home), ("WINDIR",&windows)] {
        env.extend(key.encode_utf16());
        env.push(b'=' as u16);
        env.extend(wide(value)?);
    }
    env.push(0);
    let line = (if login_status { "codex login status" } else { "codex --version" })
        .encode_utf16().chain(Some(0)).collect();
    spawn_native(wide(binary)?, wide(&work)?, env, line, None)
}

/// A single bounded RPC server's duplex pipes and owned creation-time Job.
/// Blocking Windows pipe I/O is offloaded by Tokio; dropping the future does
/// not cancel blocking pipe operations, so terminate and verify the entire
/// private Job before releasing the per-account operation lease.
pub(crate) struct WindowsCodexChild {
    process: WindowsChild,
    pipes: Option<(tokio::fs::File,tokio::fs::File,tokio::fs::File)>,
}
impl WindowsCodexChild {
    pub(crate) fn take_pipes(&mut self) -> Option<(tokio::fs::File,tokio::fs::File,tokio::fs::File)> {
        self.pipes.take()
    }
    pub(crate) async fn cleanup(self) -> Result<(), &'static str> {
        self.process.terminate_remaining()?;
        tokio::time::timeout(Duration::from_secs(5), async {
            while self.process.job.active_processes().map_err(|_|"Local job accounting failed")? != 0 {
                tokio::time::sleep(POLL).await;
            }
            self.process.wait_for_direct_exit().await
        }).await.map_err(|_|"Local job cleanup unconfirmed")?
    }
}

pub(crate) fn spawn_codex_app_server(binary: &Path, root: &Path, cwd: &Path) -> io::Result<WindowsCodexChild> {
    use std::os::windows::fs::MetadataExt;
    let root=verify_codex_root(root)?;
    // Verify the original path's ACL and reparse attribute before use,
    // not merely the canonicalized target of a replacement symlink.
    let m=std::fs::symlink_metadata(cwd)?;
    if !m.is_dir() || m.file_attributes() & 0x400 != 0 {
        return Err(io::Error::other("Invalid Codex app-server cwd"));
    }
    let cwd=codex_root(cwd,false,false)?;
    if cwd.parent()!=Some(root.join("tmp").as_path()) ||
        std::fs::read_dir(&cwd)?.next().is_some() {
        return Err(io::Error::other("Invalid Codex app-server cwd"));
    }
    if !binary.is_absolute() || !binary.is_file() ||
        !binary.extension().and_then(|e|e.to_str()).is_some_and(|v|v.eq_ignore_ascii_case("exe")) {
        return Err(io::Error::other("Invalid native Codex binary"));
    }
    let system=system_directory(false)?;
    let windows=system_directory(true)?;
    let home=root.join("home");
    let codex=root.join("codex");
    let temp=root.join("tmp");
    let mut env=Vec::new();
    for (key,value) in [("APPDATA",&home),("CODEX_HOME",&codex),("HOME",&home),
        ("LOCALAPPDATA",&home),("PATH",&system),("SystemRoot",&windows),("TEMP",&temp),
        ("TMP",&temp),("USERPROFILE",&home),("WINDIR",&windows)] {
        env.extend(key.encode_utf16());env.push(b'=' as u16);env.extend(wide(value)?);
    }
    env.push(0);
    // Windows argv escaping: literal quotes inside config assignment values.
    // Exact executable chosen through lpApplicationName, no shell/URL/user args.
    let line=r#"codex app-server --listen stdio:// --disable hooks -c analytics.enabled=false -c model_provider=\"openai\" -c cli_auth_credentials_store=\"file\""#;
    let (process,stdin)=spawn_native_inner(wide(binary)?,wide(&cwd)?,env,line.encode_utf16().chain(Some(0)).collect(),None,true)?;
    // Duplicate inherited parent read handles by ownership conversion, keeping
    // originals in the process guard until the whole Job is terminated.
    let stdin=tokio::fs::File::from_std(std::fs::File::from(stdin.ok_or_else(||io::Error::other("Codex stdin unavailable"))?));
    let stdout=tokio::fs::File::from_std(std::fs::File::from(process.stdout.handle.try_clone()?));
    let stderr=tokio::fs::File::from_std(std::fs::File::from(process.stderr.handle.try_clone()?));
    Ok(WindowsCodexChild {process,pipes:Some((stdin,stdout,stderr))})
}

// Test-only native process path. No shell, arbitrary browser arguments or
// inherited environment. The fixture binary is built from repository source.
#[cfg(test)]
pub(crate) fn spawn_codex_fixture(binary: &Path, root: &Path, mode: &str) -> io::Result<WindowsChild> {
    if !binary.is_absolute() || !binary.is_file() ||
        !binary.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("exe")) ||
        !root.is_absolute() || !matches!(mode, "ok" | "error" | "tool" | "overflow" | "timeout" | "cancel") {
        return Err(io::Error::other("Invalid native fixture"));
    }
    let system = system_directory(false)?;
    let windows = system_directory(true)?;
    let home = root.join("home");
    let codex = root.join("codex");
    let work = root.join("work");
    let temp = root.join("tmp");
    for path in [&home,&codex,&work,&temp] { std::fs::create_dir(path)?; }
    // Fixed, sorted environment; fixture uses no real account or credential.
    let mut env = Vec::new();
    for (key, value) in [("CODEX_HOME",&codex), ("HOME",&home), ("PATH",&system),
        ("SystemRoot",&windows), ("TEMP",&temp), ("TMP",&temp), ("USERPROFILE",&home),
        ("WINDIR",&windows)] {
        let value = wide(value)?;
        env.extend(key.encode_utf16());
        env.push(b'=' as u16);
        env.extend(value);
    }
    env.push(0);
    // argv[0] is a fixed label; lpApplicationName selects the exact native
    // executable. Remaining args are fixed tokens, not interpolated paths.
    let line = format!("codex-fixture --ask-for-approval never exec --json --sandbox read-only --skip-git-repo-check - {mode}")
        .encode_utf16().chain(Some(0)).collect();
    spawn_native(wide(binary)?,wide(&work)?,env,line,Some(b"Reply with the word OK only."))
}

/// Launch the fixed Worker protocol fixture directly in a private Job Object.
/// This path accepts no shell, user command, inherited environment or extra argv.
pub(crate) fn spawn_worker_fixture(binary: &Path, cwd: &Path, mode: &str) -> io::Result<WindowsChild> {
    if !binary.is_absolute()
        || !binary.is_file()
        || !binary.extension().and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
        || !cwd.is_absolute()
        || !matches!(cwd.components().next(),
            Some(Component::Prefix(prefix)) if matches!(prefix.kind(), Prefix::Disk(_)))
        || !matches!(mode, "normal" | "exit-before-ready" | "exit-after-ready"
            | "truncated-frame" | "stderr-overflow" | "stall-after-ready" | "spawn-descendant")
    {
        return Err(io::Error::other("Invalid Worker fixture launch"));
    }
    let system = system_directory(false)?;
    let windows = system_directory(true)?;
    let shell = system.join("cmd.exe");
    let env = environment(&system, &windows, &shell);
    let line: Vec<u16> = format!("worker-fixture {mode}").encode_utf16().chain(Some(0)).collect();
    // spawn_native applies PROC_THREAD_ATTRIBUTE_JOB_LIST during CreateProcessW,
    // so the first instruction and all descendants inherit the Job Object.
    spawn_native(wide(binary)?, wide(cwd)?, env, line, None)
}

pub(crate) fn spawn(command: &str, cwd: &Path) -> Result<WindowsChild, &'static str> {
    spawn_inner(command, cwd).map_err(|_| "Cannot start independent Windows command")
}

async fn collect(child: &mut WindowsChild) -> Result<i32, &'static str> {
    let mut code = None;
    loop {
        child.stdout.drain()?;
        child.stderr.drain()?;
        if code.is_none() {
            if let Some(exit) = child.exit_code()? {
                code = Some(exit);
                // Preserve the leader's real code, then terminate remaining
                // job members before draining their final buffered output.
                child.terminate_remaining()?;
            }
        }
        if let Some(exit) = code {
            if child.stdout.eof && child.stderr.eof { return Ok(exit); }
        }
        tokio::time::sleep(POLL).await;
    }
}

pub(crate) async fn supervise(mut child: WindowsChild, deadline: Duration,
    mut tx: oneshot::Sender<Result<LocalOutput, &'static str>>)
{
    let result = tokio::select! {
        biased;
        _ = tx.closed() => Err("Local command cancelled"),
        work = tokio::time::timeout(deadline, collect(&mut child)) => match work {
            Ok(result) => result,
            Err(_) => Err("Local command timed out"),
        }
    };
    let cleanup = async {
        child.terminate_remaining()?;
        // Keep the caller's semaphore permit in its supervisor until the
        // job has no live processes. No new job is started on this permit.
        while child.job.active_processes().map_err(|_| "Local job accounting failed")? != 0 {
            tokio::time::sleep(POLL).await;
        }
        // Do not infer direct-child exit solely from a zero job member count.
        child.wait_for_direct_exit().await?;
        Ok::<(), &'static str>(())
    }.await;
    // Closing the last job handle also kills members on error/runtime drop.
    let output = match (cleanup, result) {
        (Err(message), _) | (_, Err(message)) => Err(message),
        (Ok(()), Ok(code)) => Ok(LocalOutput { exit_code: Some(code),
            stdout: std::mem::take(&mut child.stdout.bytes), stderr: std::mem::take(&mut child.stderr.bytes) }),
    };
    drop(child);
    let _ = tx.send(output);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ai_approval::{ApprovalContext, ApprovalPolicy, ApprovalSlot, ApprovedCommand, CommandProposal, ExecutionScope},
        ai_local_exec::LocalExecutor};
    use serde_json::json;
    use uuid::Uuid;

    fn context() -> ApprovalContext {
        ApprovalContext::new("admin".into(), "win-test".into(), Uuid::new_v4(),
            "fixture-terminal".into(), Uuid::new_v4()).unwrap().with_scope(ExecutionScope::IndependentLocal)
    }
    fn grant(ctx: &ApprovalContext, command: &str) -> ApprovedCommand {
        let proposal = CommandProposal::parse(&json!({"tool":"terminal_exec","command":command}).to_string()).unwrap();
        let mut slot = ApprovalSlot::default();
        let now = std::time::Instant::now();
        let id = slot.propose(ApprovalPolicy::Ask, ctx.clone(), proposal, now).unwrap().approval_id;
        slot.decide(id, ctx, true, ApprovalPolicy::Ask, now).unwrap().unwrap()
    }
    async fn run(command: &str, cwd: &Path, deadline: Duration) -> Result<LocalOutput, &'static str> {
        let child = spawn(command, cwd)?;
        let (tx, rx) = oneshot::channel();
        tokio::spawn(supervise(child, deadline, tx));
        rx.await.unwrap()
    }

    #[tokio::test]
    async fn approved_shell_reports_exit_and_separate_output() {
        let ctx = context();
        let executor = LocalExecutor::default();
        let result = executor.execute(grant(&ctx, "echo hello&echo error>&2&exit /b 7"),
            &ctx, ApprovalPolicy::Ask, &std::env::temp_dir(), || true).await.unwrap();
        assert_eq!(result.exit_code, Some(7));
        assert_eq!(result.stdout, b"hello\r\n");
        assert_eq!(result.stderr, b"error\r\n");
    }

    #[tokio::test]
    async fn cleared_environment_eof_and_explicit_cwd() {
        let dir = std::env::temp_dir().join(format!("winkterm-win-{}", Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let ctx = context();
        let executor = LocalExecutor::default();
        // Separate the assertions: cmd.exe IF/SET /P and chained commands
        // have subtle parser/errorlevel behavior. Do not infer that all
        // commands ran merely from the final EXIT /B 0.
        for command in ["if defined WINKTERM_WEB_ACCESS_KEY (exit /b 9) else (exit /b 0)",
            "if defined SSH_AUTH_SOCK (exit /b 9) else (exit /b 0)",
            "set /p line= & if errorlevel 1 (exit /b 0) else (exit /b 9)"] {
            let result = executor.execute(grant(&ctx, command), &ctx, ApprovalPolicy::Ask, &dir, || true).await.unwrap();
            assert_eq!(result.exit_code, Some(0), "fixture {command}: {result:?}");
        }
        let result = executor.execute(grant(&ctx, "cd"), &ctx, ApprovalPolicy::Ask, &dir, || true).await.unwrap();
        assert_eq!(result.exit_code, Some(0), "{result:?}");
        // Compare native paths (canonicalized) rather than drive-letter case.
        let cwd_text = String::from_utf8(result.stdout).expect("ASCII CI fixture path");
        assert_eq!(std::fs::canonicalize(cwd_text.trim_end()).unwrap(), std::fs::canonicalize(&dir).unwrap());
        let result = executor.execute(grant(&ctx, "echo fixture>marker"), &ctx, ApprovalPolicy::Ask, &dir, || true).await.unwrap();
        assert_eq!(result.exit_code, Some(0), "{result:?}");
        assert_eq!(std::fs::read(dir.join("marker")).unwrap(), b"fixture\r\n");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn denied_and_mismatched_grants_never_execute() {
        let ctx = context();
        let other = context();
        let executor = LocalExecutor::default();
        let cwd = std::env::temp_dir();
        let preview = ctx.clone().with_scope(ExecutionScope::PreviewOnly);
        assert!(matches!(executor.execute(grant(&preview,"exit /b 1"),&preview,ApprovalPolicy::Ask,&cwd,|| true).await,
            Err("Independent local execution scope required")));
        assert!(matches!(executor.execute(grant(&ctx,"exit /b 1"),&other,ApprovalPolicy::Ask,&cwd,|| true).await,
            Err("Tool authorization no longer valid")));
        assert!(matches!(executor.execute(grant(&ctx,"exit /b 1"),&ctx,ApprovalPolicy::ReadOnly,&cwd,|| true).await,
            Err("Tool authorization no longer valid")));
        assert!(matches!(executor.execute(grant(&ctx,"exit /b 1"),&ctx,ApprovalPolicy::Ask,&cwd,|| false).await,
            Err("Local execution authorization changed")));
    }

    #[tokio::test]
    async fn timeout_and_bounded_output() {
        let dir = std::env::temp_dir().join(format!("winkterm-pipe-{}", Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let timed_out = run("ping -n 6 127.0.0.1 >nul", &dir, Duration::from_millis(100)).await;
        assert_eq!(timed_out.unwrap_err(), "Local command timed out");

        // TYPE redirects once, not on each of thousands of cmd.exe FOR
        // iterations. A digit immediately before '>&2' is parsed by cmd
        // as a handle number, NOT as the final byte of an echo payload.
        for (redirect, stderr) in [("", false), ("1>&2 ", true)] {
            let command = format!("{redirect}type payload.txt");
            let payload = vec![b'x'; MAX_PIPE_BYTES];
            std::fs::write(dir.join("payload.txt"), &payload).unwrap();
            let exact = run(&command, &dir, Duration::from_secs(10)).await.unwrap();
            assert_eq!(exact.exit_code, Some(0));
            let (captured, other) = if stderr { (exact.stderr, exact.stdout) } else { (exact.stdout, exact.stderr) };
            assert!(other.is_empty() && captured == payload, "exact boundary on wrong pipe or truncated");
            std::fs::write(dir.join("payload.txt"), vec![b'x'; MAX_PIPE_BYTES + 1]).unwrap();
            assert_eq!(run(&command, &dir, Duration::from_secs(10)).await.unwrap_err(),
                "Local command output limit exceeded");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
