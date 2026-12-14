//! Amazon Games: the launcher's local SQLite install database (opened read-only).

use crate::model::*;
use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};

pub fn db_path() -> Option<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA").map(PathBuf::from)?;
    Some(
        base.join("Amazon Games")
            .join("Data")
            .join("Games")
            .join("Sql")
            .join("GameInstallInfo.sqlite"),
    )
}

pub fn detect() -> Vec<Discovered> {
    db_path().map(|p| detect_in(&p)).unwrap_or_default()
}

pub fn detect_in(db: &Path) -> Vec<Discovered> {
    let mut out = Vec::new();
    let Ok(conn) = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY) else {
        return out;
    };
    let Ok(mut st) =
        conn.prepare("SELECT Id, ProductTitle, InstallDirectory, Installed FROM DbSet")
    else {
        tracing::warn!("Amazon Games database has an unexpected schema");
        return out;
    };
    let rows = st.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, i64>(3).unwrap_or(0),
        ))
    });
    let Ok(rows) = rows else { return out };
    for (id, title, dir, installed) in rows.flatten() {
        let dir = PathBuf::from(dir);
        if installed == 0 || !dir.is_dir() {
            continue;
        }
        let mut d = Discovered::new(
            Platform::Amazon,
            title,
            Launch::Uri(format!("amazon-games://play/{id}")),
            "amazon-db",
        );
        d.external_id = Some(id);
        d.install_dir = Some(dir);
        out.push(d);
    }
    out
}
