//! Locations for the database, art cache, logs and backups. Portable mode
//! keeps everything beside the executable.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct AppPaths {
    pub root: PathBuf,
    pub db: PathBuf,
    pub art: PathBuf,
    pub user_art: PathBuf,
    pub logs: PathBuf,
    pub backups: PathBuf,
    pub portable: bool,
}

impl AppPaths {
    pub fn at(root: &Path, portable: bool) -> AppPaths {
        AppPaths {
            root: root.to_path_buf(),
            db: root.join("library.db"),
            art: root.join("art"),
            user_art: root.join("user_art"),
            logs: root.join("logs"),
            backups: root.join("backups"),
            portable,
        }
    }

    /// Explicit override, portable data, then the per-user library.
    pub fn resolve() -> AppPaths {
        if let Some(p) = std::env::var_os("LAUNCHED_DATA") {
            return AppPaths::at(Path::new(&p), false);
        }
        if let Ok(exe) = std::env::current_exe() {
            if let Some(dir) = exe.parent() {
                if dir.join("portable.flag").exists() || dir.join("data").is_dir() {
                    return AppPaths::at(&dir.join("data"), true);
                }
            }
        }
        let root = directories::ProjectDirs::from("", "", "Launched")
            .map(|d| d.data_dir().to_path_buf())
            .unwrap_or_else(|| std::env::temp_dir().join("Launched"));
        // Existing databases contain absolute artwork paths. Never move a live library.
        if !root.join("library.db").is_file() {
            if let Some(old) = directories::ProjectDirs::from("", "", "Stowaway") {
                if old.data_dir().join("library.db").is_file() {
                    return AppPaths::at(old.data_dir(), false);
                }
            }
        }
        AppPaths::at(&root, false)
    }

    pub fn ensure(&self) -> std::io::Result<()> {
        for d in [
            &self.root,
            &self.art,
            &self.user_art,
            &self.logs,
            &self.backups,
        ] {
            std::fs::create_dir_all(d)?;
        }
        Ok(())
    }
}
