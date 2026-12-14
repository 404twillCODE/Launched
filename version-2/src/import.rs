//! Imports the library from a Launched 1 database.
//!
//! The Launched 1 file is never opened by SQLite. It is copied into Launched 2's own
//! folder first and the copy is opened read-only, so nothing (not even SQLite's
//! `-wal`/`-shm` side files) is ever created or changed next to the original.

use crate::store::{Session, Store};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub struct V1Install {
    pub platform: String,
    pub install_dir: Option<String>,
    pub launch_kind: String,
    pub launch_target: String,
    pub launch_args: String,
    pub working_dir: Option<String>,
    pub size_bytes: Option<i64>,
    pub available: bool,
    /// The platform's own id for the game (Steam app id, Epic app name, …).
    pub external_id: Option<String>,
    pub steam_appid: Option<i64>,
    pub is_default: bool,
    /// When it was installed, if Launched 1 knew.
    pub installed_at: Option<i64>,
}

impl V1Install {
    /// The identity Launched 2's own search gives the same install.
    pub fn key(&self) -> String {
        crate::library::install_key(
            &self.platform,
            self.external_id.as_deref(),
            self.install_dir.as_deref(),
            &self.launch_target,
        )
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct V1Game {
    /// Launched 1's own id (desktop shortcuts start games with `--launch <id>`).
    pub id: i64,
    pub key: String,
    pub title: String,
    pub favorite: bool,
    /// Hidden in Launched 1. Imported hidden, so it can be shown again from Settings.
    pub hidden: bool,
    pub playtime_secs: i64,
    /// Hours other launchers reported (undated).
    pub imported_secs: i64,
    pub last_played: Option<i64>,
    pub added_at: Option<i64>,
    pub developer: Option<String>,
    pub description: Option<String>,
    pub genres: String,
    pub cover: Option<String>,
    pub background: Option<String>,
    /// The background is one the user chose in Launched 1 (it then beats found art).
    pub user_background: bool,
    pub logo: Option<String>,
    pub tags: Vec<String>,
    pub collections: Vec<String>,
    pub sessions: Vec<Session>,
    /// The install Launched 1 preferred.
    pub install: V1Install,
    /// Every confirmed install, the preferred one included.
    pub installs: Vec<V1Install>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct V1Library {
    pub games: Vec<V1Game>,
    /// The name the user chose for the Home greeting, if any.
    pub display_name: Option<String>,
    /// Launched 1's preferences, without anything secret (see [`SETTINGS_KEPT`]).
    pub settings: Option<serde_json::Value>,
    /// Keys of installs the user rejected in Launched 1, so they are never added again.
    pub rejected: Vec<String>,
}

/// Launched 1 preferences shown on the Settings page. Keys and other secrets are left out;
/// only whether an artwork key was set is kept.
const SETTINGS_KEPT: &[&str] = &[
    "theme",
    "accent",
    "accent_hex",
    "reduce_motion",
    "ui_scale",
    "view_mode",
    "card_size",
    "start_with_windows",
    "start_minimized",
    "close_to_tray",
    "minimize_on_launch",
    "auto_scan_on_start",
    "watch_filesystem",
    "pause_scans_while_playing",
    "scan_speed",
    "online_metadata",
    "disabled_platforms",
    "auto_backup",
    "backups_to_keep",
    "last_backup",
    "check_updates_on_start",
    "import_launcher_playtime",
    "glass_clarity",
    "display_name",
    "library_platform_order",
    "setup_done",
    "emulators",
];

fn kept_settings(all: &serde_json::Value) -> Option<serde_json::Value> {
    let all = all.as_object()?;
    let mut out: serde_json::Map<String, serde_json::Value> = SETTINGS_KEPT
        .iter()
        .filter_map(|k| Some((k.to_string(), all.get(*k)?.clone())))
        .collect();
    let has_key = all
        .get("steamgriddb_key")
        .and_then(|v| v.as_str())
        .is_some_and(|k| !k.trim().is_empty());
    out.insert("has_artwork_key".into(), has_key.into());
    Some(out.into())
}

/// `game id -> values` from a two-column query, or nothing if the table is missing.
fn grouped(
    conn: &Connection,
    table: &str,
    sql: &str,
) -> rusqlite::Result<HashMap<i64, Vec<String>>> {
    let mut out: HashMap<i64, Vec<String>> = HashMap::new();
    if !table_exists(conn, table)? {
        return Ok(out);
    }
    let mut st = conn.prepare(sql)?;
    let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
    for row in rows {
        let (id, v) = row?;
        let v = v.trim().replace('|', "/");
        if !v.is_empty() {
            out.entry(id).or_default().push(v);
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    pub games: usize,
    pub added: usize,
}

/// Whether a table in Launched 1's library has a column (older libraries lack some).
fn has_column(conn: &Connection, table: &str, column: &str) -> bool {
    conn.prepare(&format!("SELECT {column} FROM {table} LIMIT 0"))
        .is_ok()
}

fn non_empty(s: Option<String>) -> Option<String> {
    s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

fn table_exists(conn: &Connection, name: &str) -> rusqlite::Result<bool> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name=?1)",
        [name],
        |r| r.get(0),
    )
}

/// Reads every game that has a confirmed install.
/// `art_ok` decides whether an artwork path is usable (normally: the file exists).
pub fn read_v1(conn: &Connection, art_ok: &dyn Fn(&Path) -> bool) -> rusqlite::Result<V1Library> {
    // Confirmed installs per game, in Launched 1's own preference order:
    // the default install if it is available, then any available one, then any.
    let mut installs: HashMap<i64, (u8, V1Install)> = HashMap::new();
    let mut every: HashMap<i64, Vec<V1Install>> = HashMap::new();
    {
        let mut st = conn.prepare(&format!(
            "SELECT game_id,platform,install_dir,launch_kind,launch_target,launch_args,working_dir,
                        size_bytes,available,is_default,external_id,steam_appid,{}
                 FROM installs WHERE status='confirmed' ORDER BY is_default DESC, id",
            // older Launched 1 libraries have no install dates
            if has_column(conn, "installs", "installed_at") {
                "installed_at"
            } else {
                "NULL"
            }
        ))?;
        let rows = st.query_map([], |r| {
            let available: bool = r.get(8)?;
            let is_default: bool = r.get(9)?;
            let rank = match (is_default, available) {
                (true, true) => 0u8,
                (_, true) => 1,
                _ => 2,
            };
            Ok((
                r.get::<_, i64>(0)?,
                rank,
                V1Install {
                    platform: r.get(1)?,
                    install_dir: non_empty(r.get(2)?),
                    launch_kind: r.get(3)?,
                    launch_target: r.get(4)?,
                    launch_args: r.get::<_, Option<String>>(5)?.unwrap_or_default(),
                    working_dir: non_empty(r.get(6)?),
                    size_bytes: r.get(7)?,
                    available,
                    external_id: non_empty(r.get(10)?),
                    steam_appid: r.get(11)?,
                    is_default,
                    installed_at: r.get(12)?,
                },
            ))
        })?;
        for row in rows {
            let (game, rank, install) = row?;
            every.entry(game).or_default().push(install.clone());
            match installs.get(&game) {
                Some((best, _)) if *best <= rank => {}
                _ => {
                    installs.insert(game, (rank, install));
                }
            }
        }
    }

    let pick = |user: Option<String>, auto: Option<String>| {
        [non_empty(user), non_empty(auto)]
            .into_iter()
            .flatten()
            .find(|p| art_ok(Path::new(p)))
    };

    let mut tags = grouped(conn, "tags", "SELECT game_id,tag FROM tags ORDER BY tag")?;
    let mut collections = if table_exists(conn, "collections")? {
        grouped(
            conn,
            "collection_games",
            "SELECT cg.game_id,c.name FROM collection_games cg JOIN collections c ON c.id=cg.collection_id ORDER BY c.name",
        )?
    } else {
        HashMap::new()
    };
    let mut sessions: HashMap<i64, Vec<Session>> = HashMap::new();
    if table_exists(conn, "sessions")? {
        let mut st = conn.prepare(
            "SELECT game_id,started_at,secs FROM sessions WHERE secs>0 AND started_at>0 ORDER BY started_at",
        )?;
        let rows = st.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                Session {
                    started_at: r.get(1)?,
                    secs: r.get(2)?,
                },
            ))
        })?;
        for row in rows {
            let (id, s) = row?;
            sessions.entry(id).or_default().push(s);
        }
    }

    let mut games = Vec::new();
    let mut st = conn.prepare(
        "SELECT id,key,title,user_title,favorite,local_playtime_secs,imported_playtime_secs,last_played,
                added_at,developer,description,genres,user_cover,cover_path,user_background,
                background_path,user_logo,logo_path,hidden
         FROM games ORDER BY id",
    )?;
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        let id: i64 = r.get(0)?;
        let Some((_, install)) = installs.remove(&id) else {
            continue;
        };
        let title: String = r.get(2)?;
        let local: Option<i64> = r.get(5)?;
        let imported: Option<i64> = r.get(6)?;
        games.push(V1Game {
            id,
            key: r.get(1)?,
            title: non_empty(r.get(3)?).unwrap_or(title),
            favorite: r.get(4)?,
            hidden: r.get(18)?,
            playtime_secs: local.unwrap_or(0).max(0) + imported.unwrap_or(0).max(0),
            imported_secs: imported.unwrap_or(0).max(0),
            last_played: r.get::<_, Option<i64>>(7)?.filter(|t| *t > 0),
            added_at: r.get(8)?,
            developer: non_empty(r.get(9)?),
            description: non_empty(r.get(10)?),
            genres: r.get::<_, Option<String>>(11)?.unwrap_or_default(),
            cover: pick(r.get(12)?, r.get(13)?),
            user_background: non_empty(r.get(14)?).is_some_and(|p| art_ok(Path::new(&p))),
            background: pick(r.get(14)?, r.get(15)?),
            logo: pick(r.get(16)?, r.get(17)?),
            tags: tags.remove(&id).unwrap_or_default(),
            collections: collections.remove(&id).unwrap_or_default(),
            sessions: sessions.remove(&id).unwrap_or_default(),
            install,
            installs: every.remove(&id).unwrap_or_default(),
        });
    }
    let mut rejected = Vec::new();
    {
        let mut st = conn.prepare(
            "SELECT platform,external_id,install_dir,launch_target FROM installs WHERE status='rejected'",
        )?;
        let rows = st.query_map([], |r| {
            Ok(crate::library::install_key(
                &r.get::<_, String>(0)?,
                non_empty(r.get(1)?).as_deref(),
                non_empty(r.get(2)?).as_deref(),
                &r.get::<_, String>(3)?,
            ))
        })?;
        for k in rows {
            rejected.push(k?);
        }
    }

    let settings = if table_exists(conn, "settings")? {
        conn.query_row("SELECT value FROM settings WHERE key='settings'", [], |r| {
            r.get::<_, String>(0)
        })
        .optional()?
        .and_then(|blob| serde_json::from_str::<serde_json::Value>(&blob).ok())
    } else {
        None
    };
    let display_name = settings
        .as_ref()
        .and_then(|v| v.get("display_name")?.as_str().map(str::to_string))
        .and_then(|s| non_empty(Some(s)));

    Ok(V1Library {
        games,
        display_name,
        settings: settings.as_ref().and_then(kept_settings),
        rejected,
    })
}

