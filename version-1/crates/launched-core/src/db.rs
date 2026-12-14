//! SQLite persistence. One `Db` per thread; WAL mode makes concurrent
//! readers/writers across threads safe.

use crate::model::*;
use crate::{Error, Result};
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const SCHEMA_VERSION: i64 = 2;

const SCHEMA_V1: &str = r#"
CREATE TABLE games (
    id INTEGER PRIMARY KEY,
    key TEXT NOT NULL UNIQUE,
    title TEXT NOT NULL,
    user_title TEXT,
    favorite INTEGER NOT NULL DEFAULT 0,
    hidden INTEGER NOT NULL DEFAULT 0,
    description TEXT,
    developer TEXT,
    publisher TEXT,
    release_date TEXT,
    genres TEXT NOT NULL DEFAULT '',
    metadata_source TEXT,
    meta_checked_at INTEGER,
    local_playtime_secs INTEGER NOT NULL DEFAULT 0,
    imported_playtime_secs INTEGER NOT NULL DEFAULT 0,
    last_played INTEGER,
    added_at INTEGER NOT NULL,
    cover_path TEXT, background_path TEXT, logo_path TEXT,
    user_cover TEXT, user_background TEXT, user_logo TEXT
);
CREATE TABLE installs (
    id INTEGER PRIMARY KEY,
    game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
    platform TEXT NOT NULL,
    external_id TEXT,
    install_dir TEXT,
    dir_key TEXT,
    exe TEXT,
    launch_kind TEXT NOT NULL,
    launch_target TEXT NOT NULL,
    launch_args TEXT NOT NULL DEFAULT '',
    working_dir TEXT,
    size_bytes INTEGER,
    installed_at INTEGER,
    confidence REAL NOT NULL DEFAULT 1.0,
    source TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL DEFAULT 'confirmed',
    available INTEGER NOT NULL DEFAULT 1,
    unavailable_reason TEXT,
    is_default INTEGER NOT NULL DEFAULT 0,
    steam_appid INTEGER,
    first_seen INTEGER NOT NULL,
    last_seen INTEGER NOT NULL
);
CREATE INDEX installs_game ON installs(game_id);
CREATE INDEX installs_ext ON installs(platform, external_id);
CREATE INDEX installs_dir ON installs(dir_key);
CREATE TABLE tags (game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE, tag TEXT NOT NULL, PRIMARY KEY(game_id, tag));
CREATE TABLE collections (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE);
CREATE TABLE collection_games (
    collection_id INTEGER NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
    PRIMARY KEY(collection_id, game_id)
);
CREATE TABLE sessions (
    id INTEGER PRIMARY KEY,
    game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
    install_id INTEGER,
    started_at INTEGER NOT NULL,
    ended_at INTEGER NOT NULL,
    secs INTEGER NOT NULL
);
CREATE INDEX sessions_time ON sessions(started_at);
CREATE TABLE scans (
    id INTEGER PRIMARY KEY,
    kind TEXT NOT NULL,
    started_at INTEGER NOT NULL,
    finished_at INTEGER,
    status TEXT NOT NULL,
    found INTEGER NOT NULL DEFAULT 0,
    new_found INTEGER NOT NULL DEFAULT 0,
    scope TEXT NOT NULL DEFAULT ''
);
CREATE TABLE exclusions (path TEXT PRIMARY KEY);
CREATE TABLE scan_roots (path TEXT PRIMARY KEY);
CREATE TABLE scan_cache (
    path TEXT PRIMARY KEY,
    mtime INTEGER NOT NULL,
    score REAL NOT NULL,
    payload TEXT NOT NULL DEFAULT ''
);
CREATE TABLE meta_cache (key TEXT PRIMARY KEY, body TEXT NOT NULL, fetched_at INTEGER NOT NULL);
CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
"#;

pub struct Db {
    conn: Connection,
    pub path: Option<PathBuf>,
}

fn p2s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

pub fn dir_key(p: &Path) -> String {
    p2s(p)
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

fn opt_path(s: Option<String>) -> Option<PathBuf> {
    s.filter(|s| !s.is_empty()).map(PathBuf::from)
}

/// Tags and local cover art that a detector supplied alongside a discovery.
fn apply_extras(tx: &rusqlite::Transaction, game_id: i64, d: &Discovered) -> Result<()> {
    // A ROM that merely shares a title with a launcher game must not retag or re-cover it.
    let other_platform: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM installs WHERE game_id=?1 AND platform NOT IN ('emulator'))",
        params![game_id],
        |r| r.get(0),
    )?;
    if other_platform {
        return Ok(());
    }
    for t in d.tags.iter().map(|t| t.trim()).filter(|t| !t.is_empty()) {
        tx.execute(
            "INSERT OR IGNORE INTO tags(game_id, tag) VALUES (?1, ?2)",
            params![game_id, t],
        )?;
    }
    if let Some(c) = &d.cover {
        tx.execute(
            "UPDATE games SET user_cover=?1 WHERE id=?2 AND (user_cover IS NULL OR user_cover='')",
            params![p2s(c), game_id],
        )?;
    }
    Ok(())
}

