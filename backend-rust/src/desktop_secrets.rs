// Desktop-only credentials. No provider tokens in SQLite, JSON, CLI argv,
// inherited environment or stdout. OS keyring absence is a hard failure.
use sha2::{Digest, Sha256};
use std::path::Path;
use zeroize::Zeroizing;

const UNAVAILABLE: &str = "Native credential store unavailable";
pub struct DesktopSecrets {
    service: String,
    #[cfg(test)]
    fixture: Option<std::sync::Mutex<std::collections::HashMap<String, Zeroizing<String>>>>,
    #[cfg(test)]
    unavailable: std::sync::atomic::AtomicBool,
}
impl DesktopSecrets {
    pub fn new(root: &Path) -> Self {
        let hash = Sha256::digest(root.as_os_str().to_string_lossy().as_bytes());
        Self {
            service: format!("org.winkterm.desktop.ai.{:x}", hash),
            #[cfg(test)]
            fixture: None,
            #[cfg(test)]
            unavailable: std::sync::atomic::AtomicBool::new(false),
        }
    }
    #[cfg(test)]
    pub(crate) fn fixture() -> Self {
        Self {
            service: "test-fixture".into(),
            fixture: Some(Default::default()),
            unavailable: std::sync::atomic::AtomicBool::new(false),
        }
    }
    #[cfg(test)]
    pub(crate) fn fail(&self, fail: bool) {
        self.unavailable
            .store(fail, std::sync::atomic::Ordering::Release);
    }
    fn valid_id(id: &str) -> Result<(), &'static str> {
        if id.is_empty()
            || id.len() > 100
            || !id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err("Invalid credential reference");
        }
        Ok(())
    }
    pub fn get(&self, id: &str) -> Result<Option<Zeroizing<String>>, &'static str> {
        Self::valid_id(id)?;
        #[cfg(test)]
        if let Some(fixture) = &self.fixture {
            if self.unavailable.load(std::sync::atomic::Ordering::Acquire) {
                return Err(UNAVAILABLE);
            }
            return Ok(fixture.lock().map_err(|_| UNAVAILABLE)?.get(id).cloned());
        }
        platform::get(&self.service, id)
    }
    pub fn set(&self, id: &str, value: &str) -> Result<(), &'static str> {
        Self::valid_id(id)?;
        if value.is_empty() || value.len() > 4096 || !value.bytes().all(|b| (33..=126).contains(&b))
        {
            return Err("Invalid credential");
        }
        #[cfg(test)]
        if let Some(fixture) = &self.fixture {
            if self.unavailable.load(std::sync::atomic::Ordering::Acquire) {
                return Err(UNAVAILABLE);
            }
            fixture
                .lock()
                .map_err(|_| UNAVAILABLE)?
                .insert(id.to_owned(), Zeroizing::new(value.to_owned()));
            return Ok(());
        }
        platform::set(&self.service, id, value)
    }
    pub fn delete(&self, id: &str) -> Result<(), &'static str> {
        Self::valid_id(id)?;
        #[cfg(test)]
        if let Some(fixture) = &self.fixture {
            if self.unavailable.load(std::sync::atomic::Ordering::Acquire) {
                return Err(UNAVAILABLE);
            }
            fixture.lock().map_err(|_| UNAVAILABLE)?.remove(id);
            return Ok(());
        }
        platform::delete(&self.service, id)
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use std::{
        ffi::{c_char, c_void},
        ptr::{null, null_mut},
    };
    type Ref = *mut c_void;
    const NOT_FOUND: i32 = -25300;
    #[link(name = "Security", kind = "framework")]
    unsafe extern "C" {
        fn SecKeychainFindGenericPassword(
            keychain: *const c_void,
            sl: u32,
            s: *const c_char,
            al: u32,
            a: *const c_char,
            pl: *mut u32,
            p: *mut Ref,
            item: *mut Ref,
        ) -> i32;
        fn SecKeychainAddGenericPassword(
            keychain: *const c_void,
            sl: u32,
            s: *const c_char,
            al: u32,
            a: *const c_char,
            pl: u32,
            p: *const c_void,
            item: *mut Ref,
        ) -> i32;
        fn SecKeychainItemModifyAttributesAndData(
            item: Ref,
            attrs: *const c_void,
            len: u32,
            data: *const c_void,
        ) -> i32;
        fn SecKeychainItemFreeContent(attrs: *const c_void, data: Ref) -> i32;
        fn SecKeychainItemDelete(item: Ref) -> i32;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(ptr: *const c_void);
    }
    pub fn get(s: &str, a: &str) -> Result<Option<Zeroizing<String>>, &'static str> {
        unsafe {
            let (mut len, mut data) = (0u32, null_mut());
            let status = SecKeychainFindGenericPassword(
                null(),
                s.len() as u32,
                s.as_ptr().cast(),
                a.len() as u32,
                a.as_ptr().cast(),
                &mut len,
                &mut data,
                null_mut(),
            );
            if status == NOT_FOUND {
                return Ok(None);
            }
            if status != 0 {
                return Err(UNAVAILABLE);
            }
            let result = if data.is_null() || len == 0 || len > 4096 {
                Err(UNAVAILABLE)
            } else {
                let bytes = std::slice::from_raw_parts(data.cast::<u8>(), len as usize);
                std::str::from_utf8(bytes)
                    .map(|x| Some(Zeroizing::new(x.to_owned())))
                    .map_err(|_| UNAVAILABLE)
            };
            if !data.is_null() {
                SecKeychainItemFreeContent(null(), data);
            }
            result
        }
    }
    pub fn set(s: &str, a: &str, v: &str) -> Result<(), &'static str> {
        unsafe {
            let mut item = null_mut();
            let status = SecKeychainFindGenericPassword(
                null(),
                s.len() as u32,
                s.as_ptr().cast(),
                a.len() as u32,
                a.as_ptr().cast(),
                null_mut(),
                null_mut(),
                &mut item,
            );
            let result = if status == NOT_FOUND {
                SecKeychainAddGenericPassword(
                    null(),
                    s.len() as u32,
                    s.as_ptr().cast(),
                    a.len() as u32,
                    a.as_ptr().cast(),
                    v.len() as u32,
                    v.as_ptr().cast(),
                    null_mut(),
                )
            } else if status == 0 && !item.is_null() {
                let code = SecKeychainItemModifyAttributesAndData(
                    item,
                    null(),
                    v.len() as u32,
                    v.as_ptr().cast(),
                );
                CFRelease(item);
                code
            } else {
                status
            };
            if result == 0 {
                Ok(())
            } else {
                Err(UNAVAILABLE)
            }
        }
    }
    pub fn delete(s: &str, a: &str) -> Result<(), &'static str> {
        unsafe {
            let mut item = null_mut();
            let status = SecKeychainFindGenericPassword(
                null(),
                s.len() as u32,
                s.as_ptr().cast(),
                a.len() as u32,
                a.as_ptr().cast(),
                null_mut(),
                null_mut(),
                &mut item,
            );
            if status == NOT_FOUND {
                return Ok(());
            }
            if status != 0 || item.is_null() {
                return Err(UNAVAILABLE);
            }
            let result = SecKeychainItemDelete(item);
            CFRelease(item);
            if result == 0 {
                Ok(())
            } else {
                Err(UNAVAILABLE)
            }
        }
    }
}
#[cfg(windows)]
mod platform {
    use super::*;
    use std::ptr::null_mut;
    use windows_sys::Win32::{Foundation::GetLastError, Security::Credentials::*};
    fn name(s: &str, a: &str) -> Vec<u16> {
        format!("{s}/{a}\0").encode_utf16().collect()
    }
    pub fn get(s: &str, a: &str) -> Result<Option<Zeroizing<String>>, &'static str> {
        unsafe {
            let mut p = null_mut();
            if CredReadW(name(s, a).as_ptr(), CRED_TYPE_GENERIC, 0, &mut p) == 0 {
                return if GetLastError() == 1168 {
                    Ok(None)
                } else {
                    Err(UNAVAILABLE)
                };
            }
            if p.is_null() {
                return Err(UNAVAILABLE);
            }
            let c = &*p;
            let result = if c.CredentialBlob.is_null()
                || c.CredentialBlobSize == 0
                || c.CredentialBlobSize > 4096
            {
                Err(UNAVAILABLE)
            } else {
                std::str::from_utf8(std::slice::from_raw_parts(
                    c.CredentialBlob,
                    c.CredentialBlobSize as usize,
                ))
                .map(|v| Some(Zeroizing::new(v.to_owned())))
                .map_err(|_| UNAVAILABLE)
            };
            CredFree(p.cast());
            result
        }
    }
    pub fn set(s: &str, a: &str, v: &str) -> Result<(), &'static str> {
        unsafe {
            let mut c: CREDENTIALW = std::mem::zeroed();
            let mut target = name(s, a);
            c.Type = CRED_TYPE_GENERIC;
            c.TargetName = target.as_mut_ptr();
            c.CredentialBlob = v.as_ptr() as *mut u8;
            c.CredentialBlobSize = v.len() as u32;
            c.Persist = CRED_PERSIST_LOCAL_MACHINE;
            if CredWriteW(&c, 0) != 0 {
                Ok(())
            } else {
                Err(UNAVAILABLE)
            }
        }
    }
    pub fn delete(s: &str, a: &str) -> Result<(), &'static str> {
        unsafe {
            if CredDeleteW(name(s, a).as_ptr(), CRED_TYPE_GENERIC, 0) != 0 || GetLastError() == 1168
            {
                Ok(())
            } else {
                Err(UNAVAILABLE)
            }
        }
    }
}
#[cfg(target_os = "linux")]
mod platform {
    use super::*;
    use std::{
        io::{Read, Write},
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    fn run(
        verb: &str,
        s: &str,
        a: &str,
        v: Option<&str>,
    ) -> Result<Option<Zeroizing<String>>, &'static str> {
        let bin = "/usr/bin/secret-tool";
        if !Path::new(bin).is_file() {
            return Err(UNAVAILABLE);
        }
        let mut cmd = Command::new(bin);
        cmd.env_clear();
        for name in ["DBUS_SESSION_BUS_ADDRESS", "XDG_RUNTIME_DIR", "LANG"] {
            if let Some(val) = std::env::var_os(name) {
                cmd.env(name, val);
            }
        }
        cmd.arg(verb);
        if verb == "store" {
            cmd.args(["--label", "WinkTerm desktop AI"]);
        }
        let mut child = cmd
            .args(["application", s, "account", a])
            .stdin(if v.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| UNAVAILABLE)?;
        if let Some(value) = v {
            if child
                .stdin
                .take()
                .ok_or(UNAVAILABLE)?
                .write_all(value.as_bytes())
                .is_err()
            {
                let _ = child.kill();
                let _ = child.wait();
                return Err(UNAVAILABLE);
            }
        }
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    if !status.success() {
                        return if verb == "lookup" && status.code() == Some(1) {
                            Ok(None)
                        } else {
                            Err(UNAVAILABLE)
                        };
                    }
                    let mut data = Zeroizing::new(Vec::new());
                    child
                        .stdout
                        .take()
                        .ok_or(UNAVAILABLE)?
                        .take(4098)
                        .read_to_end(&mut data)
                        .map_err(|_| UNAVAILABLE)?;
                    if verb != "lookup" {
                        return Ok(None);
                    }
                    if data.last() == Some(&b'\n') {
                        data.pop();
                    }
                    if data.is_empty() || data.len() > 4096 {
                        return Err(UNAVAILABLE);
                    }
                    return std::str::from_utf8(&data)
                        .map(|x| Some(Zeroizing::new(x.to_owned())))
                        .map_err(|_| UNAVAILABLE);
                }
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(25))
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(UNAVAILABLE);
                }
            }
        }
    }
    pub fn get(s: &str, a: &str) -> Result<Option<Zeroizing<String>>, &'static str> {
        run("lookup", s, a, None)
    }
    pub fn set(s: &str, a: &str, v: &str) -> Result<(), &'static str> {
        run("store", s, a, Some(v)).map(|_| ())
    }
    pub fn delete(s: &str, a: &str) -> Result<(), &'static str> {
        run("clear", s, a, None).map(|_| ())
    }
}
#[cfg(not(any(target_os = "macos", windows, target_os = "linux")))]
mod platform {
    use super::*;
    pub fn get(_: &str, _: &str) -> Result<Option<Zeroizing<String>>, &'static str> {
        Err(UNAVAILABLE)
    }
    pub fn set(_: &str, _: &str, _: &str) -> Result<(), &'static str> {
        Err(UNAVAILABLE)
    }
    pub fn delete(_: &str, _: &str) -> Result<(), &'static str> {
        Err(UNAVAILABLE)
    }
}
