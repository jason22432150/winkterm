//! Windows-only private staging ACLs. Create the directory with a protected
//! DACL from the start; child files inherit only the process user and SYSTEM.
//! No shell, localized account names, or post-write permission changes.
use anyhow::{bail, Context, Result};
use std::{ffi::c_void, fs::File, io, os::windows::{ffi::OsStrExt, fs::MetadataExt, io::AsRawHandle}, path::{Path, PathBuf}, ptr};

type Handle = *mut c_void;
type Sid = *mut c_void;
#[repr(C)]
struct SidAndAttributes { sid: Sid, attributes: u32 }
#[repr(C)]
struct SecurityAttributes {
    length: u32,
    descriptor: *mut c_void,
    inherit_handle: i32,
}
#[repr(C)]
struct Acl {
    revision: u8, sbz1: u8, size: u16, ace_count: u16, sbz2: u16,
}
#[repr(C)]
struct AceHeader { kind: u8, flags: u8, size: u16 }
#[repr(C)]
struct AllowAce { header: AceHeader, mask: u32, sid_start: u32 }

#[link(name="kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> Handle;
    fn CloseHandle(handle: Handle) -> i32;
    fn LocalFree(memory: *mut c_void) -> *mut c_void;
    fn CreateDirectoryW(path: *const u16, attrs: *const SecurityAttributes) -> i32;
}
#[link(name="advapi32")]
unsafe extern "system" {
    fn OpenProcessToken(process: Handle, access: u32, token: *mut Handle) -> i32;
    fn GetTokenInformation(token: Handle, class: u32, data: *mut c_void, size: u32, needed: *mut u32) -> i32;
    fn ConvertSidToStringSidW(sid: Sid, text: *mut *mut u16) -> i32;
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(text: *const u16, revision: u32, descriptor: *mut *mut c_void, size: *mut u32) -> i32;
    fn GetNamedSecurityInfoW(name: *const u16, object_type: u32, information: u32,
        owner: *mut Sid, group: *mut Sid, dacl: *mut *mut Acl, sacl: *mut *mut Acl,
        descriptor: *mut *mut c_void) -> u32;
    fn GetSecurityInfo(handle: Handle, object_type: u32, information: u32,
        owner: *mut Sid, group: *mut Sid, dacl: *mut *mut Acl, sacl: *mut *mut Acl,
        descriptor: *mut *mut c_void) -> u32;
    fn GetSecurityDescriptorControl(descriptor: *const c_void, control: *mut u16, revision: *mut u32) -> i32;
    fn GetAce(acl: *const Acl, index: u32, ace: *mut *mut c_void) -> i32;
}
struct Token(Handle);
impl Drop for Token {
    fn drop(&mut self) { unsafe { CloseHandle(self.0); } }
}
struct Local(*mut c_void);
impl Drop for Local {
    fn drop(&mut self) { unsafe { LocalFree(self.0); } }
}

fn wide(path: &Path) -> Result<Vec<u16>> {
    let mut value: Vec<u16> = path.as_os_str().encode_wide().collect();
    if value.contains(&0) { bail!("Invalid Windows snapshot path"); }
    value.push(0);
    Ok(value)
}

fn sid_string(sid: Sid) -> Result<String> {
    let mut raw = ptr::null_mut();
    // SAFETY: the caller provides a live SID from Windows token/ACL storage.
    if unsafe { ConvertSidToStringSidW(sid, &mut raw) } == 0 {
        return Err(io::Error::last_os_error()).context("Cannot convert Windows SID");
    }
    let _guard = Local(raw.cast());
    let mut len = 0;
    while unsafe { *raw.add(len) } != 0 { len += 1; }
    Ok(String::from_utf16(unsafe { std::slice::from_raw_parts(raw, len) })?)
}

fn process_user() -> Result<String> {
    let mut raw = ptr::null_mut();
    // TOKEN_QUERY, TokenUser. Use pointer-aligned storage for TOKEN_USER.
    if unsafe { OpenProcessToken(GetCurrentProcess(), 0x0008, &mut raw) } == 0 {
        return Err(io::Error::last_os_error()).context("Cannot inspect Windows process token");
    }
    let token = Token(raw);
    let mut needed = 0u32;
    unsafe { GetTokenInformation(token.0, 1, ptr::null_mut(), 0, &mut needed); }
    if needed < std::mem::size_of::<SidAndAttributes>() as u32 || needed > 65536 {
        bail!("Invalid Windows token user size");
    }
    let mut data = vec![0usize; (needed as usize).div_ceil(std::mem::size_of::<usize>())];
    if unsafe { GetTokenInformation(token.0, 1, data.as_mut_ptr().cast(), needed, &mut needed) } == 0 {
        return Err(io::Error::last_os_error()).context("Cannot read Windows process user");
    }
    let user = unsafe { &*data.as_ptr().cast::<SidAndAttributes>() };
    sid_string(user.sid)
}

