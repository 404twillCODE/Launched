//! Everything a detector reads from the machine besides file contents: known folders,
//! drives and the registry. Tests build an `Env` that points into a temporary folder.

use crate::sys::{self, Registry};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone)]
pub struct Env {
    /// `%ProgramData%`
    pub program_data: Option<PathBuf>,
    /// `%LOCALAPPDATA%`
    pub local_app_data: Option<PathBuf>,
    /// `%APPDATA%`
    pub app_data: Option<PathBuf>,
    /// `%USERPROFILE%`
    pub user_profile: Option<PathBuf>,
    /// `%PUBLIC%`
    pub public: Option<PathBuf>,
    /// Drive roots that drive-based discovery may look at.
    pub drives: Vec<PathBuf>,
    pub registry: Arc<dyn Registry>,
}

impl std::fmt::Debug for Env {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Env")
            .field("program_data", &self.program_data)
            .field("local_app_data", &self.local_app_data)
            .field("app_data", &self.app_data)
            .field("user_profile", &self.user_profile)
            .field("public", &self.public)
            .field("drives", &self.drives)
            .finish_non_exhaustive()
    }
}

fn var(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

impl Env {
    /// The real machine: environment folders, every local fixed or removable drive and the live registry.
    pub fn system() -> Env {
        Env {
            program_data: var("PROGRAMDATA").or_else(|| Some(PathBuf::from("C:\\ProgramData"))),
            local_app_data: var("LOCALAPPDATA"),
            app_data: var("APPDATA"),
            user_profile: var("USERPROFILE"),
            public: var("PUBLIC"),
            drives: sys::local_drives(),
            registry: Arc::new(sys::WinRegistry),
        }
    }

    /// An environment with no folders, no drives and the given registry (for tests).
    pub fn empty(registry: Arc<dyn Registry>) -> Env {
        Env {
            program_data: None,
            local_app_data: None,
            app_data: None,
            user_profile: None,
            public: None,
            drives: Vec::new(),
            registry,
        }
    }
}
