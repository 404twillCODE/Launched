//! Database backups: a consistent copy of the library database in a folder of its own,
//! made once a day when automatic backups are on, or whenever the user asks.
//!
//! Copies are named `<prefix>-YYYYMMDD-HHMMSS.db` (local time). Only those count towards
//! "Backups to keep"; the `<prefix>-before-restore-…` copy made before a restore is never
//! removed automatically. A copy is written under a temporary name and renamed when complete,
//! so a half-written file is never mistaken for a backup.

use rusqlite::{Connection, OpenFlags};
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How many timestamped backups are kept when nothing else is chosen.
pub const DEFAULT_KEEP: usize = 7;
/// The range offered on the Settings page.
pub const MIN_KEEP: usize = 1;
pub const MAX_KEEP: usize = 30;
/// An automatic backup is made when the last one is at least this old (as in Launched 1, a
/// little under a day so a daily routine never drifts past a day).
pub const INTERVAL_SECS: i64 = 20 * 3600;

#[derive(Debug)]
pub enum BackupError {
    Io(std::io::Error),
    Sql(rusqlite::Error),
    /// The file is not a usable library database; the text says why.
    Invalid(String),
}

impl fmt::Display for BackupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BackupError::Io(e) => write!(f, "{e}"),
            BackupError::Sql(e) => write!(f, "{e}"),
            BackupError::Invalid(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for BackupError {}

impl From<std::io::Error> for BackupError {
    fn from(e: std::io::Error) -> Self {
        BackupError::Io(e)
    }
}

impl From<rusqlite::Error> for BackupError {
    fn from(e: rusqlite::Error) -> Self {
        BackupError::Sql(e)
    }
}

/// Whether an automatic backup is due. A last time in the future (the clock was moved back)
/// counts as due, so backups never stop for days.
pub fn due(enabled: bool, last: i64, now: i64) -> bool {
    enabled && (last <= 0 || last > now || now - last >= INTERVAL_SECS)
}

/// Keeps "Backups to keep" inside the range the Settings page offers.
pub fn clamp_keep(keep: i64) -> usize {
    keep.clamp(MIN_KEEP as i64, MAX_KEEP as i64) as usize
}

/// A local date and time, to the second, used in backup names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Stamp {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl Stamp {
    /// The current local time.
    #[cfg(windows)]
    pub fn now() -> Stamp {
        use windows_sys::Win32::System::SystemInformation::GetLocalTime;
        // SAFETY: SYSTEMTIME is plain data and GetLocalTime only fills it in.
        let t = unsafe {
            let mut t = std::mem::zeroed();
            GetLocalTime(&mut t);
            t
        };
        Stamp {
            year: t.wYear,
            month: t.wMonth as u8,
            day: t.wDay as u8,
            hour: t.wHour as u8,
            minute: t.wMinute as u8,
            second: t.wSecond as u8,
        }
    }

    fn compact(&self) -> String {
        format!(
            "{:04}{:02}{:02}-{:02}{:02}{:02}",
            self.year, self.month, self.day, self.hour, self.minute, self.second
        )
    }
}

/// One file in the backup folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupFile {
    pub name: String,
    pub path: PathBuf,
    pub bytes: u64,
    /// When it was made, read from its name.
    pub made: Stamp,
    /// A copy saved just before a restore (never removed automatically).
    pub before_restore: bool,
}

/// The backup folder of one database.
#[derive(Debug, Clone)]
pub struct Backups {
    dir: PathBuf,
    prefix: String,
}

/// Reads `YYYYMMDD-HHMMSS` plus an optional `-N` (same-second copies) into a sortable key.
fn parse_tail(tail: &str) -> Option<(Stamp, u32)> {
    let (date, rest) = tail.split_once('-')?;
    let (time, n) = match rest.split_once('-') {
        Some((t, n)) => (t, n.parse::<u32>().ok().filter(|n| *n >= 2)?),
        None => (rest, 1),
    };
    let digits = |s: &str, len| s.len() == len && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(date, 8) || !digits(time, 6) {
        return None;
    }
    let num = |s: &str| s.parse::<u16>().ok();
    let stamp = Stamp {
        year: num(&date[0..4])?,
        month: num(&date[4..6])? as u8,
        day: num(&date[6..8])? as u8,
        hour: num(&time[0..2])? as u8,
        minute: num(&time[2..4])? as u8,
        second: num(&time[4..6])? as u8,
    };
    Some((stamp, n))
}