/// Check the effective DACL itself, not the parent folder's display name.
/// Fail closed on NULL/unknown ACLs or any ACE for another principal.
pub(crate) fn verify_private(path: &Path, directory: bool) -> Result<()> {
    let name = wide(path)?;
    check_metadata(&std::fs::symlink_metadata(path)?, directory)?;
    let mut owner = ptr::null_mut();
    let mut acl = ptr::null_mut();
    let mut descriptor = ptr::null_mut();
    // SE_FILE_OBJECT, OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION.
    let code = unsafe { GetNamedSecurityInfoW(name.as_ptr(), 1, 5,
        &mut owner, ptr::null_mut(), &mut acl, ptr::null_mut(), &mut descriptor) };
    if code != 0 {
        return Err(io::Error::from_raw_os_error(code as i32)).context("Cannot verify Windows snapshot ACL");
    }
    let _guard = Local(descriptor);
    verify_descriptor(descriptor, owner, acl, directory)
}

fn check_metadata(metadata: &std::fs::Metadata, directory: bool) -> Result<()> {
    if metadata.file_attributes() & 0x400 != 0
        || (directory && !metadata.is_dir()) || (!directory && !metadata.is_file())
    {
        bail!("Windows private storage requires a regular non-reparse file or directory");
    }
    Ok(())
}

/// Validate the actual handle supplying key bytes or holding the lock.
pub(crate) fn verify_private_file(file: &File) -> Result<()> {
    check_metadata(&file.metadata()?, false)?;
    let mut owner = ptr::null_mut();
    let mut acl = ptr::null_mut();
    let mut descriptor = ptr::null_mut();
    let code = unsafe { GetSecurityInfo(file.as_raw_handle(), 1, 5,
        &mut owner, ptr::null_mut(), &mut acl, ptr::null_mut(), &mut descriptor) };
    if code != 0 {
        return Err(io::Error::from_raw_os_error(code as i32)).context("Cannot verify opened Windows file ACL");
    }
    let _guard = Local(descriptor);
    verify_descriptor(descriptor, owner, acl, false)
}

fn verify_descriptor(descriptor: *mut c_void, owner: Sid, acl: *mut Acl, directory: bool) -> Result<()> {
    let user = process_user()?;
    if acl.is_null() || descriptor.is_null() || owner.is_null() { bail!("Missing private Windows storage ACL or owner"); }
    let owner = sid_string(owner)?;
    // Elevated tokens may default ownership to built-in Administrators.
    // Administrators already have privileged takeover capability.
    if owner != user && owner != "S-1-5-18" && owner != "S-1-5-32-544" {
        bail!("Windows storage owner is not trusted");
    }
    let mut control = 0u16;
    let mut revision = 0u32;
    if unsafe { GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) } == 0 {
        return Err(io::Error::last_os_error()).context("Cannot inspect Windows ACL control");
    }
    // SE_DACL_PROTECTED: the directory must not inherit broad parent ACEs.
    if directory && control & 0x1000 == 0 { bail!("Windows private directory ACL must be protected"); }
    let mut has_user = false;
    for i in 0..unsafe { (*acl).ace_count } as u32 {
        let mut ace = ptr::null_mut();
        if unsafe { GetAce(acl, i, &mut ace) } == 0 || ace.is_null() {
            bail!("Cannot inspect Windows snapshot ACE");
        }
        let header = unsafe { &*ace.cast::<AceHeader>() };
        // ACCESS_ALLOWED_ACE_TYPE and at least the fixed fields + SID.
        if header.kind != 0 || header.size < 16 { bail!("Unexpected Windows snapshot ACE"); }
        let allow = unsafe { &*ace.cast::<AllowAce>() };
        let sid = sid_string(ptr::addr_of!(allow.sid_start).cast_mut().cast())?;
        if sid != user && sid != "S-1-5-18" {
            bail!("Windows snapshot ACL permits another principal");
        }
        // FILE_ALL_ACCESS; inherited-only rules do not grant current access.
        // The database parent must propagate private access to new
        // WAL/SHM/journal files, not just grant access to the directory.
        let inheritable = !directory || (header.flags & 0x0f == 0x03);
        if sid == user && allow.mask & 0x1f01ff == 0x1f01ff
            && header.flags & 0x08 == 0 && inheritable
        {
            has_user = true;
        }
    }
    if !has_user { bail!("Windows snapshot ACL does not grant the process user access"); }
    Ok(())
}

