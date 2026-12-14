//! Where an updated copy came from: installed or portable, and where its Launched 1
//! library is. Launched 1 decides its data folder in this order, and after an update
//! from Launched 1 the same rules must find the same library:
//!
//! 1. `LAUNCHED_DATA` (also `STOWAWAY_DATA` from releases before 0.1.27). The Launched 1
//!    helper sets this when it starts Launched 2 for the first time.
//! 2. Portable: a `portable.flag` file or a `data` folder beside the executable means
//!    `<exe folder>\data`.
//! 3. `%APPDATA%\Launched\data`, or `%APPDATA%\Stowaway\data` when only that one holds a
//!    library.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

pub const DATA_ENV: &str = "LAUNCHED_DATA";
pub const LEGACY_DATA_ENV: &str = "STOWAWAY_DATA";
pub const PORTABLE_FLAG: &str = "portable.flag";
/// The Launched 1 library file inside its data folder.
pub const V1_LIBRARY: &str = "library.db";

/// The running copy of Launched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Install {
    pub exe: PathBuf,
    pub dir: PathBuf,
    /// Data is kept beside the executable.
    pub portable: bool,
}

impl Install {
    pub fn current() -> Result<Install, String> {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        Ok(Install::at(&exe))
    }

    pub fn at(exe: &Path) -> Install {
        let dir = exe.parent().map(Path::to_path_buf).unwrap_or_default();
        Install {
            portable: is_portable(&dir),
            exe: exe.to_path_buf(),
            dir,
        }
    }

    /// Whether this copy can replace its own executable (false in a folder the user cannot
    /// write to, such as an all-users install in Program Files). Offer the installer then.
    pub fn can_self_update(&self) -> bool {
        let probe = self
            .dir
            .join(format!(".launched-write-test-{}", std::process::id()));
        let ok = std::fs::File::options()
            .write(true)
            .create_new(true)
            .open(&probe)
            .is_ok();
        let _ = std::fs::remove_file(&probe);
        ok
    }
}

/// The portable rule Launched 1 uses.
pub fn is_portable(exe_dir: &Path) -> bool {
    exe_dir.join(PORTABLE_FLAG).exists() || exe_dir.join("data").is_dir()
}

/// Which rule found the Launched 1 data folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum V1Source {
    /// `LAUNCHED_DATA` or `STOWAWAY_DATA`.
    Override,
    Portable,
    Launched,
    Stowaway,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct V1Data {
    pub root: PathBuf,
    pub source: V1Source,
}

impl V1Data {
    pub fn library(&self) -> PathBuf {
        self.root.join(V1_LIBRARY)
    }

    pub fn has_library(&self) -> bool {
        self.library().is_file()
    }
}

/// The Launched 1 data folder for the running copy, found exactly as Launched 1 does.
pub fn v1_data() -> Option<V1Data> {
    let exe = std::env::current_exe().ok();
    v1_data_with(
        |k| std::env::var_os(k),
        exe.as_deref().and_then(Path::parent),
    )
}

/// [`v1_data`] with the environment and executable folder given.
pub fn v1_data_with(
    var: impl Fn(&str) -> Option<OsString>,
    exe_dir: Option<&Path>,
) -> Option<V1Data> {
    let set = |k: &str| var(k).filter(|v| !v.is_empty());
    if let Some(p) = set(DATA_ENV).or_else(|| set(LEGACY_DATA_ENV)) {
        return Some(V1Data {
            root: PathBuf::from(p),
            source: V1Source::Override,
        });
    }
    if let Some(dir) = exe_dir.filter(|d| is_portable(d)) {
        return Some(V1Data {
            root: dir.join("data"),
            source: V1Source::Portable,
        });
    }
    let appdata = PathBuf::from(set("APPDATA")?);
    let launched = appdata.join("Launched").join("data");
    let stowaway = appdata.join("Stowaway").join("data");
    if !launched.join(V1_LIBRARY).is_file() && stowaway.join(V1_LIBRARY).is_file() {
        return Some(V1Data {
            root: stowaway,
            source: V1Source::Stowaway,
        });
    }
    Some(V1Data {
        root: launched,
        source: V1Source::Launched,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::fs;

    fn env(pairs: &[(&str, &Path)]) -> impl Fn(&str) -> Option<OsString> {
        let map: HashMap<String, OsString> = pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.as_os_str().to_owned()))
            .collect();
        move |k| map.get(k).cloned()
    }

    #[test]
    fn follows_the_launched_1_order() {
        let dir = tempfile::tempdir().unwrap();
        let appdata = dir.path().join("Roaming");
        let exe_dir = dir.path().join("Programs");
        fs::create_dir_all(&exe_dir).unwrap();
        let over = dir.path().join("override");

        let v = v1_data_with(env(&[("APPDATA", &appdata)]), Some(&exe_dir)).unwrap();
        assert_eq!(v.source, V1Source::Launched);
        assert_eq!(v.root, appdata.join("Launched").join("data"));
        assert!(!v.has_library());

        let old = appdata.join("Stowaway").join("data");
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join(V1_LIBRARY), b"db").unwrap();
        let v = v1_data_with(env(&[("APPDATA", &appdata)]), Some(&exe_dir)).unwrap();
        assert_eq!((v.source, v.has_library()), (V1Source::Stowaway, true));

        let new = appdata.join("Launched").join("data");
        fs::create_dir_all(&new).unwrap();
        fs::write(new.join(V1_LIBRARY), b"db").unwrap();
        let v = v1_data_with(env(&[("APPDATA", &appdata)]), Some(&exe_dir)).unwrap();
        assert_eq!(v.source, V1Source::Launched);

        fs::write(exe_dir.join(PORTABLE_FLAG), b"").unwrap();
        let v = v1_data_with(env(&[("APPDATA", &appdata)]), Some(&exe_dir)).unwrap();
        assert_eq!(v.source, V1Source::Portable);
        assert_eq!(v.root, exe_dir.join("data"));
        assert!(Install::at(&exe_dir.join("launched.exe")).portable);

        let v = v1_data_with(
            env(&[("APPDATA", &appdata), (LEGACY_DATA_ENV, &over)]),
            Some(&exe_dir),
        )
        .unwrap();
        assert_eq!((v.source, v.root), (V1Source::Override, over.clone()));
        let other = dir.path().join("other");
        let v = v1_data_with(env(&[(LEGACY_DATA_ENV, &over), (DATA_ENV, &other)]), None).unwrap();
        assert_eq!(v.root, other);
        assert!(v1_data_with(env(&[(DATA_ENV, Path::new(""))]), None).is_none());
    }

    #[test]
    fn a_data_folder_alone_means_portable() {
        let dir = tempfile::tempdir().unwrap();
        assert!(!Install::at(&dir.path().join("launched.exe")).portable);
        fs::create_dir(dir.path().join("data")).unwrap();
        let install = Install::at(&dir.path().join("launched.exe"));
        assert!(install.portable);
        assert!(install.can_self_update());
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}
