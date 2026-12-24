//! Administrator-selected independent-shell working directory.
//! This is not a sandbox or a directory confinement mechanism.
use std::{ffi::OsString, path::{Path, PathBuf}};

pub(crate) struct LocalExecutionPolicy {
    cwd: PathBuf,
    resolved: PathBuf,
}

impl LocalExecutionPolicy {
    pub(crate) fn from_env() -> anyhow::Result<Option<Self>> {
        Self::parse(std::env::var_os("WINKTERM_AI_LOCAL_EXEC_CWD"))
            .map_err(anyhow::Error::msg)
    }

    fn parse(value: Option<OsString>) -> Result<Option<Self>, &'static str> {
        let Some(value) = value else { return Ok(None); };
        #[cfg(not(any(unix, windows)))]
        { let _ = value; return Err("Independent local execution is unsupported"); }
        #[cfg(any(unix, windows))]
        {
            let cwd = PathBuf::from(value);
            Self::check_path(&cwd)?;
            let resolved = Self::resolve(&cwd)?;
            Ok(Some(Self { cwd, resolved }))
        }
    }

    fn check_path(path: &Path) -> Result<(), &'static str> {
        let text = path.to_str().ok_or("Invalid independent local execution directory")?;
        if !path.is_absolute() || text.is_empty() || text.len() > 4096 ||
            text.chars().any(|c| c.is_control() ||
                matches!(c, '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' |
                    '\u{2066}'..='\u{2069}' | '\u{200e}' | '\u{200f}')) {
            return Err("Invalid independent local execution directory");
        }
        #[cfg(windows)]
        {
            use std::path::{Component, Prefix};
            if !matches!(path.components().next(), Some(Component::Prefix(p))
                if matches!(p.kind(), Prefix::Disk(_))) {
                return Err("Independent local execution requires an absolute drive path");
            }
        }
        Ok(())
    }

    fn resolve(path: &Path) -> Result<PathBuf, &'static str> {
        let resolved = std::fs::canonicalize(path)
            .map_err(|_| "Independent local execution directory unavailable")?;
        if !std::fs::metadata(&resolved).map_err(|_| "Independent local execution directory unavailable")?.is_dir() {
            return Err("Independent local execution directory is not a directory");
        }
        Ok(resolved)
    }

    /// Recheck the configured path before displaying/consuming a notice.
    /// Canonical path equality detects redirected links, not inode replacement
    /// at the same path. It cannot eliminate the race before process creation.
    pub(crate) fn validated_cwd(&self) -> Result<&Path, &'static str> {
        if Self::resolve(&self.cwd)? != self.resolved {
            return Err("Independent local execution directory changed");
        }
        Ok(&self.cwd)
    }

    pub(crate) fn display_cwd(&self) -> Result<String, &'static str> {
        self.validated_cwd()?.to_str().map(str::to_owned)
            .ok_or("Invalid independent local execution directory")
    }
}

#[cfg(all(test, any(unix, windows)))]
mod tests {
    use super::*;

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!("winkterm-local-policy-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
    }

    #[test]
    fn disabled_by_default_and_rejects_invalid_paths() {
        assert!(LocalExecutionPolicy::parse(None).unwrap().is_none());
        for value in ["", ".", "relative/path", "relative\u{202e}path"] {
            assert!(LocalExecutionPolicy::parse(Some(value.into())).is_err());
        }
        let fixture = Fixture::new();
        let file = fixture.0.join("file");
        std::fs::write(&file, b"fixture").unwrap();
        assert!(LocalExecutionPolicy::parse(Some(file.into_os_string())).is_err());
        assert!(LocalExecutionPolicy::parse(Some(fixture.0.join("missing").into_os_string())).is_err());
        #[cfg(windows)]
        assert!(LocalExecutionPolicy::parse(Some(r"\\server\share".into())).is_err());
    }

    #[test]
    fn checks_existing_directory_and_detects_removal() {
        let fixture = Fixture::new();
        let cwd = fixture.0.join("cwd");
        std::fs::create_dir(&cwd).unwrap();
        let policy = LocalExecutionPolicy::parse(Some(cwd.clone().into_os_string())).unwrap().unwrap();
        assert_eq!(policy.validated_cwd().unwrap(), cwd.as_path());
        assert_eq!(policy.display_cwd().unwrap(), cwd.to_str().unwrap());
        std::fs::remove_dir(&cwd).unwrap();
        assert!(policy.validated_cwd().is_err());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_redirected_symlink() {
        let fixture = Fixture::new();
        let first = fixture.0.join("first");
        let second = fixture.0.join("second");
        let link = fixture.0.join("link");
        std::fs::create_dir(&first).unwrap();
        std::fs::create_dir(&second).unwrap();
        std::os::unix::fs::symlink(&first, &link).unwrap();
        let policy = LocalExecutionPolicy::parse(Some(link.clone().into_os_string())).unwrap().unwrap();
        assert!(policy.validated_cwd().is_ok());
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&second, &link).unwrap();
        assert!(policy.validated_cwd().is_err());
    }
}