impl Db {
    /// Opens (creating/migrating) the database. If the file is corrupt it is
    /// moved aside to `<name>.corrupt-<ts>` and a fresh database is created.
    pub fn open(path: &Path) -> Result<Db> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        match Self::try_open(path) {
            Ok(db) => Ok(db),
            Err(e) => {
                // Only a genuinely damaged file is set aside. Locks, I/O errors and a database
                // written by a newer version are reported instead, so no data is ever discarded.
                let corrupt = match &e {
                    Error::Db(rusqlite::Error::SqliteFailure(f, _)) => matches!(
                        f.code,
                        rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase
                    ),
                    Error::Other(m) => m.starts_with("integrity check failed"),
                    _ => false,
                };
                if !corrupt {
                    return Err(e);
                }
                tracing::error!("database is corrupt ({e}); quarantining and recreating");
                let ts = now_ts();
                let aside = path.with_extension(format!("corrupt-{ts}"));
                std::fs::rename(path, &aside)?;
                for ext in ["db-wal", "db-shm"] {
                    let _ = std::fs::rename(
                        path.with_extension(ext),
                        path.with_extension(format!("corrupt-{ts}-{ext}")),
                    );
                }
                Self::try_open(path)
            }
        }
    }

    fn try_open(path: &Path) -> Result<Db> {
        let conn = Connection::open(path)?;
        let mut db = Db {
            conn,
            path: Some(path.to_path_buf()),
        };
        db.configure()?;
        let ok: String = db.conn.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
        if ok != "ok" {
            return Err(Error::Other(format!("integrity check failed: {ok}")));
        }
        db.migrate()?;
        Ok(db)
    }

    pub fn open_memory() -> Result<Db> {
        let conn = Connection::open_in_memory()?;
        let mut db = Db { conn, path: None };
        db.configure()?;
        db.migrate()?;
        Ok(db)
    }

    fn configure(&mut self) -> Result<()> {
        self.conn.busy_timeout(std::time::Duration::from_secs(10))?;
        self.conn.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON; PRAGMA temp_store=MEMORY;",
        )?;
        Ok(())
    }

    fn migrate(&mut self) -> Result<()> {
        let v: i64 = self
            .conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if v > SCHEMA_VERSION {
            return Err(Error::Other(format!(
                "database schema {v} is newer than this build supports ({SCHEMA_VERSION})"
            )));
        }
        if v < 1 {
            // Back up before touching an existing populated database.
            let tx = self.conn.transaction()?;
            tx.execute_batch(SCHEMA_V1)?;
            tx.execute_batch("PRAGMA user_version = 1")?;
            tx.commit()?;
        }
        if v < 2 {
            let tx = self.conn.transaction()?;
            tx.execute_batch("CREATE TABLE launcher_playtime (
                game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
                platform TEXT NOT NULL, seconds INTEGER NOT NULL CHECK(seconds>=0),
                observed_at INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY(game_id,platform));
                INSERT INTO launcher_playtime(game_id,platform,seconds,observed_at)
                SELECT g.id, COALESCE((SELECT platform FROM installs i WHERE i.game_id=g.id ORDER BY CASE WHEN platform='steam' THEN 0 ELSE 1 END,id LIMIT 1),'standalone'), imported_playtime_secs,0
                FROM games g WHERE imported_playtime_secs>0;
                PRAGMA user_version=2;")?;
            tx.commit()?;
        }
        Ok(())
    }

    pub fn conn(&self) -> &Connection {
        &self.conn
    }

    pub fn import_playtime(
        &self,
        game: i64,
        platform: Platform,
        seconds: i64,
        observed_at: i64,
    ) -> Result<()> {
        if seconds < 0 {
            return Err(Error::Other("Playtime cannot be negative".into()));
        }
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("INSERT INTO launcher_playtime(game_id,platform,seconds,observed_at) VALUES(?1,?2,?3,?4)
            ON CONFLICT(game_id,platform) DO UPDATE SET seconds=MAX(seconds,excluded.seconds),observed_at=MAX(observed_at,excluded.observed_at)",
            params![game,platform.as_str(),seconds,observed_at.max(0)])?;
        // Provider totals can overlap across platforms; show each source instead
        // of blindly adding them to the historical overall total.
        tx.execute(
            "UPDATE games SET imported_playtime_secs=MAX(imported_playtime_secs,?1) WHERE id=?2",
            params![seconds, game],
        )?;
        tx.commit()?;
        Ok(())
    }

    // ---------------------------------------------------------------- upsert

    /// Inserts or merges a discovery. Returns `(game_id, install_id, is_new_install)`.
    pub fn upsert_discovered(&mut self, d: &Discovered) -> Result<(i64, i64, bool)> {
        let now = now_ts();
        let tx = self.conn.transaction()?;
        let clean_dir: Option<PathBuf> = d
            .install_dir
            .as_deref()
            .map(|p| PathBuf::from(p2s(p).replace('/', "\\").trim_end_matches('\\').to_string()));
        let dkey = clean_dir.as_deref().map(dir_key);
        let exe_s = d.exe.as_deref().map(p2s);

        // 1. same platform id  2. same directory  3. same exe
        let mut existing: Option<(i64, i64, String, String, f32)> = None;
        #[allow(clippy::type_complexity)]
        let q = |sql: &str,
                 a: &[&dyn rusqlite::ToSql]|
         -> rusqlite::Result<Option<(i64, i64, String, String, f32)>> {
            tx.query_row(sql, a, |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })
            .optional()
        };
        let base = "SELECT id, game_id, platform, status, confidence FROM installs";
        if let Some(ext) = &d.external_id {
            existing = q(
                &format!("{base} WHERE platform=?1 AND external_id=?2"),
                &[&d.platform.as_str(), ext],
            )?;
        }
        if existing.is_none() {
            if let Some(k) = &dkey {
                existing = q(&format!("{base} WHERE dir_key=?1"), &[k])?;
            }
        }
        if existing.is_none() {
            // Entries with their own id (emulator ROMs share one emulator exe) never match by exe.
            if let (Some(e), None) = (&exe_s, &d.external_id) {
                existing = q(&format!("{base} WHERE lower(exe)=lower(?1)"), &[e])?;
            }
        }

        let status_for_new = if d.confidence >= CONFIRM_THRESHOLD {
            InstallStatus::Confirmed
        } else {
            InstallStatus::Review
        };

        if let Some((install_id, game_id, old_platform, old_status, old_conf)) = existing {
            let old_platform = Platform::from_str(&old_platform);
            let generic = |p: Platform| matches!(p, Platform::Standalone | Platform::Manual);
            // A specific platform detection replaces a generic one.
            let upgrade = generic(old_platform) && !generic(d.platform);
            let mut status = InstallStatus::from_str(&old_status);
            if status == InstallStatus::Review && d.confidence >= CONFIRM_THRESHOLD {
                status = InstallStatus::Confirmed;
            }
            let conf = d.confidence.max(old_conf);
            if upgrade {
                tx.execute(
                    "UPDATE installs SET platform=?1, external_id=COALESCE(?2, external_id), launch_kind=?3, launch_target=?4,
                        steam_appid=COALESCE(?5, steam_appid) WHERE id=?6",
                    params![d.platform.as_str(), d.external_id, d.launch.kind(), d.launch.target(), d.steam_appid, install_id],
                )?;
            }
            tx.execute(
                "UPDATE installs SET
                    install_dir=COALESCE(?1, install_dir), dir_key=COALESCE(?2, dir_key),
                    exe=COALESCE(?3, exe), size_bytes=COALESCE(?4, size_bytes),
                    installed_at=COALESCE(installed_at, ?5), confidence=?6, status=?7,
                    available=1, unavailable_reason=NULL, last_seen=?8,
                    steam_appid=COALESCE(steam_appid, ?9)
                 WHERE id=?10",
                params![
                    clean_dir.as_deref().map(p2s),
                    dkey,
                    exe_s,
                    d.size_bytes.map(|s| s as i64),
                    d.installed_at,
                    conf,
                    status.as_str(),
                    now,
                    d.steam_appid,
                    install_id
                ],
            )?;
            if let Some(secs) = d.imported_playtime_secs {
                tx.execute("INSERT INTO launcher_playtime(game_id,platform,seconds,observed_at) VALUES(?1,?2,?3,?4)
                    ON CONFLICT(game_id,platform) DO UPDATE SET seconds=MAX(seconds,excluded.seconds),observed_at=MAX(observed_at,excluded.observed_at)",
                    params![game_id,d.platform.as_str(),secs.max(0),now])?;
                tx.execute(
                    "UPDATE games SET imported_playtime_secs=MAX(imported_playtime_secs, ?1) WHERE id=?2",
                    params![secs, game_id],
                )?;
            }
            if let Some(lp) = d.last_played {
                tx.execute(
                    "UPDATE games SET last_played=MAX(COALESCE(last_played,0), ?1) WHERE id=?2",
                    params![lp, game_id],
                )?;
            }
            apply_extras(&tx, game_id, d)?;
            tx.commit()?;
            return Ok((game_id, install_id, false));
        }

        // New install: find or create the game by normalised title.
        let key = normalize_title(&d.title);
        let key = if key.is_empty() {
            d.title.to_lowercase()
        } else {
            key
        };
        // A drive scan stumbling on the files of a game a launcher already lists is not a new game.
        if d.source == "deep-scan" && d.platform == Platform::Standalone {
            let dup: Option<(i64, i64)> = tx
                .query_row(
                    "SELECT g.id, i.id FROM games g JOIN installs i ON i.game_id=g.id
                     WHERE g.key=?1 AND i.platform NOT IN ('standalone','manual') AND i.status<>'rejected' LIMIT 1",
                    params![key],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            if let Some((g, i)) = dup {
                tx.commit()?;
                return Ok((g, i, false));
            }
        }
        let game_id: i64 = match tx
            .query_row("SELECT id FROM games WHERE key=?1", params![key], |r| {
                r.get(0)
            })
            .optional()?
        {
            Some(id) => id,
            None => {
                tx.execute(
                    "INSERT INTO games (key, title, added_at, developer, imported_playtime_secs, last_played)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![
                        key, d.title.trim(), now, d.developer,
                        d.imported_playtime_secs.unwrap_or(0), d.last_played
                    ],
                )?;
                tx.last_insert_rowid()
            }
        };
        if d.imported_playtime_secs.is_some() || d.last_played.is_some() {
            if let Some(secs) = d.imported_playtime_secs {
                tx.execute("INSERT INTO launcher_playtime(game_id,platform,seconds,observed_at) VALUES(?1,?2,?3,?4)
                    ON CONFLICT(game_id,platform) DO UPDATE SET seconds=MAX(seconds,excluded.seconds),observed_at=MAX(observed_at,excluded.observed_at)",
                    params![game_id,d.platform.as_str(),secs.max(0),now])?;
            }
            tx.execute(
                "UPDATE games SET imported_playtime_secs=MAX(imported_playtime_secs, ?1),
                    last_played=MAX(COALESCE(last_played,0), COALESCE(?2,0)) WHERE id=?3",
                params![
                    d.imported_playtime_secs.unwrap_or(0),
                    d.last_played,
                    game_id
                ],
            )?;
            tx.execute(
                "UPDATE games SET last_played=NULL WHERE id=?1 AND last_played=0",
                params![game_id],
            )?;
        }
        let has_default: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM installs WHERE game_id=?1 AND is_default=1)",
            params![game_id],
            |r| r.get(0),
        )?;
        tx.execute(
            "INSERT INTO installs (game_id, platform, external_id, install_dir, dir_key, exe, launch_kind, launch_target,
                size_bytes, installed_at, confidence, source, status, available, is_default, steam_appid, first_seen, last_seen, launch_args)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,1,?14,?15,?16,?16,?17)",
            params![
                game_id, d.platform.as_str(), d.external_id, clean_dir.as_deref().map(p2s), dkey, exe_s,
                d.launch.kind(), d.launch.target(), d.size_bytes.map(|s| s as i64), d.installed_at,
                d.confidence, d.source, status_for_new.as_str(), !has_default, d.steam_appid, now, d.args
            ],
        )?;
        let install_id = tx.last_insert_rowid();
        apply_extras(&tx, game_id, d)?;
        tx.commit()?;
        Ok((game_id, install_id, true))
    }

    // ---------------------------------------------------------------- queries

    pub fn load_games(&self) -> Result<Vec<Game>> {
        let mut games: Vec<Game> = Vec::new();
        {
            let mut st = self.conn.prepare(
                "SELECT id,title,user_title,favorite,hidden,description,developer,publisher,release_date,genres,
                        metadata_source,local_playtime_secs,imported_playtime_secs,last_played,added_at,
                        cover_path,background_path,logo_path,user_cover,user_background,user_logo FROM games",
            )?;
            let rows = st.query_map([], |r| {
                let genres: String = r.get(9)?;
                Ok(Game {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    user_title: r.get(2)?,
                    favorite: r.get(3)?,
                    hidden: r.get(4)?,
                    description: r.get(5)?,
                    developer: r.get(6)?,
                    publisher: r.get(7)?,
                    release_date: r.get(8)?,
                    genres: genres
                        .split('|')
                        .filter(|s| !s.is_empty())
                        .map(String::from)
                        .collect(),
                    metadata_source: r.get(10)?,
                    local_playtime_secs: r.get(11)?,
                    imported_playtime_secs: r.get(12)?,
                    last_played: r.get(13)?,
                    added_at: r.get(14)?,
                    cover_path: opt_path(r.get(15)?),
                    background_path: opt_path(r.get(16)?),
                    logo_path: opt_path(r.get(17)?),
                    user_cover: opt_path(r.get(18)?),
                    user_background: opt_path(r.get(19)?),
                    user_logo: opt_path(r.get(20)?),
                    ..Default::default()
                })
            })?;
            for g in rows {
                games.push(g?);
            }
        }
        let index: HashMap<i64, usize> = games.iter().enumerate().map(|(i, g)| (g.id, i)).collect();

        let mut st = self.conn.prepare(
            "SELECT id,game_id,platform,external_id,install_dir,exe,launch_kind,launch_target,launch_args,working_dir,
                    size_bytes,installed_at,confidence,source,status,available,is_default,steam_appid FROM installs
             ORDER BY is_default DESC, id",
        )?;
        let rows = st.query_map([], |r| {
            let kind: String = r.get(6)?;
            let target: String = r.get(7)?;
            Ok(Install {
                id: r.get(0)?,
                game_id: r.get(1)?,
                platform: Platform::from_str(&r.get::<_, String>(2)?),
                external_id: r.get(3)?,
                install_dir: opt_path(r.get(4)?),
                exe: opt_path(r.get(5)?),
                launch: Launch::from_parts(&kind, &target),
                launch_args: r.get(8)?,
                working_dir: opt_path(r.get(9)?),
                size_bytes: r.get::<_, Option<i64>>(10)?.map(|v| v as u64),
                installed_at: r.get(11)?,
                confidence: r.get::<_, f64>(12)? as f32,
                source: r.get(13)?,
                status: InstallStatus::from_str(&r.get::<_, String>(14)?),
                available: r.get(15)?,
                is_default: r.get(16)?,
                steam_appid: r.get::<_, Option<i64>>(17)?.map(|v| v as u32),
            })
        })?;
        for i in rows {
            let i = i?;
            if let Some(&ix) = index.get(&i.game_id) {
                games[ix].installs.push(i);
            }
        }
        let mut st = self.conn.prepare(
            "SELECT game_id,platform,seconds,observed_at FROM launcher_playtime ORDER BY platform",
        )?;
        for row in st.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                LauncherPlaytime {
                    platform: Platform::from_str(&r.get::<_, String>(1)?),
                    seconds: r.get(2)?,
                    observed_at: r.get(3)?,
                },
            ))
        })? {
            let (id, played) = row?;
            if let Some(&ix) = index.get(&id) {
                games[ix].launcher_playtime.push(played);
            }
        }
        let mut st = self
            .conn
            .prepare("SELECT game_id, tag FROM tags ORDER BY tag")?;
        for row in st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
            let (g, t) = row?;
            if let Some(&ix) = index.get(&g) {
                games[ix].tags.push(t);
            }
        }
        let mut st = self
            .conn
            .prepare("SELECT game_id, collection_id FROM collection_games")?;
        for row in st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))? {
            let (g, c) = row?;
            if let Some(&ix) = index.get(&g) {
                games[ix].collections.push(c);
            }
        }
        // Games that only have rejected installs and no user interest are not shown by the UI;
        // keep them here so rejection persists.
        Ok(games)
    }

    // ---------------------------------------------------------------- edits

    pub fn set_favorite(&self, game: i64, v: bool) -> Result<()> {
        self.conn
            .execute("UPDATE games SET favorite=?1 WHERE id=?2", params![v, game])?;
        Ok(())
    }
    pub fn set_hidden(&self, game: i64, v: bool) -> Result<()> {
        self.conn
            .execute("UPDATE games SET hidden=?1 WHERE id=?2", params![v, game])?;
        Ok(())
    }
    pub fn rename(&self, game: i64, title: Option<&str>) -> Result<()> {
        let t = title.map(str::trim).filter(|t| !t.is_empty());
        self.conn.execute(
            "UPDATE games SET user_title=?1 WHERE id=?2",
            params![t, game],
        )?;
        Ok(())
    }
    /// Removes the library entry only. Never touches files on disk.
    /// One-time clean-up of entries made by older, cruder drive-scan rules: junk locations are
    /// rejected, and generic folder names ("Content", "Builds", "Windows-v0.7") become the
    /// real game name, merging builds of the same game. Returns how many entries changed.
    pub fn repair_standalone(&mut self) -> Result<usize> {
        self.conn.execute(
            "CREATE TABLE IF NOT EXISTS app_flags(name TEXT PRIMARY KEY)",
            [],
        )?;
        let done: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM app_flags WHERE name='repair_standalone_v1')",
            [],
            |r| r.get(0),
        )?;
        if done {
            return Ok(0);
        }
        let rows: Vec<(i64, i64, String, Option<String>, String, String)> = {
            let mut st = self.conn.prepare(
                "SELECT i.id, i.game_id, i.install_dir, i.exe, g.title, g.key FROM installs i
                 JOIN games g ON g.id=i.game_id
                 WHERE i.platform='standalone' AND i.source IN ('deep-scan','known-folder')
                   AND i.status<>'rejected' AND i.install_dir IS NOT NULL AND g.user_title IS NULL",
            )?;
            let v = st
                .query_map([], |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                })?
                .flatten()
                .collect();
            v
        };
        let mut changed = 0;
        for (install, game, dir, exe, title, _key) in rows {
            let dir_path = PathBuf::from(&dir);
            let exe_name = exe
                .as_deref()
                .and_then(|e| {
                    Path::new(e)
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                })
                .unwrap_or_default();
            let junk = crate::classify::is_blocked_path(&dir_path)
                || dir_path.file_name().is_none()
                || crate::classify::is_negative_exe(&exe_name.to_lowercase());
            if junk {
                self.conn.execute(
                    "UPDATE installs SET status='rejected' WHERE id=?1",
                    params![install],
                )?;
                changed += 1;
                continue;
            }
            // only retitle entries whose title was just the (generic) folder name
            let folder_title = crate::classify::pretty_title(
                &dir_path
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default(),
            );
            if normalize_title(&folder_title) != normalize_title(&title) {
                continue;
            }
            let new_title = crate::classify::title_from_path(&dir_path, &exe_name);
            let new_key = normalize_title(&new_title);
            if new_key.is_empty() || new_key == normalize_title(&title) {
                continue;
            }
            let target: Option<(i64, bool)> = self
                .conn
                .query_row(
                    "SELECT g.id, EXISTS(SELECT 1 FROM installs i WHERE i.game_id=g.id
                        AND i.platform NOT IN ('standalone','manual') AND i.status<>'rejected')
                     FROM games g WHERE g.key=?1",
                    params![new_key],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            match target {
                Some((_, true)) => {
                    // the launcher already lists this game: drop the duplicate copy
                    self.conn.execute(
                        "UPDATE installs SET status='rejected' WHERE id=?1",
                        params![install],
                    )?;
                }
                Some((t, false)) => {
                    self.conn.execute(
                        "UPDATE installs SET game_id=?1, is_default=0 WHERE id=?2",
                        params![t, install],
                    )?;
                    self.merge_leftovers(game, t)?;
                }
                None => {
                    let only: bool = self.conn.query_row(
                        "SELECT (SELECT COUNT(*) FROM installs WHERE game_id=?1)=1",
                        params![game],
                        |r| r.get(0),
                    )?;
                    if only {
                        self.conn.execute(
                            "UPDATE games SET key=?1, title=?2 WHERE id=?3",
                            params![new_key, new_title, game],
                        )?;
                    } else {
                        self.conn.execute(
                            "INSERT INTO games (key, title, added_at) VALUES (?1, ?2, ?3)",
                            params![new_key, new_title, now_ts()],
                        )?;
                        let t = self.conn.last_insert_rowid();
                        self.conn.execute(
                            "UPDATE installs SET game_id=?1, is_default=1 WHERE id=?2",
                            params![t, install],
                        )?;
                        self.merge_leftovers(game, t)?;
                    }
                }
            }
            changed += 1;
        }
        self.conn.execute(
            "INSERT OR IGNORE INTO app_flags(name) VALUES('repair_standalone_v1')",
            [],
        )?;
        Ok(changed)
    }

    /// One-time: queue every game that has no cover for another artwork search, now that the
    /// search tries demos' full games, near title matches and the program's own icon.
    pub fn recheck_missing_art(&mut self) -> Result<usize> {
        self.conn.execute(
            "CREATE TABLE IF NOT EXISTS app_flags(name TEXT PRIMARY KEY)",
            [],
        )?;
        let done: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM app_flags WHERE name='recheck_art_v1')",
            [],
            |r| r.get(0),
        )?;
        if done {
            return Ok(0);
        }
        let n = self.conn.execute(
            "UPDATE games SET meta_checked_at=NULL WHERE cover_path IS NULL OR cover_path=''",
            [],
        )?;
        self.conn.execute(
            "INSERT OR IGNORE INTO app_flags(name) VALUES('recheck_art_v1')",
            [],
        )?;
        Ok(n)
    }

    /// After installs moved out of `from`, carry its play history across and remove it if empty.
    fn merge_leftovers(&mut self, from: i64, to: i64) -> Result<()> {
        let empty: bool = self.conn.query_row(
            "SELECT NOT EXISTS(SELECT 1 FROM installs WHERE game_id=?1)",
            params![from],
            |r| r.get(0),
        )?;
        if !empty {
            return Ok(());
        }
        for sql in [
            "UPDATE OR IGNORE sessions SET game_id=?2 WHERE game_id=?1",
            "UPDATE OR IGNORE tags SET game_id=?2 WHERE game_id=?1",
            "UPDATE OR IGNORE collection_games SET game_id=?2 WHERE game_id=?1",
            "UPDATE OR IGNORE launcher_playtime SET game_id=?2 WHERE game_id=?1",
            "UPDATE games SET
                local_playtime_secs = local_playtime_secs + (SELECT local_playtime_secs FROM games WHERE id=?1),
                last_played = MAX(COALESCE(last_played,0), COALESCE((SELECT last_played FROM games WHERE id=?1),0))
             WHERE id=?2",
            "UPDATE games SET last_played=NULL WHERE id=?2 AND last_played=0 AND ?1=?1",
            "DELETE FROM games WHERE id=?1 AND ?2=?2",
        ] {
            self.conn.execute(sql, params![from, to])?;
        }
        Ok(())
    }

    pub fn remove_game(&self, game: i64) -> Result<()> {
        // Keep a tombstone key so automatic rescans do not resurrect manually removed entries:
        // we mark every install rejected and hide the game instead of deleting when it is
        // platform-detected. Fully manual games are deleted.
        let manual_only: bool = self.conn.query_row(
            "SELECT NOT EXISTS(SELECT 1 FROM installs WHERE game_id=?1 AND platform<>'manual')",
            params![game],
            |r| r.get(0),
        )?;
        if manual_only {
            self.conn
                .execute("DELETE FROM games WHERE id=?1", params![game])?;
        } else {
            self.conn.execute(
                "UPDATE installs SET status='rejected' WHERE game_id=?1",
                params![game],
            )?;
        }
        Ok(())
    }
    pub fn restore_game(&self, game: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE installs SET status='confirmed' WHERE game_id=?1 AND status='rejected'",
            params![game],
        )?;
        Ok(())
    }
    pub fn set_install_status(&self, install: i64, status: InstallStatus) -> Result<()> {
        self.conn.execute(
            "UPDATE installs SET status=?1 WHERE id=?2",
            params![status.as_str(), install],
        )?;
        Ok(())
    }
    pub fn set_default_install(&self, game: i64, install: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE installs SET is_default=(id=?1) WHERE game_id=?2",
            params![install, game],
        )?;
        Ok(())
    }
    pub fn set_launch_options(
        &self,
        install: i64,
        args: &str,
        working_dir: Option<&Path>,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE installs SET launch_args=?1, working_dir=?2 WHERE id=?3",
            params![args, working_dir.map(p2s), install],
        )?;
        Ok(())
    }
    pub fn set_user_art(&self, game: i64, slot: ArtSlot, path: Option<&Path>) -> Result<()> {
        let col = match slot {
            ArtSlot::Cover => "user_cover",
            ArtSlot::Background => "user_background",
            ArtSlot::Logo => "user_logo",
        };
        self.conn.execute(
            &format!("UPDATE games SET {col}=?1 WHERE id=?2"),
            params![path.map(p2s), game],
        )?;
        Ok(())
    }
    pub fn set_provider_art(&self, game: i64, slot: ArtSlot, path: &Path) -> Result<()> {
        let col = match slot {
            ArtSlot::Cover => "cover_path",
            ArtSlot::Background => "background_path",
            ArtSlot::Logo => "logo_path",
        };
        self.conn.execute(
            &format!("UPDATE games SET {col}=?1 WHERE id=?2"),
            params![p2s(path), game],
        )?;
        Ok(())
    }
    pub fn set_metadata(&self, game: i64, m: &MetadataUpdate) -> Result<()> {
        self.conn.execute(
            "UPDATE games SET
                description=COALESCE(?1, description), developer=COALESCE(?2, developer),
                publisher=COALESCE(?3, publisher), release_date=COALESCE(?4, release_date),
                genres=CASE WHEN ?5='' THEN genres ELSE ?5 END, metadata_source=COALESCE(?6, metadata_source),
                meta_checked_at=?7 WHERE id=?8",
            params![
                m.description, m.developer, m.publisher, m.release_date, m.genres.join("|"), m.source, now_ts(), game
            ],
        )?;
        Ok(())
    }
    /// Current provider art paths `(cover, background, logo)` for a game.
    pub fn game_art(
        &self,
        game: i64,
    ) -> Result<(Option<PathBuf>, Option<PathBuf>, Option<PathBuf>)> {
        Ok(self.conn.query_row(
            "SELECT cover_path, background_path, logo_path FROM games WHERE id=?1",
            params![game],
            |r| {
                Ok((
                    opt_path(r.get(0)?),
                    opt_path(r.get(1)?),
                    opt_path(r.get(2)?),
                ))
            },
        )?)
    }

    pub fn mark_meta_checked(&self, game: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE games SET meta_checked_at=?1 WHERE id=?2",
            params![now_ts(), game],
        )?;
        Ok(())
    }
    /// Games whose metadata has never been fetched (or whose last attempt is older than `older_than`).
    pub fn games_needing_metadata(
        &self,
        older_than: i64,
    ) -> Result<Vec<(i64, String, Option<u32>)>> {
        let mut st = self.conn.prepare(
            "SELECT g.id, g.title, (SELECT steam_appid FROM installs i WHERE i.game_id=g.id AND steam_appid IS NOT NULL LIMIT 1)
             FROM games g
             WHERE (g.meta_checked_at IS NULL OR g.meta_checked_at < ?1)
               AND EXISTS(SELECT 1 FROM installs i WHERE i.game_id=g.id AND i.status='confirmed')
             ORDER BY g.favorite DESC, g.last_played DESC, g.id",
        )?;
        let rows = st.query_map(params![older_than], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get::<_, Option<i64>>(2)?.map(|v| v as u32),
            ))
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    // ---------------------------------------------------------------- tags & collections

    pub fn add_tag(&self, game: i64, tag: &str) -> Result<()> {
        let t = tag.trim();
        if !t.is_empty() {
            self.conn.execute(
                "INSERT OR IGNORE INTO tags(game_id, tag) VALUES (?1, ?2)",
                params![game, t],
            )?;
        }
        Ok(())
    }
    pub fn remove_tag(&self, game: i64, tag: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM tags WHERE game_id=?1 AND tag=?2",
            params![game, tag],
        )?;
        Ok(())
    }
    pub fn create_collection(&self, name: &str) -> Result<i64> {
        let n = name.trim();
        if n.is_empty() {
            return Err(Error::Other("collection name is empty".into()));
        }
        self.conn.execute(
            "INSERT OR IGNORE INTO collections(name) VALUES (?1)",
            params![n],
        )?;
        Ok(self.conn.query_row(
            "SELECT id FROM collections WHERE name=?1",
            params![n],
            |r| r.get(0),
        )?)
    }
    pub fn delete_collection(&self, id: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM collections WHERE id=?1", params![id])?;
        Ok(())
    }
    pub fn collections(&self) -> Result<Vec<(i64, String)>> {
        let mut st = self
            .conn
            .prepare("SELECT id, name FROM collections ORDER BY name COLLATE NOCASE")?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }
    pub fn set_in_collection(&self, collection: i64, game: i64, member: bool) -> Result<()> {
        if member {
            self.conn.execute(
                "INSERT OR IGNORE INTO collection_games(collection_id, game_id) VALUES (?1, ?2)",
                params![collection, game],
            )?;
        } else {
            self.conn.execute(
                "DELETE FROM collection_games WHERE collection_id=?1 AND game_id=?2",
                params![collection, game],
            )?;
        }
        Ok(())
    }

    // ---------------------------------------------------------------- manual games

    pub fn add_manual_game(&mut self, title: &str, exe: &Path, args: &str) -> Result<i64> {
        if !exe.is_file() {
            return Err(Error::Other(format!("{} is not a file", exe.display())));
        }
        let mut d = Discovered::new(
            Platform::Manual,
            title.trim(),
            Launch::Exe(exe.to_path_buf()),
            "manual",
        );
        d.exe = Some(exe.to_path_buf());
        d.install_dir = exe.parent().map(Path::to_path_buf);
        d.confidence = 1.0;
        d.size_bytes = None;
        let (game, install, _) = self.upsert_discovered(&d)?;
        // A manual entry always wins over a lower-confidence duplicate and is confirmed.
        self.conn.execute(
            "UPDATE installs SET status='confirmed', launch_args=?1 WHERE id=?2",
            params![args, install],
        )?;
        Ok(game)
    }

    // ---------------------------------------------------------------- availability

    /// Re-checks every confirmed install against the filesystem and flips availability.
    /// Missing installs on a disconnected drive are kept, flagged "drive"; missing on a
    /// present drive are flagged "uninstalled". Nothing is ever deleted.
    pub fn refresh_availability(&self) -> Result<usize> {
        let mut st = self.conn.prepare(
            "SELECT id, install_dir, exe, launch_kind, platform, available, unavailable_reason FROM installs WHERE status<>'rejected'",
        )?;
        #[allow(clippy::type_complexity)]
        let rows: Vec<(
            i64,
            Option<String>,
            Option<String>,
            String,
            String,
            bool,
            Option<String>,
        )> = st
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                ))
            })?
            .collect::<std::result::Result<_, _>>()?;
        let mut changed = 0;
        for (id, dir, exe, _kind, _plat, was_avail, was_reason) in rows {
            let probe = exe.as_deref().or(dir.as_deref());
            let Some(probe) = probe else { continue };
            let probe = Path::new(probe);
            let (avail, reason): (bool, Option<&str>) = if probe.exists() {
                (true, None)
            } else if drive_root_present(probe) {
                (false, Some("uninstalled"))
            } else {
                (false, Some("drive"))
            };
            if avail != was_avail || reason != was_reason.as_deref() {
                self.conn.execute(
                    "UPDATE installs SET available=?1, unavailable_reason=?2 WHERE id=?3",
                    params![avail, reason, id],
                )?;
                changed += 1;
            }
        }
        Ok(changed)
    }

    pub fn unavailable_reason(&self, install: i64) -> Result<Option<String>> {
        Ok(self.conn.query_row(
            "SELECT unavailable_reason FROM installs WHERE id=?1",
            params![install],
            |r| r.get(0),
        )?)
    }

    pub fn set_install_size(&self, install: i64, size: u64) -> Result<()> {
        self.conn.execute(
            "UPDATE installs SET size_bytes=?1 WHERE id=?2",
            params![size as i64, install],
        )?;
        Ok(())
    }

    /// Installs that have a directory but no known size yet.
    pub fn installs_missing_size(&self) -> Result<Vec<(i64, PathBuf)>> {
        let mut st = self.conn.prepare(
            "SELECT id, install_dir FROM installs WHERE size_bytes IS NULL AND install_dir IS NOT NULL AND available=1 AND status<>'rejected'",
        )?;
        let rows = st.query_map([], |r| {
            Ok((r.get::<_, i64>(0)?, PathBuf::from(r.get::<_, String>(1)?)))
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    // ---------------------------------------------------------------- sessions & stats

    pub fn record_session(
        &self,
        game: i64,
        install: Option<i64>,
        started: i64,
        ended: i64,
    ) -> Result<()> {
        let secs = (ended - started).max(0);
        if secs < 5 {
            return Ok(());
        }
        self.conn.execute(
            "INSERT INTO sessions(game_id, install_id, started_at, ended_at, secs) VALUES (?1,?2,?3,?4,?5)",
            params![game, install, started, ended, secs],
        )?;
        self.conn.execute(
            "UPDATE games SET local_playtime_secs=local_playtime_secs+?1, last_played=MAX(COALESCE(last_played,0), ?2) WHERE id=?3",
            params![secs, ended, game],
        )?;
        Ok(())
    }

    pub fn touch_last_played(&self, game: i64, ts: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE games SET last_played=MAX(COALESCE(last_played,0), ?1) WHERE id=?2",
            params![ts, game],
        )?;
        Ok(())
    }

    /// `(started_at, secs, game_id)` for every session at/after `since`.
    pub fn sessions_since(&self, since: i64) -> Result<Vec<(i64, i64, i64)>> {
        let mut st = self
            .conn
            .prepare("SELECT started_at, secs, game_id FROM sessions WHERE started_at>=?1 ORDER BY started_at")?;
        let rows = st.query_map(params![since], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    // ---------------------------------------------------------------- scans

    pub fn begin_scan(&self, kind: &str, scope: &str) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO scans(kind, started_at, status, scope) VALUES (?1, ?2, 'running', ?3)",
            params![kind, now_ts(), scope],
        )?;
        Ok(self.conn.last_insert_rowid())
    }
    pub fn finish_scan(&self, id: i64, status: &str, found: usize, new_found: usize) -> Result<()> {
        self.conn.execute(
            "UPDATE scans SET finished_at=?1, status=?2, found=?3, new_found=?4 WHERE id=?5",
            params![now_ts(), status, found as i64, new_found as i64, id],
        )?;
        Ok(())
    }
    /// Marks scans left "running" by a crash as interrupted.
    pub fn close_stale_scans(&self) -> Result<()> {
        self.conn.execute(
            "UPDATE scans SET status='interrupted', finished_at=started_at WHERE status='running'",
            [],
        )?;
        Ok(())
    }
    pub fn scan_history(&self, limit: usize) -> Result<Vec<ScanRecord>> {
        let mut st = self.conn.prepare(
            "SELECT id, kind, started_at, finished_at, status, found, new_found, scope FROM scans ORDER BY id DESC LIMIT ?1",
        )?;
        let rows = st.query_map(params![limit as i64], |r| {
            Ok(ScanRecord {
                id: r.get(0)?,
                kind: r.get(1)?,
                started_at: r.get(2)?,
                finished_at: r.get(3)?,
                status: r.get(4)?,
                found: r.get::<_, i64>(5)? as usize,
                new_found: r.get::<_, i64>(6)? as usize,
                scope: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    // ---------------------------------------------------------------- exclusions / roots / cache

    pub fn exclusions(&self) -> Result<Vec<PathBuf>> {
        self.string_list("SELECT path FROM exclusions ORDER BY path")
    }
    pub fn add_exclusion(&self, p: &Path) -> Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO exclusions(path) VALUES (?1)",
            params![p2s(p)],
        )?;
        Ok(())
    }
    pub fn remove_exclusion(&self, p: &Path) -> Result<()> {
        self.conn
            .execute("DELETE FROM exclusions WHERE path=?1", params![p2s(p)])?;
        Ok(())
    }
    pub fn scan_roots(&self) -> Result<Vec<PathBuf>> {
        self.string_list("SELECT path FROM scan_roots ORDER BY path")
    }
    pub fn add_scan_root(&self, p: &Path) -> Result<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO scan_roots(path) VALUES (?1)",
            params![p2s(p)],
        )?;
        Ok(())
    }
    pub fn remove_scan_root(&self, p: &Path) -> Result<()> {
        self.conn
            .execute("DELETE FROM scan_roots WHERE path=?1", params![p2s(p)])?;
        Ok(())
    }
    fn string_list(&self, sql: &str) -> Result<Vec<PathBuf>> {
        let mut st = self.conn.prepare(sql)?;
        let rows = st.query_map([], |r| Ok(PathBuf::from(r.get::<_, String>(0)?)))?;
        Ok(rows.collect::<std::result::Result<_, _>>()?)
    }

    pub fn cache_get(&self, path: &str) -> Result<Option<(i64, f32, String)>> {
        Ok(self
            .conn
            .query_row(
                "SELECT mtime, score, payload FROM scan_cache WHERE path=?1",
                params![path],
                |r| Ok((r.get(0)?, r.get::<_, f64>(1)? as f32, r.get(2)?)),
            )
            .optional()?)
    }
    pub fn cache_put(&self, path: &str, mtime: i64, score: f32, payload: &str) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO scan_cache(path, mtime, score, payload) VALUES (?1,?2,?3,?4)",
            params![path, mtime, score, payload],
        )?;
        Ok(())
    }
    pub fn cache_clear(&self) -> Result<()> {
        self.conn.execute("DELETE FROM scan_cache", [])?;
        Ok(())
    }

    pub fn meta_get(&self, key: &str) -> Result<Option<(String, i64)>> {
        Ok(self
            .conn
            .query_row(
                "SELECT body, fetched_at FROM meta_cache WHERE key=?1",
                params![key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?)
    }
    pub fn meta_put(&self, key: &str, body: &str) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO meta_cache(key, body, fetched_at) VALUES (?1,?2,?3)",
            params![key, body, now_ts()],
        )?;
        Ok(())
    }

    // ---------------------------------------------------------------- settings blob

    pub fn setting_get(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row(
                "SELECT value FROM settings WHERE key=?1",
                params![key],
                |r| r.get(0),
            )
            .optional()?)
    }
    pub fn setting_set(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO settings(key, value) VALUES (?1, ?2)",
            params![key, value],
        )?;
        Ok(())
    }

    // ---------------------------------------------------------------- backup / restore

    /// Writes a consistent copy of the database to `dest` (must not exist).
    pub fn backup_to(&self, dest: &Path) -> Result<()> {
        if let Some(p) = dest.parent() {
            std::fs::create_dir_all(p)?;
        }
        if dest.exists() {
            std::fs::remove_file(dest)?;
        }
        let d = dest.to_string_lossy().replace('\'', "''");
        self.conn.execute_batch(&format!("VACUUM INTO '{d}'"))?;
        Ok(())
    }

    /// Validates that `file` is a usable Launched database.
    pub fn validate_backup(file: &Path) -> Result<()> {
        let conn = Connection::open_with_flags(file, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let ok: String = conn.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
        if ok != "ok" {
            return Err(Error::Other("backup file is corrupt".into()));
        }
        let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if !(1..=SCHEMA_VERSION).contains(&v) {
            return Err(Error::Other(format!(
                "unsupported backup schema version {v}"
            )));
        }
        conn.query_row("SELECT count(*) FROM games", [], |r| r.get::<_, i64>(0))?;
        Ok(())
    }

    pub fn stats_counts(&self) -> Result<(i64, i64)> {
        let games: i64 = self.conn.query_row(
            "SELECT count(*) FROM games g WHERE EXISTS(SELECT 1 FROM installs i WHERE i.game_id=g.id AND i.status='confirmed')",
            [],
            |r| r.get(0),
        )?;
        let review: i64 = self.conn.query_row(
            "SELECT count(*) FROM installs WHERE status='review'",
            [],
            |r| r.get(0),
        )?;
        Ok((games, review))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArtSlot {
    Cover,
    Background,
    Logo,
}

#[derive(Debug, Clone, Default)]
pub struct MetadataUpdate {
    pub description: Option<String>,
    pub developer: Option<String>,
    pub publisher: Option<String>,
    pub release_date: Option<String>,
    pub genres: Vec<String>,
    pub source: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ScanRecord {
    pub id: i64,
    pub kind: String,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    pub status: String,
    pub found: usize,
    pub new_found: usize,
    pub scope: String,
}

/// True when the drive root of `p` currently exists (i.e. the drive is mounted).
pub fn drive_root_present(p: &Path) -> bool {
    use std::path::Component;
    match p.components().next() {
        Some(Component::Prefix(pre)) => {
            let mut root = pre.as_os_str().to_os_string();
            root.push("\\");
            Path::new(&root).exists()
        }
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repair_names_generic_folders_and_rejects_junk() {
        let mut db = Db::open_memory().unwrap();
        let mut add = |title: &str, dir: &str, exe: &str| {
            let mut d = Discovered::new(
                Platform::Standalone,
                title,
                Launch::Exe(PathBuf::from(exe)),
                "deep-scan",
            );
            d.exe = Some(PathBuf::from(exe));
            d.install_dir = Some(PathBuf::from(dir));
            d.confidence = 0.9;
            db.upsert_discovered(&d).unwrap();
        };
        add(
            "Windows-v0 7 1",
            r"C:\Games\Dead Air\Builds\Windows-v0.7.1",
            r"C:\Games\Dead Air\Builds\Windows-v0.7.1\Dead Air.exe",
        );
        add(
            "Windows-v0 7 2",
            r"C:\Games\Dead Air\Builds\Windows-v0.7.2",
            r"C:\Games\Dead Air\Builds\Windows-v0.7.2\Dead Air.exe",
        );
        add(
            "Steam Drivers Archive",
            r"C:\Program Files (x86)\Steam\bin",
            r"C:\Program Files (x86)\Steam\bin\drivers.exe",
        );
        add(
            "Cool Game",
            r"D:\Games\Cool Game",
            r"D:\Games\Cool Game\cool.exe",
        );
        let changed = db.repair_standalone().unwrap();
        assert!(changed >= 3, "{changed}");
        assert_eq!(db.repair_standalone().unwrap(), 0, "runs once");
        let games = db.load_games().unwrap();
        let live: Vec<_> = games
            .iter()
            .filter(|g| {
                g.installs
                    .iter()
                    .any(|i| i.status != InstallStatus::Rejected)
            })
            .collect();
        let dead = live
            .iter()
            .find(|g| g.title == "Dead Air")
            .expect("Dead Air");
        assert_eq!(dead.installs.len(), 2);
        assert!(live.iter().any(|g| g.title == "Cool Game"));
        assert!(!live.iter().any(|g| g.title.contains("Drivers")));
        assert!(!live.iter().any(|g| g.title.starts_with("Windows")));
    }

    #[test]
    fn v1_migration_preserves_library_and_existing_imported_hours() {
        let mut db = Db::open_memory().unwrap();
        let mut game = Discovered::new(
            Platform::Steam,
            "Migration example",
            Launch::Uri("steam://rungameid/1".into()),
            "test",
        );
        game.imported_playtime_secs = Some(7200);
        let (id, install, _) = db.upsert_discovered(&game).unwrap();
        db.set_favorite(id, true).unwrap();
        db.record_session(id, Some(install), 1000, 1600).unwrap();
        db.conn
            .execute_batch("DROP TABLE launcher_playtime; PRAGMA user_version=1;")
            .unwrap();
        db.migrate().unwrap();
        db.migrate().unwrap();
        let loaded = db.load_games().unwrap();
        let loaded = &loaded[0];
        assert_eq!(loaded.id, id);
        assert!(loaded.favorite);
        assert_eq!(loaded.local_playtime_secs, 600);
        assert_eq!(loaded.imported_playtime_secs, 7200);
        assert_eq!(loaded.launcher_playtime.len(), 1);
        assert_eq!(loaded.launcher_playtime[0].platform, Platform::Steam);
    }

    fn disc(platform: Platform, title: &str, ext: Option<&str>, dir: Option<&str>) -> Discovered {
        let mut d = Discovered::new(platform, title, Launch::Uri("x://y".into()), "test");
        d.external_id = ext.map(String::from);
        d.install_dir = dir.map(PathBuf::from);
        d
    }

    #[test]
    fn discovery_tags_and_cover_are_stored() {
        let mut db = Db::open_memory().unwrap();
        let mut d = disc(Platform::Emulator, "Rom", Some("r1"), None);
        d.tags = vec!["SNES".into()];
        d.cover = Some(PathBuf::from("C:\\art\\rom.png"));
        db.upsert_discovered(&d).unwrap();
        db.upsert_discovered(&d).unwrap();
        let g = &db.load_games().unwrap()[0];
        assert_eq!(g.tags, vec!["SNES".to_string()]);
        assert_eq!(g.cover().unwrap(), &PathBuf::from("C:\\art\\rom.png"));
    }

    #[test]
    fn rom_does_not_retag_a_launcher_game() {
        let mut db = Db::open_memory().unwrap();
        db.upsert_discovered(&disc(Platform::Steam, "Same Title", Some("1"), None))
            .unwrap();
        let mut d = disc(Platform::Emulator, "Same Title", Some("r"), None);
        d.tags = vec!["SNES".into()];
        d.cover = Some(PathBuf::from("C:\\art\\x.png"));
        db.upsert_discovered(&d).unwrap();
        let g = &db.load_games().unwrap()[0];
        assert!(g.tags.is_empty() && g.user_cover.is_none());
    }

    #[test]
    fn roms_sharing_an_emulator_exe_stay_separate() {
        let mut db = Db::open_memory().unwrap();
        let mut ids = Vec::new();
        for (i, t) in ["Game One", "Game Two", "Game Three"].iter().enumerate() {
            let mut d = disc(Platform::Emulator, t, Some(&format!("rom-{i}")), None);
            d.exe = Some(PathBuf::from("C:\\Emu\\emu.exe"));
            let (g, _, new) = db.upsert_discovered(&d).unwrap();
            assert!(new, "{t} must be a new entry");
            ids.push(g);
        }
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 3);
    }

    #[test]
    fn same_game_across_methods_is_one_install() {
        let mut db = Db::open_memory().unwrap();
        let a = disc(
            Platform::Steam,
            "Hades",
            Some("1145360"),
            Some("D:\\Steam\\steamapps\\common\\Hades"),
        );
        let (g1, i1, new1) = db.upsert_discovered(&a).unwrap();
        assert!(new1);
        // same directory found again by the deep scan as a generic standalone discovery
        let mut b = disc(
            Platform::Standalone,
            "Hades",
            None,
            Some("d:\\steam\\steamapps\\common\\hades\\"),
        );
        b.confidence = 0.8;
        let (g2, i2, new2) = db.upsert_discovered(&b).unwrap();
        assert_eq!((g1, i1), (g2, i2));
        assert!(!new2);
        assert_eq!(db.load_games().unwrap().len(), 1);
    }

    #[test]
    fn same_title_other_platform_keeps_both_installs() {
        let mut db = Db::open_memory().unwrap();
        db.upsert_discovered(&disc(
            Platform::Steam,
            "Control",
            Some("870780"),
            Some("D:\\a"),
        ))
        .unwrap();
        db.upsert_discovered(&disc(
            Platform::Epic,
            "CONTROL™",
            Some("Calluna"),
            Some("E:\\b"),
        ))
        .unwrap();
        let games = db.load_games().unwrap();
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].installs.len(), 2);
        assert_eq!(games[0].installs.iter().filter(|i| i.is_default).count(), 1);
    }

    #[test]
    fn user_data_survives_rescan() {
        let mut db = Db::open_memory().unwrap();
        let d = disc(Platform::Gog, "Witcher", Some("1"), Some("C:\\g"));
        let (g, i, _) = db.upsert_discovered(&d).unwrap();
        db.set_favorite(g, true).unwrap();
        db.rename(g, Some("My Witcher")).unwrap();
        db.add_tag(g, "rpg").unwrap();
        db.set_launch_options(i, "-windowed", None).unwrap();
        db.upsert_discovered(&d).unwrap();
        let games = db.load_games().unwrap();
        assert!(games[0].favorite);
        assert_eq!(games[0].display_title(), "My Witcher");
        assert_eq!(games[0].tags, vec!["rpg"]);
        assert_eq!(games[0].installs[0].launch_args, "-windowed");
    }

    #[test]
    fn low_confidence_goes_to_review_and_rejection_sticks() {
        let mut db = Db::open_memory().unwrap();
        let mut d = disc(Platform::Standalone, "Mystery", None, Some("C:\\m"));
        d.confidence = 0.5;
        let (_, i, _) = db.upsert_discovered(&d).unwrap();
        assert_eq!(
            db.load_games().unwrap()[0].installs[0].status,
            InstallStatus::Review
        );
        db.set_install_status(i, InstallStatus::Rejected).unwrap();
        db.upsert_discovered(&d).unwrap();
        assert_eq!(
            db.load_games().unwrap()[0].installs[0].status,
            InstallStatus::Rejected
        );
    }

    #[test]
    fn sessions_accumulate_playtime() {
        let mut db = Db::open_memory().unwrap();
        let (g, i, _) = db
            .upsert_discovered(&disc(Platform::Gog, "A", Some("1"), Some("C:\\a")))
            .unwrap();
        db.record_session(g, Some(i), 1000, 4600).unwrap();
        db.record_session(g, Some(i), 5000, 5002).unwrap(); // too short, ignored
        let games = db.load_games().unwrap();
        assert_eq!(games[0].local_playtime_secs, 3600);
        assert_eq!(games[0].last_played, Some(4600));
    }

    #[test]
    fn backup_roundtrip_validates() {
        let dir = crate::testutil::tmp().unwrap();
        let mut db = Db::open(&dir.path().join("lib.db")).unwrap();
        db.upsert_discovered(&disc(Platform::Gog, "A", Some("1"), Some("C:\\a")))
            .unwrap();
        let out = dir.path().join("b.db");
        db.backup_to(&out).unwrap();
        Db::validate_backup(&out).unwrap();
        let restored = Db::open(&out).unwrap();
        assert_eq!(restored.load_games().unwrap().len(), 1);
        std::fs::write(dir.path().join("junk.db"), b"not a database at all").unwrap();
        assert!(Db::validate_backup(&dir.path().join("junk.db")).is_err());
    }

    #[test]
    fn corrupt_database_is_quarantined() {
        let dir = crate::testutil::tmp().unwrap();
        let p = dir.path().join("lib.db");
        std::fs::write(&p, vec![0xABu8; 4096]).unwrap();
        let db = Db::open(&p).unwrap();
        assert_eq!(db.load_games().unwrap().len(), 0);
        let aside = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .any(|e| e.file_name().to_string_lossy().contains("corrupt"));
        assert!(aside);
    }
}
