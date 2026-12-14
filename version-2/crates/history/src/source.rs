//! Shared file helpers: bounded reads, file times and read-only snapshots of SQLite caches.

use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadError {
    /// The launcher's files are not on this PC (not installed, or never signed in).
    NotFound,
    /// The files exist but hold no history yet.
    NoData,
    /// The files exist but could not be read or understood.
    Unreadable(String),
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ReadError::NotFound => f.write_str("not found on this PC"),
            ReadError::NoData => f.write_str("no history saved yet"),
            ReadError::Unreadable(why) => write!(f, "could not be read: {why}"),
        }
    }
}

impl std::error::Error for ReadError {}

pub fn read_bytes(path: &Path, limit: u64) -> Result<Vec<u8>, ReadError> {
    let meta = std::fs::metadata(path).map_err(|_| ReadError::NotFound)?;
    if !meta.is_file() {
        return Err(ReadError::NotFound);
    }
    if meta.len() > limit {
        return Err(ReadError::Unreadable(format!(
            "{} is larger than {} MB",
            name(path),
            limit / (1024 * 1024)
        )));
    }
    std::fs::read(path).map_err(|e| ReadError::Unreadable(format!("{}: {e}", name(path))))
}

pub fn read_text(path: &Path, limit: u64) -> Result<String, ReadError> {
    let bytes = read_bytes(path, limit)?;
    let text = String::from_utf8_lossy(&bytes);
    Ok(text.strip_prefix('\u{feff}').unwrap_or(&text).to_string())
}

pub fn read_json(path: &Path, limit: u64) -> Result<Value, ReadError> {
    let bytes = read_bytes(path, limit)?;
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&bytes);
    serde_json::from_slice(bytes).map_err(|e| ReadError::Unreadable(format!("{}: {e}", name(path))))
}

fn name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Last-modified time in Unix seconds, or 0.
pub fn file_time(path: &Path) -> i64 {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// A private copy of a launcher's SQLite file (with its `-wal` journal), opened read-only.
///
/// The launcher may hold its database open; reading a copy never takes its locks and never
/// writes beside the original. The copy is deleted when this value is dropped.
pub struct Snapshot {
    dir: PathBuf,
    conn: Option<Connection>,
}

static SNAPSHOT_SEQ: AtomicU64 = AtomicU64::new(0);

impl Snapshot {
    pub fn open(path: &Path, limit: u64) -> Result<Snapshot, ReadError> {
        let meta = std::fs::metadata(path).map_err(|_| ReadError::NotFound)?;
        if !meta.is_file() {
            return Err(ReadError::NotFound);
        }
        if meta.len() > limit {
            return Err(ReadError::Unreadable(format!(
                "{} is too large",
                name(path)
            )));
        }
        let dir = std::env::temp_dir().join(format!(
            "launched-history-{}-{}",
            std::process::id(),
            SNAPSHOT_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).map_err(|e| ReadError::Unreadable(e.to_string()))?;
        let mut snap = Snapshot { dir, conn: None };
        let copy = snap.dir.join("copy.db");
        std::fs::copy(path, &copy).map_err(|e| ReadError::Unreadable(format!("copy: {e}")))?;
        let mut wal = path.as_os_str().to_owned();
        wal.push("-wal");
        let wal = PathBuf::from(wal);
        if wal.is_file() {
            // Best effort: without the journal the copy simply shows older data.
            let _ = std::fs::copy(&wal, snap.dir.join("copy.db-wal"));
        }
        let conn = Connection::open_with_flags(
            &copy,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|e| ReadError::Unreadable(e.to_string()))?;
        // Writable only so SQLite can fold the copied journal in; nothing is changed.
        conn.execute_batch("PRAGMA query_only = ON;")
            .map_err(|e| ReadError::Unreadable(e.to_string()))?;
        snap.conn = Some(conn);
        Ok(snap)
    }

    pub fn conn(&self) -> &Connection {
        self.conn.as_ref().expect("snapshot is open")
    }

    pub fn has_table(&self, table: &str) -> bool {
        self.conn()
            .query_row(
                "SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1 COLLATE NOCASE",
                [table],
                |_| Ok(()),
            )
            .is_ok()
    }

    /// Column names of a table, lowercased.
    pub fn columns(&self, table: &str) -> Vec<String> {
        let Ok(mut stmt) = self.conn().prepare(&format!(
            "PRAGMA table_info(\"{}\")",
            table.replace('"', "")
        )) else {
            return Vec::new();
        };
        stmt.query_map([], |r| r.get::<_, String>(1))
            .map(|rows| rows.flatten().map(|c| c.to_ascii_lowercase()).collect())
            .unwrap_or_default()
    }
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        drop(self.conn.take());
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// A non-negative integer from a JSON number or numeric string.
pub fn json_int(v: &Value) -> Option<i64> {
    v.as_i64()
        .or_else(|| v.as_u64().and_then(|n| i64::try_from(n).ok()))
        .or_else(|| v.as_str()?.trim().parse().ok())
        .filter(|n| *n >= 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_reads_a_copy_and_cleans_up() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("live.db");
        let c = Connection::open(&path).unwrap();
        c.execute_batch(
            "PRAGMA journal_mode=WAL; CREATE TABLE T(a INTEGER); INSERT INTO T VALUES(7);",
        )
        .unwrap();
        // keep the writer open so the row lives only in the -wal file
        let dir;
        {
            let snap = Snapshot::open(&path, 1 << 20).unwrap();
            dir = snap.dir.clone();
            let n: i64 = snap
                .conn()
                .query_row("SELECT a FROM T", [], |r| r.get(0))
                .unwrap();
            assert_eq!(n, 7);
            assert!(snap.has_table("t"));
            assert_eq!(snap.columns("T"), vec!["a".to_string()]);
            assert!(snap.conn().execute("INSERT INTO T VALUES(1)", []).is_err());
        }
        assert!(!dir.exists());
        drop(c);
        assert_eq!(
            Snapshot::open(&temp.path().join("missing.db"), 1 << 20).err(),
            Some(ReadError::NotFound)
        );
    }
}