pub(crate) fn verify_parent(path: &Path) -> Result<()> {
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    verify_private(parent, true).context("Windows storage requires a dedicated private parent directory")
}

fn verify_if_present(path: &Path) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => verify_private(path, false),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

pub(crate) fn verify_database_storage(path: &Path) -> Result<()> {
    verify_parent(path)?;
    verify_if_present(path)?;
    for suffix in ["-wal", "-shm", "-journal", ".winkterm.lock"] {
        let mut name = path.as_os_str().to_os_string();
        name.push(suffix);
        verify_if_present(&PathBuf::from(name))?;
    }
    Ok(())
}

pub(crate) fn create_private_directory(path: &Path) -> Result<()> {
    let user = process_user()?;
    // OI/CI propagate to child files and directories. D:P blocks parent
    // inheritance; the only explicitly allowed identities are user/SYSTEM.
    let sddl = format!("D:P(A;OICI;FA;;;{user})(A;OICI;FA;;;SY)");
    create_directory_with_sddl(path, &sddl)?;
    if let Err(error) = verify_private(path, true) {
        let _ = std::fs::remove_dir(path);
        return Err(error);
    }
    Ok(())
}

fn create_directory_with_sddl(path: &Path, sddl: &str) -> Result<()> {
    let text: Vec<u16> = sddl.encode_utf16().chain(Some(0)).collect();
    let mut descriptor = ptr::null_mut();
    if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(
        text.as_ptr(), 1, &mut descriptor, ptr::null_mut()) } == 0
    {
        return Err(io::Error::last_os_error()).context("Cannot create private Windows ACL");
    }
    let _guard = Local(descriptor);
    let attrs = SecurityAttributes {
        length: std::mem::size_of::<SecurityAttributes>() as u32,
        descriptor, inherit_handle: 0,
    };
    let name = wide(path)?;
    // CreateDirectoryW refuses an existing path. Security is applied at creation.
    if unsafe { CreateDirectoryW(name.as_ptr(), &attrs) } == 0 {
        return Err(io::Error::last_os_error()).context("Cannot create private Windows staging directory");
    }
    Ok(())
}

#[cfg(test)]
mod vault_acl_tests {
    use super::*;

    #[test]
    fn private_parent_and_opened_file_reject_broad_acl() {
        let root = std::env::temp_dir().join(format!("winkterm-acl-{}", uuid::Uuid::new_v4()));
        create_private_directory(&root).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
        }
        let _cleanup = Cleanup(root.clone());
        let good = root.join("good.key");
        std::fs::write(&good, [11u8;32]).unwrap();
        verify_parent(&good).unwrap();
        verify_private_file(&File::open(&good).unwrap()).unwrap();
        assert!(crate::vault::VaultKey::from_file(&good).is_ok());
        let broad = root.join("broad");
        let user = process_user().unwrap();
        create_directory_with_sddl(&broad, &format!("D:P(A;OICI;FA;;;{user})(A;OICI;FA;;;SY)(A;OICI;FR;;;WD)")).unwrap();
        let bad = broad.join("bad.key");
        std::fs::write(&bad, [11u8;32]).unwrap();
        assert!(verify_parent(&bad).is_err());
        assert!(verify_private_file(&File::open(&bad).unwrap()).is_err());
        assert!(crate::vault::VaultKey::from_file(&bad).is_err());
        assert!(verify_database_storage(&broad.join("new.sqlite3")).is_err());
        assert!(crate::vault_maintenance::DatabaseLock::acquire(&broad.join("new.sqlite3")).is_err());
        assert!(!broad.join("new.sqlite3.winkterm.lock").exists());
        // A hard link retains the file ACL even when placed in a safe folder.
        let db = root.join("test.sqlite3");
        let sidecar = root.join("test.sqlite3-wal");
        std::fs::hard_link(&bad, &sidecar).unwrap();
        assert!(verify_database_storage(&db).is_err());
        assert!(crate::vault_maintenance::DatabaseLock::acquire(&db).is_err());
        std::fs::remove_file(&sidecar).unwrap();
        verify_database_storage(&db).unwrap();
    }
}