/// Writes an imported library into the Launched 2 store.
///
/// Re-running it is safe: Launched 1 data is refreshed, but things Launched 2 owns are kept.
/// The favourite and hidden flags are taken from Launched 1 only when a game is first imported,
/// a game removed in Launched 2 stays removed, and
/// last played keeps whichever is later. Games that disappeared are hidden, not deleted.
///
/// When Launched 1 gives a game a new key (or merges two entries into one), the old record
/// is recognised by its platform and platform id or launch target, so what the user set in
/// Launched 2 carries over.
pub fn apply(store: &mut Store, lib: &V1Library) -> rusqlite::Result<Report> {
    let tx = store.conn.transaction()?;
    tx.execute("UPDATE games SET present=0 WHERE source LIKE 'v1:%'", [])?;
    let incoming: HashSet<String> = lib.games.iter().map(|g| format!("v1:{}", g.key)).collect();
    let mut added = 0;
    {
        let mut exists = tx.prepare("SELECT 1 FROM games WHERE source=?1")?;
        let mut former = tx.prepare(
            "SELECT id,source FROM games
             WHERE source LIKE 'v1:%' AND present=0 AND platform=?1
               AND ((?2 IS NOT NULL AND external_id=?2) OR launch_target=?3)
             ORDER BY removed, id",
        )?;
        let mut rekey = tx.prepare("UPDATE games SET source=?2 WHERE id=?1")?;
        // a game Launched 2 found by itself before Launched 1 listed it: the same game
        let mut found_first = tx.prepare(
            "SELECT g.id FROM installs i JOIN games g ON g.id=i.game_id
             WHERE i.key=?1 AND g.source LIKE 'scan:%' ORDER BY g.removed, g.id LIMIT 1",
        )?;
        // a game the user removed or turned down stays out when Launched 1 lists it
        let mut turned_down =
            tx.prepare("SELECT 1 FROM decisions WHERE key=?1 AND verdict='rejected'")?;
        let mut keep_out = tx.prepare("UPDATE games SET removed=1 WHERE source=?1")?;
        let mut carry = tx.prepare(
            "UPDATE games SET
                favorite=MAX(favorite,(SELECT favorite FROM games WHERE id=?2)),
                last_played=MAX(COALESCE(last_played,0),COALESCE((SELECT last_played FROM games WHERE id=?2),0)),
                user_title=COALESCE(user_title,(SELECT user_title FROM games WHERE id=?2)),
                user_cover=COALESCE(user_cover,(SELECT user_cover FROM games WHERE id=?2)),
                user_background=COALESCE(user_background,(SELECT user_background FROM games WHERE id=?2)),
                user_logo=COALESCE(user_logo,(SELECT user_logo FROM games WHERE id=?2)),
                user_args=COALESCE(user_args,(SELECT user_args FROM games WHERE id=?2)),
                user_wd=COALESCE(user_wd,(SELECT user_wd FROM games WHERE id=?2)),
                user_tags=COALESCE(user_tags,(SELECT user_tags FROM games WHERE id=?2)),
                user_cols=COALESCE(user_cols,(SELECT user_cols FROM games WHERE id=?2))
             WHERE source=?1",
        )?;
        let mut upsert = tx.prepare(
            "INSERT INTO games(source,title,platform,favorite,playtime_secs,last_played,added_at,developer,
                description,genres,size_bytes,install_dir,cover,background,logo,launch_kind,launch_target,
                launch_args,working_dir,available,external_id,steam_appid,hidden,imported_secs,present,v1_id,v1_user_bg)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24,1,?25,?26)
             ON CONFLICT(source) DO UPDATE SET
                title=excluded.title, platform=excluded.platform, playtime_secs=excluded.playtime_secs,
                last_played=CASE WHEN COALESCE(excluded.last_played,0) > COALESCE(games.last_played,0)
                                 THEN excluded.last_played ELSE games.last_played END,
                added_at=excluded.added_at, developer=excluded.developer, description=excluded.description,
                genres=excluded.genres, size_bytes=excluded.size_bytes, install_dir=excluded.install_dir,
                cover=excluded.cover, background=excluded.background, logo=excluded.logo,
                launch_kind=excluded.launch_kind, launch_target=excluded.launch_target,
                launch_args=excluded.launch_args, working_dir=excluded.working_dir,
                available=excluded.available, external_id=excluded.external_id,
                steam_appid=excluded.steam_appid, imported_secs=excluded.imported_secs, present=1,
                v1_id=excluded.v1_id, v1_user_bg=excluded.v1_user_bg",
        )?;
        for g in &lib.games {
            let source = format!("v1:{}", g.key);
            let i = &g.install;
            // records Launched 1 no longer has under their old key, that look like this game
            let old: Vec<i64> = former
                .query_map(params![i.platform, i.external_id, i.launch_target], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
                })?
                .filter_map(Result::ok)
                .filter(|(_, src)| !incoming.contains(src))
                .map(|(id, _)| id)
                .collect();
            let mut is_new = false;
            if !exists.exists([&source])? {
                let adopted = g.installs.iter().find_map(|i| {
                    found_first
                        .query_row([i.key()], |r| r.get::<_, i64>(0))
                        .ok()
                });
                match old.first().copied().or(adopted) {
                    Some(id) => {
                        rekey.execute(params![id, source])?;
                    }
                    None => {
                        added += 1;
                        is_new = true;
                    }
                }
            }
            for id in &old {
                carry.execute(params![source, id])?;
            }
            upsert.execute(params![
                source,
                g.title,
                i.platform,
                g.favorite,
                g.playtime_secs,
                g.last_played,
                g.added_at,
                g.developer,
                g.description,
                g.genres,
                i.size_bytes,
                i.install_dir,
                g.cover,
                g.background,
                g.logo,
                i.launch_kind,
                i.launch_target,
                i.launch_args,
                i.working_dir,
                i.available,
                i.external_id,
                i.steam_appid,
                g.hidden,
                g.imported_secs,
                g.id,
                g.user_background,
            ])?;
            if is_new
                && g.installs
                    .iter()
                    .any(|i| turned_down.exists([i.key()]).unwrap_or(false))
            {
                keep_out.execute([&source])?;
            }
        }
        // tags, collections and recorded sessions are Launched 1's: refresh them every time
        tx.execute("DELETE FROM sessions WHERE source='v1'", [])?;
        let mut extra =
            tx.prepare("UPDATE games SET tags=?2, collections=?3 WHERE source=?1 RETURNING id")?;
        let mut session = tx.prepare(
            "INSERT INTO sessions(game_id,started_at,secs,source) VALUES(?1,?2,?3,'v1')",
        )?;
        let mut install = tx.prepare(
            "INSERT INTO installs(key,game_id,platform,title,install_dir,launch_kind,launch_target,
                launch_args,working_dir,external_id,steam_appid,size_bytes,available,is_default,origin,
                installed_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,'v1',?15)
             ON CONFLICT(key) DO UPDATE SET game_id=excluded.game_id, platform=excluded.platform,
                title=excluded.title, install_dir=excluded.install_dir, launch_kind=excluded.launch_kind,
                launch_target=excluded.launch_target, launch_args=excluded.launch_args,
                working_dir=excluded.working_dir, external_id=excluded.external_id,
                steam_appid=excluded.steam_appid,
                size_bytes=COALESCE(installs.size_bytes, excluded.size_bytes),
                available=excluded.available OR (installs.origin<>'v1' AND installs.available),
                is_default=excluded.is_default, origin='v1',
                installed_at=COALESCE(excluded.installed_at, installs.installed_at)",
        )?;
        let mut keys: HashSet<String> = HashSet::new();
        for g in &lib.games {
            let source = format!("v1:{}", g.key);
            let id: i64 = extra.query_row(
                params![source, g.tags.join("|"), g.collections.join("|")],
                |r| r.get(0),
            )?;
            for s in &g.sessions {
                session.execute(params![id, s.started_at, s.secs])?;
            }
            for i in &g.installs {
                // two games started the same way (same program, no folder): each keeps
                // its own record
                let mut key = i.key();
                if keys.contains(&key) {
                    key = format!("{key}#{}", g.key);
                }
                if !keys.insert(key.clone()) {
                    continue;
                }
                install.execute(params![
                    key,
                    id,
                    i.platform,
                    g.title,
                    i.install_dir,
                    i.launch_kind,
                    i.launch_target,
                    i.launch_args,
                    i.working_dir,
                    i.external_id,
                    i.steam_appid,
                    i.size_bytes,
                    i.available,
                    i.is_default,
                    i.installed_at,
                ])?;
            }
        }
        // installs Launched 1 no longer lists are its own business; ones Launched 2 found stay
        let gone: Vec<(i64, String)> = tx
            .prepare("SELECT id,key FROM installs WHERE origin='v1'")?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (id, key) in gone {
            if !keys.contains(&key) {
                tx.execute("DELETE FROM installs WHERE id=?1", [id])?;
            }
        }
        for key in &lib.rejected {
            if !keys.contains(key) {
                tx.execute(
                    "INSERT OR IGNORE INTO decisions(key,verdict) VALUES(?1,'rejected')",
                    [key],
                )?;
            }
        }
    }
    if let Some(name) = &lib.display_name {
        tx.execute(
            "INSERT INTO meta(key,value) VALUES('v1_display_name',?1)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [name],
        )?;
    } else {
        tx.execute("DELETE FROM meta WHERE key='v1_display_name'", [])?;
    }
    match &lib.settings {
        Some(v) => {
            tx.execute(
                "INSERT INTO meta(key,value) VALUES('v1_settings',?1)
                 ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                [v.to_string()],
            )?;
        }
        None => {
            tx.execute("DELETE FROM meta WHERE key='v1_settings'", [])?;
        }
    }
    crate::library::sync_games(&tx)?;
    tx.commit()?;
    Ok(Report {
        games: lib.games.len(),
        added,
    })
}

