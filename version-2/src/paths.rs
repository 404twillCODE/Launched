//! Where Launched 2 keeps its own data, and where it looks for the Launched 1 library.
//!
//! Launched 2 never writes inside the Launched 1 data folder. Its own folder is separate
//! (and uses different file names) so an installed Launched 1 can never mistake it for its own.

use std::path::{Path, PathBuf};

/// Overrides the Launched 2 data folder (database, thumbnails, WebView profile).
pub const HOME_ENV: &str = "LAUNCHED2_HOME";
/// Overrides the folder that holds the Launched 1 `library.db` to import from.
/// Point it at an empty or missing folder to start with no library.
pub const V1_ENV: &str = "LAUNCHED2_V1_DATA";

#[derive(Debug, Clone)]
pub struct Paths {
    pub root: PathBuf,
    pub db: PathBuf,
    pub thumbs: PathBuf,
    pub webview: PathBuf,
    /// Scratch folder for the read-only snapshot taken during import.
    pub import: PathBuf,
    /// Folder that should contain the Launched 1 `library.db`, if one was found.
    pub v1_dir: Option<PathBuf>,
}

impl Paths {
    pub fn at(root: &Path, v1_dir: Option<PathBuf>) -> Paths {
        Paths {
            root: root.to_path_buf(),
            db: root.join("launched-v2.db"),
            thumbs: root.join("cache").join("thumbs"),
            webview: root.join("webview"),
            import: root.join("import"),
            v1_dir,
        }
    }

    pub fn resolve() -> Paths {
        let root = match std::env::var_os(HOME_ENV) {
            Some(p) if !p.is_empty() => PathBuf::from(p),
            _ => std::env::var_os("LOCALAPPDATA")
                .map(PathBuf::from)
                .unwrap_or_else(std::env::temp_dir)
                .join("Launched")
                .join("v2"),
        };
        let v1_dir = match std::env::var_os(V1_ENV) {
            Some(p) => Some(PathBuf::from(p)),
            None => default_v1_dir(),
        };
        Paths::at(&root, v1_dir)
    }

    pub fn ensure(&self) -> std::io::Result<()> {
        for dir in [&self.root, &self.thumbs, &self.webview, &self.import] {
            std::fs::create_dir_all(dir)?;
        }
        Ok(())
    }

    /// The Launched 1 database file, if it exists.
    pub fn v1_db(&self) -> Option<PathBuf> {
        self.v1_dir
            .as_ref()
            .map(|d| d.join("library.db"))
            .filter(|p| p.is_file())
    }
}

/// True only for a full path on a local drive letter (`C:\…`). Network shares, device
/// paths and any other kind of prefix are refused wherever Launched opens or starts a file.
pub fn is_drive_path(p: &Path) -> bool {
    use std::path::{Component, Prefix};
    let s = p.as_os_str().to_string_lossy();
    if s.contains('\0') || s.len() > 32_000 {
        return false;
    }
    match p.components().next() {
        Some(Component::Prefix(prefix)) => {
            matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)) && p.is_absolute()
        }
        _ => false,
    }
}

/// Launched 1 used `%APPDATA%\Launched\data` for new installs and kept older
/// libraries in `%APPDATA%\Stowaway\data`. Prefer whichever actually has a library.
fn default_v1_dir() -> Option<PathBuf> {
    let appdata = PathBuf::from(std::env::var_os("APPDATA")?);
    let candidates = [
        appdata.join("Launched").join("data"),
        appdata.join("Stowaway").join("data"),
    ];
    candidates
        .iter()
        .find(|d| d.join("library.db").is_file())
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_local_drive_paths_are_accepted() {
        for ok in ["C:\\Games\\a.exe", "d:/x/y", "\\\\?\\C:\\Games\\a.exe"] {
            assert!(is_drive_path(Path::new(ok)), "{ok}");
        }
        for bad in [
            "\\\\server\\share\\a.exe",
            "//server/share/a.exe",
            "\\\\?\\UNC\\server\\share\\a.exe",
            "\\\\.\\PhysicalDrive0",
            "\\\\?\\Volume{0000}\\a.exe",
            "C:relative.exe",
            "\\Games\\a.exe",
            "Games\\a.exe",
            "",
        ] {
            assert!(!is_drive_path(Path::new(bad)), "{bad}");
        }
    }
}
