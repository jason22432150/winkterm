//! Windows-only storage admission, shared with the native desktop launcher.
#[path = "vault_windows_acl/directory.rs"]
mod directory;
pub(crate) use directory::{create_private_directory, verify_private};
use directory::{check_metadata, verify_descriptor, Acl, Local, Sid};
#[cfg(test)]
use directory::{create_directory_with_sddl, process_user};
use anyhow::{Context, Result};
use std::{ffi::c_void, fs::File, io, os::windows::io::AsRawHandle, path::{Path, PathBuf}, ptr};

#[link(name="advapi32")]
unsafe extern "system" {
    fn GetSecurityInfo(handle: *mut c_void, object_type: u32, information: u32,
        owner: *mut Sid, group: *mut Sid, dacl: *mut *mut Acl, sacl: *mut *mut Acl,
        descriptor: *mut *mut c_void) -> u32;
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
