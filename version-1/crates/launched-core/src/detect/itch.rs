//! itch.io app: butler.db (`caves` joined with `games`). Opened read-only; any schema
//! mismatch simply yields no results.

use crate::model::*;
use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};

pub fn db_path() -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA").map(PathBuf::from)?;
    Some(base.join("itch").join("db").join("butler.db"))
}

pub fn detect() -> Vec<Discovered> {
    db_path().map(|p| detect_in(&p)).unwrap_or_default()
}

pub fn detect_in(db: &Path) -> Vec<Discovered> {
    let mut out = Vec::new();
    let Ok(conn) = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY) else {
        return out;
    };
    let sql = "SELECT c.id, g.title, c.verdict, c.installed_size FROM caves c JOIN games g ON g.id = c.game_id";
    let Ok(mut st) = conn.prepare(sql) else {
        tracing::warn!("itch database has an unexpected schema");
        return out;
    };
    let Ok(rows) = st.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<String>>(2)?,
            r.get::<_, Option<i64>>(3)?,
        ))
    }) else {
        return out;
    };
    for (id, title, verdict, size) in rows.flatten() {
        let Some(v) = verdict.and_then(|v| serde_json::from_str::<serde_json::Value>(&v).ok())
        else {
            continue;
        };
        let base = v
            .get("basePath")
            .and_then(|b| b.as_str())
            .map(PathBuf::from);
        let Some(base) = base.filter(|b| b.is_dir()) else {
            continue;
        };
        let candidate = v
            .get("candidates")
            .and_then(|c| c.as_array())
            .and_then(|a| {
                a.iter()
                    .filter_map(|c| c.get("path").and_then(|p| p.as_str()))
                    .find(|p| p.to_lowercase().ends_with(".exe"))
            })
            .map(|p| base.join(p.replace('/', "\\")))
            .filter(|p| p.is_file())
            .or_else(|| crate::classify::classify_dir(&base).and_then(|v| v.exe));
        let Some(exe) = candidate else { continue };
        let mut d = Discovered::new(Platform::Itch, title, Launch::Exe(exe.clone()), "itch-db");
        d.external_id = Some(id);
        d.exe = Some(exe);
        d.install_dir = Some(base);
        d.size_bytes = size.filter(|s| *s > 0).map(|s| s as u64);
        out.push(d);
    }
    out
}