/// Size and modification time of the Launched 1 database and its write-ahead log,
/// used to skip the import when nothing changed.
pub fn stamp(v1_db: &Path) -> String {
    let part = |p: &Path| {
        std::fs::metadata(p)
            .map(|m| {
                let t = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_nanos());
                format!("{}:{}", m.len(), t)
            })
            .unwrap_or_else(|_| "-".into())
    };
    format!("{}|{}", part(v1_db), part(&with_suffix(v1_db, "-wal")))
}

fn with_suffix(p: &Path, suffix: &str) -> PathBuf {
    let mut s = p.as_os_str().to_owned();
    s.push(suffix);
    PathBuf::from(s)
}

/// Copies the Launched 1 database (and its write-ahead log, if it has one) into
/// `work_dir`, reads the copy read-only, then removes the copy.
///
/// Launched 1 may be running and writing while the copy is taken, so the copy is only
/// trusted when the files did not change while they were copied and SQLite's own
/// integrity check passes; otherwise it is taken again. Returns the library and the
/// stamp of the files it was read from.
pub fn read_snapshot(v1_db: &Path, work_dir: &Path) -> Result<(V1Library, String), String> {
    const TRIES: usize = 4;
    let mut last = String::from("The Launched 1 library kept changing while it was read.");
    for attempt in 0..TRIES {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_millis(150 * attempt as u64));
        }
        match snapshot_once(v1_db, work_dir) {
            Ok(Some(done)) => return Ok(done),
            Ok(None) => {}
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// One attempt; `Ok(None)` means the files changed during the copy.
fn snapshot_once(v1_db: &Path, work_dir: &Path) -> Result<Option<(V1Library, String)>, String> {
    std::fs::create_dir_all(work_dir).map_err(|e| e.to_string())?;
    let copy = work_dir.join("v1-snapshot.db");
    let side = |s: &str| with_suffix(&copy, s);
    let clean = || {
        for p in [copy.clone(), side("-wal"), side("-shm")] {
            let _ = std::fs::remove_file(p);
        }
    };
    clean();
    let before = stamp(v1_db);
    let copied = (|| {
        std::fs::copy(v1_db, &copy)?;
        let wal = with_suffix(v1_db, "-wal");
        if std::fs::metadata(&wal)
            .map(|m| m.len() > 0)
            .unwrap_or(false)
        {
            std::fs::copy(&wal, side("-wal"))?;
        }
        Ok::<_, std::io::Error>(())
    })();
    if let Err(e) = copied {
        clean();
        return Err(format!("Could not copy the library: {e}"));
    }
    if stamp(v1_db) != before {
        clean();
        return Ok(None);
    }
    let result = Connection::open_with_flags(
        &copy,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .and_then(|conn| {
        conn.busy_timeout(std::time::Duration::from_secs(2))?;
        let check: String = conn.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
        if check != "ok" {
            return Ok(None);
        }
        read_v1(&conn, &|p| crate::paths::is_drive_path(p) && p.is_file()).map(Some)
    })
    .map_err(|e| format!("Could not read the Launched 1 library: {e}"));
    clean();
    Ok(result?.map(|lib| (lib, before)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The parts of the Launched 1 schema that the import reads.
    const V1_SCHEMA: &str = "
        CREATE TABLE games (id INTEGER PRIMARY KEY, key TEXT NOT NULL UNIQUE, title TEXT NOT NULL, user_title TEXT,
            favorite INTEGER NOT NULL DEFAULT 0, hidden INTEGER NOT NULL DEFAULT 0, description TEXT, developer TEXT,
            genres TEXT NOT NULL DEFAULT '', local_playtime_secs INTEGER NOT NULL DEFAULT 0,
            imported_playtime_secs INTEGER NOT NULL DEFAULT 0, last_played INTEGER, added_at INTEGER NOT NULL,
            cover_path TEXT, background_path TEXT, logo_path TEXT, user_cover TEXT, user_background TEXT, user_logo TEXT);
        CREATE TABLE installs (id INTEGER PRIMARY KEY, game_id INTEGER NOT NULL, platform TEXT NOT NULL,
            install_dir TEXT, launch_kind TEXT NOT NULL, launch_target TEXT NOT NULL, launch_args TEXT NOT NULL DEFAULT '',
            working_dir TEXT, size_bytes INTEGER, status TEXT NOT NULL DEFAULT 'confirmed',
            available INTEGER NOT NULL DEFAULT 1, is_default INTEGER NOT NULL DEFAULT 0,
            external_id TEXT, steam_appid INTEGER);
        CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
        CREATE TABLE tags (game_id INTEGER NOT NULL, tag TEXT NOT NULL, PRIMARY KEY(game_id, tag));
        CREATE TABLE collections (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE);
        CREATE TABLE collection_games (collection_id INTEGER NOT NULL, game_id INTEGER NOT NULL,
            PRIMARY KEY(collection_id, game_id));
        CREATE TABLE sessions (id INTEGER PRIMARY KEY, game_id INTEGER NOT NULL, install_id INTEGER,
            started_at INTEGER NOT NULL, ended_at INTEGER NOT NULL, secs INTEGER NOT NULL);
    ";

    fn fixture() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(V1_SCHEMA).unwrap();
        c.execute_batch(
            "INSERT INTO games(id,key,title,user_title,favorite,local_playtime_secs,imported_playtime_secs,last_played,added_at,
                               cover_path,user_cover,background_path,genres,developer)
             VALUES (1,'steam:10','Star Orchard',NULL,1,600,3000,1700000000,1,'C:/art/1/cover.jpg',NULL,'C:/art/1/bg.jpg','Action|RPG','Moth Works'),
                    (2,'std:pebble','pebble quest','Pebble Quest',0,0,0,NULL,2,'C:/art/2/cover.jpg','C:/user/2.png',NULL,'',''),
                    (3,'std:hidden','Hidden Thing',NULL,0,0,0,NULL,3,NULL,NULL,NULL,'',NULL),
                    (4,'std:review','Maybe Game',NULL,0,0,0,NULL,4,NULL,NULL,NULL,'',NULL),
                    (5,'emu:rom','Tiny Rom',NULL,0,0,0,0,5,'C:/missing/cover.jpg',NULL,NULL,'',NULL);
             UPDATE games SET hidden=1 WHERE id=3;
             INSERT INTO installs(game_id,platform,install_dir,launch_kind,launch_target,launch_args,working_dir,size_bytes,status,available,is_default)
             VALUES (1,'steam','D:/Steam/star','uri','steam://rungameid/10','',NULL,1000,'confirmed',1,1),
                    (2,'standalone','D:/Games/Old','exe','D:/Games/Old/old.exe','','',5,'confirmed',0,1),
                    (2,'standalone','D:/Games/Pebble','exe','D:/Games/Pebble/pebble.exe','-windowed',NULL,50,'confirmed',1,0),
                    (3,'standalone',NULL,'exe','D:/x.exe','',NULL,NULL,'confirmed',1,1),
                    (4,'standalone',NULL,'exe','D:/y.exe','',NULL,NULL,'review',1,1),
                    (5,'emulator',NULL,'exe','D:/Emu/emu.exe','\"D:/Roms/tiny rom.nds\"',NULL,NULL,'confirmed',1,1);
             UPDATE installs SET external_id='10', steam_appid=10 WHERE game_id=1;
             INSERT INTO settings(key,value) VALUES('settings','{\"display_name\":\"  Sam  \",\"theme\":\"Dark\",\"steamgriddb_key\":\"secret\",\"win_rect\":[1,2,3,4],\"library_platform_order\":[\"Xbox\",\"Standalone\"]}');
             INSERT INTO tags VALUES (1,'cozy'),(1,'co-op'),(2,'retro');
             INSERT INTO collections VALUES (1,'Weekend');
             INSERT INTO collection_games VALUES (1,1);
             INSERT INTO sessions(game_id,started_at,ended_at,secs) VALUES (1,1700000000,1700000600,600),(1,1690000000,1690000060,60),(2,0,0,0);",
        )
        .unwrap();
        c
    }

    fn art_ok(p: &Path) -> bool {
        !p.to_string_lossy().contains("missing")
    }

    #[test]
    fn reads_visible_confirmed_games() {
        let lib = read_v1(&fixture(), &art_ok).unwrap();
        let keys: Vec<_> = lib.games.iter().map(|g| g.key.as_str()).collect();
        assert_eq!(keys, ["steam:10", "std:pebble", "std:hidden", "emu:rom"]);
        assert!(lib.games[2].hidden && !lib.games[0].hidden);
        let lib = V1Library {
            games: lib.games.into_iter().filter(|g| !g.hidden).collect(),
            ..lib
        };
        assert_eq!(lib.display_name.as_deref(), Some("Sam"));

        let star = &lib.games[0];
        assert_eq!(star.playtime_secs, 3600);
        assert!(star.favorite);
        assert_eq!(star.last_played, Some(1_700_000_000));
        assert_eq!(star.install.launch_target, "steam://rungameid/10");
        assert_eq!(star.background.as_deref(), Some("C:/art/1/bg.jpg"));
        assert_eq!(star.developer.as_deref(), Some("Moth Works"));
        assert_eq!(star.install.external_id.as_deref(), Some("10"));
        assert_eq!(star.install.steam_appid, Some(10));
        assert_eq!(star.tags, ["co-op", "cozy"]);
        assert_eq!(star.collections, ["Weekend"]);
        assert_eq!(star.sessions.len(), 2);
        assert!(
            lib.games[1].sessions.is_empty(),
            "empty sessions are skipped"
        );
    }

    #[test]
    fn settings_are_kept_without_secrets() {
        let lib = read_v1(&fixture(), &art_ok).unwrap();
        let s = lib.settings.unwrap();
        assert_eq!(s["theme"], "Dark");
        assert_eq!(s["has_artwork_key"], true);
        // the Library's platform order is carried over as Launched 1 wrote it
        assert_eq!(
            s["library_platform_order"],
            serde_json::json!(["Xbox", "Standalone"])
        );
        assert!(s.get("steamgriddb_key").is_none());
        assert!(s.get("win_rect").is_none());
        assert!(!s.to_string().contains("secret"));
    }

    #[test]
    fn rekeyed_and_merged_games_keep_what_the_user_set() {
        let v1 = fixture();
        let mut store = Store::open_in_memory().unwrap();
        apply(&mut store, &read_v1(&v1, &art_ok).unwrap()).unwrap();
        let find = |store: &Store, t: &str| {
            store
                .games(false)
                .unwrap()
                .into_iter()
                .find(|g| g.title == t)
                .unwrap()
        };
        let star = find(&store, "Star Orchard");
        store.set_favorite(star.id, false).unwrap();
        store.mark_played(star.id, 1_800_000_000).unwrap();
        let pebble = find(&store, "Pebble Quest");
        store.set_favorite(pebble.id, true).unwrap();

        // Launched 1 re-keys both games
        v1.execute_batch(
            "UPDATE games SET key='steam:10:new' WHERE id=1;
             UPDATE games SET key='std:pebble2' WHERE id=2;",
        )
        .unwrap();
        let report = apply(&mut store, &read_v1(&v1, &art_ok).unwrap()).unwrap();
        assert_eq!(
            report.added, 0,
            "a new key for a known game is not a new game"
        );
        let star2 = find(&store, "Star Orchard");
        assert_eq!(star2.id, star.id);
        assert!(!star2.fav);
        assert_eq!(star2.last, Some(1_800_000_000));
        assert!(find(&store, "Pebble Quest").fav);
        assert_eq!(store.games(false).unwrap().len(), 3);
        assert_eq!(star2.tags, "co-op|cozy");
        assert_eq!(star2.cols, "Weekend");
    }

    #[test]
    fn changes_made_in_launched_2_survive_importing_again() {
        let v1 = fixture();
        let mut store = Store::open_in_memory().unwrap();
        apply(&mut store, &read_v1(&v1, &art_ok).unwrap()).unwrap();
        let id = |store: &Store, t: &str| {
            store
                .games(false)
                .unwrap()
                .into_iter()
                .find(|g| g.title == t)
                .unwrap()
                .id
        };
        let pebble = id(&store, "Pebble Quest");
        crate::custom::rename(&store, pebble, Some("Pebble Quest: Mine")).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let pic = dir.path().join("p.png");
        image::RgbImage::from_pixel(2, 3, image::Rgb([1, 2, 3]))
            .save(&pic)
            .unwrap();
        let cover = crate::custom::set_art(
            &store,
            dir.path(),
            pebble,
            crate::custom::ArtKind::Cover,
            &pic,
        )
        .unwrap();
        crate::custom::set_launch(&store, pebble, Some(("-mine", ""))).unwrap();
        crate::custom::set_labels(&store, pebble, false, &["mine".into()]).unwrap();
        crate::custom::set_labels(&store, pebble, true, &["Couch".into()]).unwrap();

        // Launched 1 changes the same things, then everything is imported again
        v1.execute_batch(
            "UPDATE games SET user_title='Pebble Quest DX', user_cover='C:/user/3.png' WHERE id=2;
             UPDATE installs SET launch_args='-theirs' WHERE game_id=2;
             INSERT INTO tags VALUES (2,'theirs');",
        )
        .unwrap();
        apply(&mut store, &read_v1(&v1, &art_ok).unwrap()).unwrap();
        {
            let tx = store.conn.transaction().unwrap();
            crate::library::sync_games(&tx).unwrap();
            tx.commit().unwrap();
        }

        let g = store
            .games(false)
            .unwrap()
            .into_iter()
            .find(|g| g.id == pebble)
            .unwrap();
        assert_eq!(g.title, "Pebble Quest: Mine");
        assert_eq!((g.tags.as_str(), g.cols.as_str()), ("mine", "Couch"));
        let art = store
            .art()
            .unwrap()
            .into_iter()
            .find(|a| a.id == pebble)
            .unwrap();
        assert_eq!(art.cover.as_deref(), Some(cover.as_path()));
        assert_eq!(store.launch_info(pebble).unwrap().unwrap().args, "-mine");

        // and resetting goes back to what Launched 1 has now
        crate::custom::rename(&store, pebble, None).unwrap();
        crate::custom::set_launch(&store, pebble, None).unwrap();
        assert_eq!(
            store.launch_info(pebble).unwrap().unwrap().title,
            "Pebble Quest DX"
        );
        assert_eq!(store.launch_info(pebble).unwrap().unwrap().args, "-theirs");
    }

    #[test]
    fn prefers_user_choices_and_available_installs() {
        let lib = read_v1(&fixture(), &art_ok).unwrap();
        let pebble = &lib.games[1];
        assert_eq!(pebble.title, "Pebble Quest");
        assert_eq!(pebble.cover.as_deref(), Some("C:/user/2.png"));
        assert_eq!(pebble.developer, None);
        // the default install is unavailable, so the available one wins (as in Launched 1)
        assert_eq!(pebble.install.launch_target, "D:/Games/Pebble/pebble.exe");
        assert_eq!(pebble.install.launch_args, "-windowed");
        assert!(pebble.install.available);
    }

    #[test]
    fn missing_art_and_zero_timestamps_are_dropped() {
        let lib = read_v1(&fixture(), &art_ok).unwrap();
        let rom = &lib.games[3];
        assert_eq!(rom.cover, None);
        assert_eq!(rom.last_played, None);
        assert_eq!(rom.install.launch_args, "\"D:/Roms/tiny rom.nds\"");
    }

    #[test]
    fn works_without_a_settings_table() {
        let c = fixture();
        c.execute_batch("DROP TABLE settings").unwrap();
        assert_eq!(read_v1(&c, &art_ok).unwrap().display_name, None);
    }

    fn steam_find(id: &str, title: &str, dir: &str) -> scan::Install {
        scan::Install {
            platform: scan::Platform::Steam,
            external_id: Some(id.into()),
            title: title.into(),
            install_dir: Some(std::path::PathBuf::from(dir)),
            launch: scan::Launch::exe(&Path::new(dir).join("game.exe"), ""),
            exe: None,
            size_bytes: None,
            size_source: None,
            confidence: 1.0,
            source: scan::Source::KnownFolder,
            tags: Vec::new(),
            cover: None,
        }
    }

    #[test]
    fn a_game_found_first_and_listed_by_launched_1_later_is_one_game() {
        let mut store = Store::open_in_memory().unwrap();
        crate::library::merge_scan(
            &mut store,
            &[steam_find("10", "Star Orchard", "D:\\Steam\\star")],
            1,
            &['D'],
            &|_| true,
        )
        .unwrap();
        let id = store.games(false).unwrap()[0].id;
        store.set_favorite(id, true).unwrap();
        apply(&mut store, &read_v1(&fixture(), &art_ok).unwrap()).unwrap();
        let stars: Vec<_> = store
            .games(false)
            .unwrap()
            .into_iter()
            .filter(|g| g.title == "Star Orchard")
            .collect();
        assert_eq!(stars.len(), 1);
        assert_eq!(stars[0].id, id, "the same game, with what the user set");
        assert!(stars[0].fav);
    }

    #[test]
    fn a_turned_down_game_stays_out_when_launched_1_lists_it() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .conn
            .execute("INSERT INTO decisions VALUES('steam:10','rejected')", [])
            .unwrap();
        apply(&mut store, &read_v1(&fixture(), &art_ok).unwrap()).unwrap();
        assert!(store
            .games(false)
            .unwrap()
            .iter()
            .all(|g| g.title != "Star Orchard"));
    }

    #[test]
    fn games_started_the_same_way_each_keep_their_install() {
        let v1 = fixture();
        v1.execute_batch(
            "INSERT INTO games(id,key,title,added_at) VALUES (6,'std:twin','Twin',6);
             INSERT INTO installs(game_id,platform,install_dir,launch_kind,launch_target,status,available,is_default)
             VALUES (6,'standalone',NULL,'exe','D:/x.exe','confirmed',1,1);",
        )
        .unwrap();
        let mut store = Store::open_in_memory().unwrap();
        apply(&mut store, &read_v1(&v1, &art_ok).unwrap()).unwrap();
        let per_game: i64 = store
            .conn
            .query_row(
                "SELECT COUNT(DISTINCT game_id) FROM installs WHERE launch_target='D:/x.exe'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(per_game, 2);
        // and a second import changes nothing
        apply(&mut store, &read_v1(&v1, &art_ok).unwrap()).unwrap();
        let rows: i64 = store
            .conn
            .query_row(
                "SELECT COUNT(*) FROM installs WHERE launch_target='D:/x.exe'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(rows, 2);
    }

    #[test]
    fn reimport_keeps_what_launched_2_owns() {
        let v1 = fixture();
        let mut store = Store::open_in_memory().unwrap();
        let first = apply(&mut store, &read_v1(&v1, &art_ok).unwrap()).unwrap();
        assert_eq!(first, Report { games: 4, added: 4 });
        assert_eq!(
            store.games(true).unwrap().len(),
            1,
            "hidden in Launched 1, hidden here"
        );
        assert_eq!(
            store.meta("v1_display_name").unwrap().as_deref(),
            Some("Sam")
        );

        let games = store.games(false).unwrap();
        let star = games.iter().find(|g| g.title == "Star Orchard").unwrap();
        assert!(star.fav && star.cover && star.bg && !star.logo);
        let pebble = games.iter().find(|g| g.title == "Pebble Quest").unwrap().id;
        store.remove(pebble).unwrap();
        let hidden = store.games(true).unwrap()[0].id;
        store.set_hidden(hidden, false).unwrap();
        // changed in Launched 2
        store.set_favorite(star.id, false).unwrap();
        store.mark_played(star.id, 1_800_000_000).unwrap();

        // changed in Launched 1: more playtime, one game uninstalled
        v1.execute_batch(
            "UPDATE games SET local_playtime_secs=4600 WHERE id=1;
             UPDATE installs SET status='rejected' WHERE game_id=5;",
        )
        .unwrap();
        let again = apply(&mut store, &read_v1(&v1, &art_ok).unwrap()).unwrap();
        assert_eq!(again, Report { games: 3, added: 0 });

        let games = store.games(false).unwrap();
        let titles: Vec<_> = games.iter().map(|g| g.title.as_str()).collect();
        // removed stays removed, unhidden stays shown, uninstalled disappears
        assert_eq!(titles, ["Star Orchard", "Hidden Thing"]);
        let star = games.iter().find(|g| g.title == "Star Orchard").unwrap();
        assert!(
            !star.fav,
            "a favourite changed in Launched 2 must survive re-import"
        );
        assert_eq!(star.last, Some(1_800_000_000));
        // launcher hours (3000) and recorded sessions overlap; the larger one stands
        assert_eq!(star.secs, 3000);

        let launch = store.launch_info(star.id).unwrap().unwrap();
        assert_eq!(launch.kind, "uri");
        assert!(store.launch_info(999).unwrap().is_none());
    }

    #[test]
    fn snapshot_reads_without_touching_the_original() {
        let dir = tempfile::tempdir().unwrap();
        let v1_dir = dir.path().join("v1");
        std::fs::create_dir_all(&v1_dir).unwrap();
        let v1_db = v1_dir.join("library.db");
        {
            let c = Connection::open(&v1_db).unwrap();
            c.execute_batch(V1_SCHEMA).unwrap();
            c.execute_batch(
                "PRAGMA journal_mode=WAL;
                 INSERT INTO games(id,key,title,added_at) VALUES(1,'k','Lone Game',1);
                 INSERT INTO installs(game_id,platform,launch_kind,launch_target,is_default)
                 VALUES(1,'steam','uri','steam://rungameid/1',1);",
            )
            .unwrap();
        }
        let before = std::fs::read(&v1_db).unwrap();
        let listing = |d: &Path| {
            let mut v: Vec<_> = std::fs::read_dir(d)
                .unwrap()
                .map(|e| e.unwrap().file_name())
                .collect();
            v.sort();
            v
        };
        let files_before = listing(&v1_dir);

        let (lib, read_stamp) = read_snapshot(&v1_db, &dir.path().join("work")).unwrap();
        assert_eq!(lib.games.len(), 1);
        assert_eq!(lib.games[0].title, "Lone Game");
        assert_eq!(read_stamp, stamp(&v1_db));

        assert_eq!(std::fs::read(&v1_db).unwrap(), before);
        assert_eq!(listing(&v1_dir), files_before);
        assert!(listing(&dir.path().join("work")).is_empty());
    }

    #[test]
    fn snapshot_sees_writes_still_in_the_log_of_an_open_library() {
        let dir = tempfile::tempdir().unwrap();
        let v1_db = dir.path().join("library.db");
        // Launched 1 running: its connection stays open and recent writes sit in the -wal
        let live = Connection::open(&v1_db).unwrap();
        live.execute_batch(V1_SCHEMA).unwrap();
        live.execute_batch(
            "PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0;
             INSERT INTO games(id,key,title,added_at) VALUES(1,'k','Open Game',1);
             INSERT INTO installs(game_id,platform,launch_kind,launch_target,is_default)
             VALUES(1,'steam','uri','steam://rungameid/1',1);",
        )
        .unwrap();
        assert!(
            std::fs::metadata(with_suffix(&v1_db, "-wal"))
                .unwrap()
                .len()
                > 0
        );
        let (lib, _) = read_snapshot(&v1_db, &dir.path().join("work")).unwrap();
        assert_eq!(lib.games.len(), 1);
        assert_eq!(lib.games[0].title, "Open Game");
        live.execute("UPDATE games SET title='Renamed' WHERE id=1", [])
            .unwrap();
        let (lib, _) = read_snapshot(&v1_db, &dir.path().join("work")).unwrap();
        assert_eq!(lib.games[0].title, "Renamed");
    }

    #[test]
    fn a_damaged_copy_is_not_imported() {
        let dir = tempfile::tempdir().unwrap();
        let v1_db = dir.path().join("library.db");
        std::fs::write(
            &v1_db,
            b"SQLite format 3\0 but nothing else that makes sense",
        )
        .unwrap();
        assert!(read_snapshot(&v1_db, &dir.path().join("work")).is_err());
    }
}
