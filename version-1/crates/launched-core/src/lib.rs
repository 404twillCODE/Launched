//! Launched core: game model, database, detection, scanning, launching,
//! process tracking and metadata. UI-free so it can be tested headlessly.

pub mod classify;
pub mod config;
pub mod db;
pub mod detect;
pub mod exeicon;
pub mod launch;
pub mod launcher_cache;
pub mod logo;
pub mod metadata;
pub mod model;
pub mod paths;
pub mod playtime;
pub mod process;
pub mod scan;
pub mod util;
pub mod vdf;
pub mod watch;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("database: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, Error>;

impl From<String> for Error {
    fn from(s: String) -> Self {
        Error::Other(s)
    }
}

#[cfg(test)]
pub mod testutil {
    /// Temp dirs for tests live under the build directory, because the system temp folder
    /// is (deliberately) on the classifier's blocked-path list.
    pub fn tmp() -> std::io::Result<tempfile::TempDir> {
        let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("target")
            .join("test-tmp");
        std::fs::create_dir_all(&base)?;
        tempfile::Builder::new().prefix("t").tempdir_in(base)
    }
}