impl Backups {
    /// `dir` is the backup folder (for example `<data>\backups`); `prefix` starts every name
    /// (for example `launched-v2`).
    pub fn new(dir: impl Into<PathBuf>, prefix: &str) -> Backups {
        Backups {
            dir: dir.into(),
            prefix: prefix.to_string(),
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Creates the folder if needed and returns it, for "Open backup folder".
    pub fn ensure_dir(&self) -> std::io::Result<&Path> {
        std::fs::create_dir_all(&self.dir)?;
        Ok(&self.dir)
    }

    /// What a file name says about a backup, if it is one of ours.
    fn classify(&self, name: &str) -> Option<(Stamp, u32, bool)> {
        let stem = name.strip_suffix(".db")?;
        let rest = stem.strip_prefix(&self.prefix)?.strip_prefix('-')?;
        if let Some(tail) = rest.strip_prefix("before-restore-") {
            let (s, n) = parse_tail(tail)?;
            return Some((s, n, true));
        }
        let (s, n) = parse_tail(rest)?;
        Some((s, n, false))
    }

    /// Every backup in the folder, newest first.
    pub fn list(&self) -> Vec<BackupFile> {
        let Ok(rd) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut out: Vec<(Stamp, u32, BackupFile)> = rd
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                let (made, n, before_restore) = self.classify(&name)?;
                Some((
                    made,
                    n,
                    BackupFile {
                        bytes: e.metadata().map(|m| m.len()).unwrap_or(0),
                        path: e.path(),
                        name,
                        made,
                        before_restore,
                    },
                ))
            })
            .collect();
        out.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)));
        out.into_iter().map(|(_, _, f)| f).collect()
    }

    /// A free name for a copy made at `at`.
    fn free_name(&self, kind: &str, at: Stamp) -> PathBuf {
        let base = format!("{}-{kind}{}", self.prefix, at.compact());
        let mut path = self.dir.join(format!("{base}.db"));
        let mut n = 2;
        while path.exists() {
            path = self.dir.join(format!("{base}-{n}.db"));
            n += 1;
        }
        path
    }

    /// Writes a consistent copy of an open database to `dest`, via a temporary file.
    fn copy_into(conn: &Connection, dest: &Path) -> Result<(), BackupError> {
        let part = dest.with_extension("db.part");
        if part.exists() {
            std::fs::remove_file(&part)?;
        }
        let target = part.to_string_lossy().into_owned();
        if let Err(e) = conn.execute("VACUUM INTO ?1", [&target]) {
            let _ = std::fs::remove_file(&part);
            return Err(e.into());
        }
        if let Err(e) = std::fs::rename(&part, dest) {
            let _ = std::fs::remove_file(&part);
            return Err(e.into());
        }
        Ok(())
    }

    /// Backs up the database file at `db` (it may be open elsewhere; the copy is consistent).
    /// Returns the new file.
    pub fn create(&self, db: &Path, at: Stamp) -> Result<PathBuf, BackupError> {
        if !db.is_file() {
            return Err(BackupError::Invalid(format!(
                "{} does not exist.",
                db.display()
            )));
        }
        let conn = Connection::open_with_flags(
            db,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.busy_timeout(Duration::from_secs(10))?;
        self.create_from(&conn, at)
    }

    /// Backs up through a connection the caller already has open.
    pub fn create_from(&self, conn: &Connection, at: Stamp) -> Result<PathBuf, BackupError> {
        self.ensure_dir()?;
        let dest = self.free_name("", at);
        Backups::copy_into(conn, &dest)?;
        Ok(dest)
    }

    /// "Back up now", and the daily backup: makes a copy, then removes the oldest timestamped
    /// copies beyond `keep`.
    pub fn run(&self, db: &Path, at: Stamp, keep: usize) -> Result<PathBuf, BackupError> {
        let made = self.create(db, at)?;
        self.prune(keep)?;
        Ok(made)
    }

    /// Removes the oldest timestamped backups so at most `keep` (at least one) remain.
    /// Copies made before a restore are left alone. Returns what was removed.
    pub fn prune(&self, keep: usize) -> std::io::Result<Vec<PathBuf>> {
        let keep = keep.max(MIN_KEEP);
        let mut removed = Vec::new();
        let timed: Vec<BackupFile> = self
            .list()
            .into_iter()
            .filter(|f| !f.before_restore)
            .collect();
        for old in timed.iter().skip(keep) {
            std::fs::remove_file(&old.path)?;
            removed.push(old.path.clone());
        }
        Ok(removed)
    }

    /// Checks that `file` is a sound SQLite database with these tables and a schema version
    /// no newer than `max_version`.
    pub fn validate(file: &Path, tables: &[&str], max_version: i64) -> Result<(), BackupError> {
        let conn = Connection::open_with_flags(
            file,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|e| BackupError::Invalid(format!("That file cannot be opened: {e}")))?;
        let check: String = conn
            .query_row("PRAGMA quick_check", [], |r| r.get(0))
            .map_err(|_| BackupError::Invalid("That file is not a library backup.".into()))?;
        if check != "ok" {
            return Err(BackupError::Invalid("That backup is damaged.".into()));
        }
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version > max_version {
            return Err(BackupError::Invalid(
                "That backup was made by a newer Launched.".into(),
            ));
        }
        for t in tables {
            let found: i64 = conn.query_row(
                "SELECT count(*) FROM sqlite_master WHERE type='table' AND name=?1",
                [t],
                |r| r.get(0),
            )?;
            if found == 0 {
                return Err(BackupError::Invalid(
                    "That file is not a library backup.".into(),
                ));
            }
        }
        Ok(())
    }

    /// Replaces the contents of the open database `conn` with `backup`, after checking the
    /// backup and saving the current state as a `before-restore` copy. The connection stays
    /// open and usable; the caller reloads whatever it shows. Returns the safety copy.
    pub fn restore(
        &self,
        conn: &mut Connection,
        backup: &Path,
        tables: &[&str],
        max_version: i64,
        at: Stamp,
    ) -> Result<PathBuf, BackupError> {
        Backups::validate(backup, tables, max_version)?;
        self.ensure_dir()?;
        let safety = self.free_name("before-restore-", at);
        Backups::copy_into(conn, &safety)?;
        conn.restore(
            rusqlite::MAIN_DB,
            backup,
            None::<fn(rusqlite::backup::Progress)>,
        )?;
        Ok(safety)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(day: u8, hour: u8, second: u8) -> Stamp {
        Stamp {
            year: 2026,
            month: 12,
            day,
            hour,
            minute: 0,
            second,
        }
    }

    fn library(path: &Path, title: &str) -> Connection {
        let c = Connection::open(path).unwrap();
        c.execute_batch(
            "CREATE TABLE IF NOT EXISTS games (id INTEGER PRIMARY KEY, title TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             PRAGMA user_version = 5;",
        )
        .unwrap();
        c.execute("INSERT INTO games(title) VALUES(?1)", [title])
            .unwrap();
        c
    }

    fn titles(c: &Connection) -> Vec<String> {
        let mut st = c.prepare("SELECT title FROM games ORDER BY id").unwrap();
        st.query_map([], |r| r.get(0))
            .unwrap()
            .map(|r| r.unwrap())
            .collect()
    }

    #[test]
    fn due_once_a_day() {
        let now = 1_800_000_000;
        assert!(!due(false, 0, now));
        assert!(due(true, 0, now));
        assert!(!due(true, now - 3600, now));
        assert!(due(true, now - INTERVAL_SECS, now));
        // clock moved back
        assert!(due(true, now + 86_400, now));
    }

    #[test]
    fn keep_is_clamped() {
        assert_eq!(clamp_keep(0), 1);
        assert_eq!(clamp_keep(-5), 1);
        assert_eq!(clamp_keep(7), 7);
        assert_eq!(clamp_keep(99), 30);
    }

    #[test]
    fn backup_is_a_usable_copy() {
        let t = tempfile::tempdir().unwrap();
        let db = t.path().join("launched-v2.db");
        let live = library(&db, "Alpha");
        let b = Backups::new(t.path().join("backups"), "launched-v2");
        let made = b.run(&db, at(13, 9, 0), 7).unwrap();
        assert_eq!(
            made.file_name().unwrap().to_string_lossy(),
            "launched-v2-20261213-090000.db"
        );
        Backups::validate(&made, &["games", "meta"], 5).unwrap();
        assert_eq!(titles(&Connection::open(&made).unwrap()), ["Alpha"]);
        // no temporary file is left behind
        let names: Vec<_> = std::fs::read_dir(b.dir())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["launched-v2-20261213-090000.db"]);
        drop(live);
    }

    #[test]
    fn same_second_backups_do_not_collide_and_sort_newest_first() {
        let t = tempfile::tempdir().unwrap();
        let db = t.path().join("lib.db");
        let _live = library(&db, "Alpha");
        let b = Backups::new(t.path().join("b"), "launched-v2");
        let first = b.create(&db, at(13, 9, 0)).unwrap();
        let second = b.create(&db, at(13, 9, 0)).unwrap();
        let third = b.create(&db, at(13, 9, 1)).unwrap();
        assert_ne!(first, second);
        let order: Vec<PathBuf> = b.list().into_iter().map(|f| f.path).collect();
        assert_eq!(order, [third, second, first]);
    }

    #[test]
    fn prune_keeps_the_newest_and_leaves_other_files() {
        let t = tempfile::tempdir().unwrap();
        let db = t.path().join("lib.db");
        let _live = library(&db, "Alpha");
        let b = Backups::new(t.path().join("b"), "launched-v2");
        for d in 1..=6 {
            b.create(&db, at(d, 8, 0)).unwrap();
        }
        // things that are not ours, or not timestamped copies, stay
        std::fs::write(b.dir().join("notes.txt"), "x").unwrap();
        std::fs::write(b.dir().join("launched-v2-old.db"), "x").unwrap();
        std::fs::write(b.dir().join("library-20261201-080000.db"), "x").unwrap();
        std::fs::write(
            b.dir()
                .join("launched-v2-before-restore-20261101-080000.db"),
            "x",
        )
        .unwrap();
        let removed = b.prune(3).unwrap();
        assert_eq!(removed.len(), 3);
        let left: Vec<String> = b
            .list()
            .into_iter()
            .filter(|f| !f.before_restore)
            .map(|f| f.name)
            .collect();
        assert_eq!(
            left,
            [
                "launched-v2-20261206-080000.db",
                "launched-v2-20261205-080000.db",
                "launched-v2-20261204-080000.db"
            ]
        );
        for other in [
            "notes.txt",
            "launched-v2-old.db",
            "library-20261201-080000.db",
            "launched-v2-before-restore-20261101-080000.db",
        ] {
            assert!(b.dir().join(other).exists(), "{other}");
        }
        // keep 0 still keeps one
        b.prune(0).unwrap();
        assert_eq!(b.list().iter().filter(|f| !f.before_restore).count(), 1);
    }

    #[test]
    fn missing_folder_lists_nothing_and_missing_db_is_an_error() {
        let t = tempfile::tempdir().unwrap();
        let b = Backups::new(t.path().join("none"), "launched-v2");
        assert!(b.list().is_empty());
        assert!(b.prune(3).unwrap().is_empty());
        assert!(b.create(&t.path().join("nope.db"), at(1, 1, 1)).is_err());
        assert!(!b.dir().exists());
        assert_eq!(b.ensure_dir().unwrap(), b.dir());
        assert!(b.dir().is_dir());
    }

    #[test]
    fn validate_refuses_junk_newer_and_foreign_files() {
        let t = tempfile::tempdir().unwrap();
        let junk = t.path().join("junk.db");
        std::fs::write(&junk, "not a database at all, just text").unwrap();
        assert!(Backups::validate(&junk, &["games"], 5).is_err());

        let newer = t.path().join("newer.db");
        library(&newer, "A")
            .execute_batch("PRAGMA user_version = 9")
            .unwrap();
        assert!(Backups::validate(&newer, &["games"], 5).is_err());

        let foreign = t.path().join("foreign.db");
        Connection::open(&foreign)
            .unwrap()
            .execute_batch("CREATE TABLE x(y)")
            .unwrap();
        assert!(Backups::validate(&foreign, &["games"], 5).is_err());
    }

    #[test]
    fn restore_replaces_contents_and_keeps_a_safety_copy() {
        let t = tempfile::tempdir().unwrap();
        let db = t.path().join("lib.db");
        let mut live = library(&db, "Alpha");
        let b = Backups::new(t.path().join("b"), "launched-v2");
        let old = b.create_from(&live, at(10, 8, 0)).unwrap();
        live.execute("INSERT INTO games(title) VALUES('Beta')", [])
            .unwrap();
        assert_eq!(titles(&live), ["Alpha", "Beta"]);

        let safety = b
            .restore(&mut live, &old, &["games", "meta"], 5, at(13, 9, 0))
            .unwrap();
        assert_eq!(titles(&live), ["Alpha"]);
        assert_eq!(
            titles(&Connection::open(&safety).unwrap()),
            ["Alpha", "Beta"]
        );
        // the safety copy is never pruned
        b.prune(1).unwrap();
        assert!(safety.exists());
        assert!(b.list().iter().any(|f| f.before_restore));
        // a bad backup changes nothing
        let junk = t.path().join("junk.db");
        std::fs::write(&junk, "junk").unwrap();
        assert!(b
            .restore(&mut live, &junk, &["games"], 5, at(13, 9, 1))
            .is_err());
        assert_eq!(titles(&live), ["Alpha"]);
    }

    #[test]
    fn local_time_looks_sane() {
        let s = Stamp::now();
        assert!(s.year >= 2024 && (1..=12).contains(&s.month) && (1..=31).contains(&s.day));
    }
}
