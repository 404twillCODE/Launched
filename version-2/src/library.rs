//! Installs: every copy of a game on this PC, whether Launched 1 recorded it or Launched 2
//! found it itself, and keeping the games list in step with them.
//!
//! A game is one row in `games`; its copies are rows in `installs`, keyed by the same
//! identity the search uses ([`scan::Install::key`]). What the user decided (hidden,
//! removed, favourites, history) lives on the game, so finding a copy again never undoes it.

use crate::paths::is_drive_path;
use crate::store::{CopyRow, LaunchRow, Store};
use rusqlite::{params, OptionalExtension, Transaction};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Launched 1 named two platforms differently from the search.
pub fn platform_id(p: &str) -> &str {
    match p {
        "goggalaxy" | "gog-galaxy" => "gog",
        "amazon-games" | "amazongames" => "amazon",
        other => other,
    }
}

/// The search's identity for an install: `platform:id`, or `platform:folder` (or the launch
/// target) when the platform has no id for it.
pub fn install_key(
    platform: &str,
    external_id: Option<&str>,
    dir: Option<&str>,
    target: &str,
) -> String {
    let p = platform_id(platform);
    match external_id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(id) => format!("{p}:{}", id.to_lowercase()),
        None => {
            let place = dir
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|d| scan::dir_key(Path::new(d)))
                .unwrap_or_else(|| target.to_lowercase());
            format!("{p}:{place}")
        }
    }
}

fn folder_key(dir: Option<&str>) -> Option<String> {
    dir.map(str::trim)
        .filter(|d| !d.is_empty() && is_drive_path(Path::new(d)))
        .map(|d| scan::dir_key(Path::new(d)))
}

/// A game to watch for: its id, folders and program files.
pub type WatchEntry = (i64, Vec<PathBuf>, Vec<PathBuf>);
type WatchRow = (
    i64,
    Option<bool>,
    String,
    String,
    Option<String>,
    String,
    String,
    Option<String>,
);

/// What one pass of the search changed.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Merged {
    pub added: usize,
    pub updated: usize,
    pub gone: usize,
}

/// Folds a search result into the library. Only confident finds are used; anything the
/// user removed or rejected stays out. Afterwards installs whose files are gone from a
/// connected drive are marked gone, and those on a drive that is not connected are marked
/// unavailable (never removed).
pub fn merge_scan(
    store: &mut Store,
    found: &[scan::Install],
    now: i64,
    drives: &[char],
    exists: &dyn Fn(&Path) -> bool,
) -> rusqlite::Result<Merged> {
    let tx = store.conn.transaction()?;
    let mut out = Merged::default();
    let rejected: HashSet<String> = tx
        .prepare("SELECT key FROM decisions WHERE verdict='rejected'")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    // folders the user turned down: a new find in, or around, one of them stays out too
    let rejected_dirs: Vec<String> = rejected
        .iter()
        .filter_map(|k| k.split_once(':').map(|(_, p)| p))
        .filter(|p| p.len() > 3 && p.get(1..3) == Some(":\\"))
        .map(str::to_string)
        .collect();
    let near_rejected = |k: &str| {
        rejected_dirs.iter().any(|r| {
            r == k
                || r.strip_prefix(k).is_some_and(|t| t.starts_with('\\'))
                || k.strip_prefix(r.as_str())
                    .is_some_and(|t| t.starts_with('\\'))
        })
    };
    // where the library already keeps games: folder and platform id -> game
    let mut by_dir: HashMap<String, i64> = HashMap::new();
    let mut by_id: HashMap<(String, String), i64> = HashMap::new();
    {
        let mut st = tx.prepare("SELECT game_id,platform,install_dir,external_id FROM installs")?;
        let rows = st.query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, Option<String>>(3)?,
            ))
        })?;
        for row in rows {
            let (game, platform, dir, ext) = row?;
            if let Some(k) = folder_key(dir.as_deref()) {
                by_dir.entry(k).or_insert(game);
            }
            if let Some(e) = ext.filter(|e| !e.trim().is_empty()) {
                by_id
                    .entry((platform_id(&platform).to_string(), e.to_lowercase()))
                    .or_insert(game);
            }
        }
    }
    let mut seen: HashSet<String> = HashSet::new();
    for inst in found {
        if inst.confidence < scan::CONFIRM_THRESHOLD {
            continue;
        }
        let key = inst.key();
        if rejected.contains(&key) || !seen.insert(key.clone()) {
            continue;
        }
        let dir = inst
            .install_dir
            .as_ref()
            .map(|d| d.to_string_lossy().into_owned());
        let kind = match inst.launch.kind {
            scan::LaunchKind::Uri => "uri",
            scan::LaunchKind::Exe => "exe",
        };
        let exe = inst.exe.as_ref().map(|e| e.to_string_lossy().into_owned());
        let steam = (inst.platform == scan::Platform::Steam)
            .then(|| inst.external_id.as_deref()?.parse::<i64>().ok())
            .flatten();
        let size = inst.size_bytes.and_then(|b| i64::try_from(b).ok());
        let platform = inst.platform.id();
        let existing: Option<(i64, String, bool)> = tx
            .query_row(
                "SELECT i.id,i.origin,g.removed FROM installs i JOIN games g ON g.id=i.game_id WHERE i.key=?1",
                [&key],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        if let Some((id, origin, removed)) = existing {
            if removed {
                continue;
            }
            // Launched 1's record keeps the launch details the user may have changed
            tx.execute(
                "UPDATE installs SET install_dir=COALESCE(?2,install_dir), exe=COALESCE(?3,exe),
                    size_bytes=COALESCE(?4,size_bytes), available=1, gone=0, seen_at=?5,
                    launch_kind=CASE WHEN ?6 THEN ?7 ELSE launch_kind END,
                    launch_target=CASE WHEN ?6 THEN ?8 ELSE launch_target END,
                    launch_args=CASE WHEN ?6 THEN ?9 ELSE launch_args END
                 WHERE id=?1",
                params![
                    id,
                    dir,
                    exe,
                    size,
                    now,
                    origin == "scan",
                    kind,
                    inst.launch.target,
                    inst.launch.args
                ],
            )?;
            out.updated += 1;
            continue;
        }
        let game = inst
            .external_id
            .as_ref()
            .and_then(|e| by_id.get(&(platform.to_string(), e.to_lowercase())))
            .or_else(|| folder_key(dir.as_deref()).and_then(|k| by_dir.get(&k)))
            .copied();
        let game = match game {
            Some(g) => {
                let removed: bool =
                    tx.query_row("SELECT removed FROM games WHERE id=?1", [g], |r| r.get(0))?;
                if removed {
                    continue;
                }
                g
            }
            None if folder_key(dir.as_deref()).is_some_and(|k| near_rejected(&k)) => continue,
            None => {
                let row: Option<(i64, bool)> = tx
                    .query_row(
                        "INSERT INTO games(source,title,platform,launch_kind,launch_target,launch_args,
                            install_dir,external_id,steam_appid,size_bytes,added_at,available,present)
                         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,1,1)
                         ON CONFLICT(source) DO UPDATE SET present=1
                         RETURNING id,removed",
                        params![
                            format!("scan:{key}"),
                            inst.title,
                            platform,
                            kind,
                            inst.launch.target,
                            inst.launch.args,
                            dir,
                            inst.external_id,
                            steam,
                            size,
                            now
                        ],
                        |r| Ok((r.get(0)?, r.get(1)?)),
                    )
                    .optional()?;
                match row {
                    Some((id, false)) => {
                        out.added += 1;
                        id
                    }
                    _ => continue,
                }
            }
        };
        tx.execute(
            "INSERT INTO installs(key,game_id,platform,title,install_dir,launch_kind,launch_target,
                launch_args,exe,external_id,steam_appid,size_bytes,available,origin,seen_at)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,1,'scan',?13)",
            params![
                key,
                game,
                platform,
                inst.title,
                dir,
                kind,
                inst.launch.target,
                inst.launch.args,
                exe,
                inst.external_id,
                steam,
                size,
                now
            ],
        )?;
        if let Some(k) = folder_key(dir.as_deref()) {
            by_dir.entry(k).or_insert(game);
        }
    }
    out.gone = check_files(&tx, drives, exists)?;
    sync_games(&tx)?;
    // box art a frontend keeps next to its games (ROM media folders); a cover already there wins
    for inst in found {
        let Some(cover) = &inst.cover else { continue };
        tx.execute(
            "UPDATE games SET cover=?1 WHERE cover IS NULL AND removed=0
               AND id=(SELECT game_id FROM installs WHERE key=?2)",
            params![cover.to_string_lossy(), inst.key()],
        )?;
    }
    tx.commit()?;
    Ok(out)
}

/// Installs on a drive that is not connected become unavailable; installs whose folder is
/// gone from a connected drive are gone.
fn check_files(
    tx: &Transaction,
    drives: &[char],
    exists: &dyn Fn(&Path) -> bool,
) -> rusqlite::Result<usize> {
    let rows: Vec<(i64, Option<String>)> = tx
        .prepare("SELECT id,install_dir FROM installs WHERE gone=0")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut gone = 0;
    for (id, dir) in rows {
        let Some(dir) = dir.filter(|d| is_drive_path(Path::new(d))) else {
            continue;
        };
        let letter = dir.chars().next().map(|c| c.to_ascii_uppercase());
        if letter.is_some_and(|l| !drives.contains(&l)) {
            tx.execute("UPDATE installs SET available=0 WHERE id=?1", [id])?;
        } else if !exists(Path::new(&dir)) {
            tx.execute("UPDATE installs SET available=0, gone=1 WHERE id=?1", [id])?;
            gone += 1;
        } else {
            tx.execute("UPDATE installs SET available=1 WHERE id=?1", [id])?;
        }
    }
    Ok(gone)
}

/// Keeps each game's row in step with its installs: listed while any copy is left,
/// available while any copy is, and started from a copy that is still there.
pub fn sync_games(tx: &Transaction) -> rusqlite::Result<()> {
    tx.execute_batch(
        "UPDATE games SET
            present = EXISTS(SELECT 1 FROM installs i WHERE i.game_id=games.id AND i.gone=0),
            available = EXISTS(SELECT 1 FROM installs i WHERE i.game_id=games.id AND i.gone=0 AND i.available=1)
         WHERE EXISTS(SELECT 1 FROM installs i WHERE i.game_id=games.id);
         UPDATE games SET present=0
         WHERE source LIKE 'scan:%' AND NOT EXISTS(SELECT 1 FROM installs i WHERE i.game_id=games.id);
         UPDATE games SET
            install_dir=b.install_dir, launch_kind=b.launch_kind, launch_target=b.launch_target,
            launch_args=b.launch_args, working_dir=b.working_dir, external_id=b.external_id,
            steam_appid=b.steam_appid, platform=b.platform
         FROM (SELECT game_id, install_dir, launch_kind, launch_target, launch_args, working_dir,
                      external_id, steam_appid, platform,
                      ROW_NUMBER() OVER (PARTITION BY game_id
                          ORDER BY available DESC, is_default DESC, origin='v1' DESC, id) AS n
               FROM installs WHERE gone=0) b
         WHERE b.game_id=games.id AND b.n=1
           AND NOT EXISTS(SELECT 1 FROM installs i WHERE i.game_id=games.id AND i.gone=0
                          AND i.launch_target=games.launch_target AND (i.available=1 OR games.available=0));",
    )
}

/// Remembers that the user removed a game, so no search ever adds it back.
pub fn reject_game(store: &Store, game: i64) -> rusqlite::Result<()> {
    store.conn.execute(
        "INSERT OR REPLACE INTO decisions(key,verdict) SELECT key,'rejected' FROM installs WHERE game_id=?1",
        [game],
    )?;
    Ok(())
}

/// One install, as the uninstaller planner and the Free up space view need it.
#[derive(Debug, Clone)]
pub struct InstallRow {
    pub id: i64,
    pub game_id: i64,
    /// The name shown to the user: their own name for the game, if they gave it one.
    /// `game.title` keeps the launcher's name, which uninstallers are matched by.
    pub title: String,
    pub game: space::uninstall::GameRef,
    pub last_played: Option<i64>,
    pub added_at: Option<i64>,
    pub available: bool,
}

impl Store {
    /// Installs still on this PC, of games still listed.
    pub fn installs(&self) -> rusqlite::Result<Vec<InstallRow>> {
        let mut st = self.conn.prepare(
            "SELECT i.id,i.game_id,g.title,i.platform,i.install_dir,i.launch_kind,i.launch_target,
                    i.external_id,i.steam_appid,g.last_played,g.added_at,i.available,
                    COALESCE(g.user_title,g.title)
             FROM installs i JOIN games g ON g.id=i.game_id
             WHERE i.gone=0 AND g.removed=0 AND g.present=1 ORDER BY i.game_id,i.id",
        )?;
        let rows = st.query_map([], |r| {
            Ok(InstallRow {
                id: r.get(0)?,
                game_id: r.get(1)?,
                title: r.get(12)?,
                game: space::uninstall::GameRef {
                    title: r.get(2)?,
                    platform: platform_id(&r.get::<_, String>(3)?).to_string(),
                    install_dir: r
                        .get::<_, Option<String>>(4)?
                        .filter(|s| !s.trim().is_empty()),
                    launch_kind: r.get(5)?,
                    launch_target: r.get(6)?,
                    external_id: r
                        .get::<_, Option<String>>(7)?
                        .filter(|s| !s.trim().is_empty()),
                    steam_appid: r.get(8)?,
                },
                last_played: r.get::<_, Option<i64>>(9)?.filter(|t| *t > 0),
                added_at: r.get::<_, Option<i64>>(10)?.filter(|t| *t > 0),
                available: r.get(11)?,
            })
        })?;
        rows.collect()
    }

    /// A game's copies that are still installed, the one Play starts first.
    pub fn copies(&self, game: i64) -> rusqlite::Result<Vec<CopyRow>> {
        let main = self.main_install(game)?;
        let mut st = self.conn.prepare(
            "SELECT id,platform,install_dir,available FROM installs
             WHERE game_id=?1 AND gone=0 ORDER BY id",
        )?;
        let mut list = st
            .query_map([game], |r| {
                let id: i64 = r.get(0)?;
                Ok(CopyRow {
                    id,
                    platform: r.get(1)?,
                    dir: r.get(2)?,
                    available: r.get(3)?,
                    main: Some(id) == main,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        list.sort_by_key(|c| !c.main);
        Ok(list)
    }

    /// How to start one particular copy (the game's own launch options stay with Play).
    pub fn copy_launch(&self, game: i64, install: i64) -> rusqlite::Result<Option<LaunchRow>> {
        self.conn
            .query_row(
                "SELECT COALESCE(g.user_title,g.title),i.launch_kind,i.launch_target,i.launch_args,
                        i.working_dir,i.available
                 FROM installs i JOIN games g ON g.id=i.game_id
                 WHERE i.id=?2 AND i.game_id=?1 AND i.gone=0 AND g.removed=0",
                params![game, install],
                |r| {
                    Ok(LaunchRow {
                        title: r.get(0)?,
                        kind: r.get(1)?,
                        target: r.get(2)?,
                        args: r.get(3)?,
                        working_dir: r.get::<_, Option<String>>(4)?.filter(|w| !w.is_empty()),
                        available: r.get(5)?,
                    })
                },
            )
            .optional()
    }

    /// Makes one copy the one Play starts, as Launched 1's "Make default" did.
    pub fn make_default(&mut self, game: i64, install: i64) -> rusqlite::Result<bool> {
        let tx = self.conn.transaction()?;
        let n = tx.execute(
            "UPDATE games SET install_dir=i.install_dir, launch_kind=i.launch_kind,
                    launch_target=i.launch_target, launch_args=i.launch_args,
                    working_dir=i.working_dir, external_id=i.external_id,
                    steam_appid=i.steam_appid, platform=i.platform
             FROM installs i WHERE i.id=?2 AND i.game_id=?1 AND i.gone=0 AND games.id=?1",
            params![game, install],
        )?;
        if n == 1 {
            tx.execute(
                "UPDATE installs SET is_default=(id=?2) WHERE game_id=?1",
                params![game, install],
            )?;
        }
        tx.commit()?;
        Ok(n == 1)
    }

    /// The install a game is started from (the one its row copies).
    pub fn main_install(&self, game: i64) -> rusqlite::Result<Option<i64>> {
        self.conn
            .query_row(
                "SELECT i.id FROM installs i JOIN games g ON g.id=i.game_id
                 WHERE i.game_id=?1 AND i.gone=0
                 ORDER BY i.launch_target=g.launch_target DESC, i.available DESC, i.is_default DESC, i.id LIMIT 1",
                [game],
                |r| r.get(0),
            )
            .optional()
    }

    /// An uninstalled copy: the game stays listed while another copy is left.
    pub fn mark_gone(&mut self, install: i64) -> rusqlite::Result<()> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "UPDATE installs SET gone=1, available=0 WHERE id=?1",
            [install],
        )?;
        sync_games(&tx)?;
        tx.commit()
    }

    pub fn stored_sizes(&self) -> rusqlite::Result<HashMap<String, space::size::Stored>> {
        let mut st = self
            .conn
            .prepare("SELECT path,bytes,measured_at,complete FROM sizes")?;
        let rows = st.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                space::size::Stored {
                    bytes: r
                        .get::<_, Option<i64>>(1)?
                        .and_then(|b| u64::try_from(b).ok()),
                    measured_at: r.get(2)?,
                    complete: r.get(3)?,
                },
            ))
        })?;
        rows.collect()
    }

    pub fn store_size(
        &self,
        path: &str,
        bytes: Option<u64>,
        at: i64,
        complete: bool,
    ) -> rusqlite::Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO sizes(path,bytes,measured_at,complete) VALUES(?1,?2,?3,?4)",
            params![
                path,
                bytes.and_then(|b| i64::try_from(b).ok()),
                at,
                complete
            ],
        )?;
        Ok(())
    }

    /// Adds a program the user picked. Returns the game, or the one that already has it.
    pub fn add_program(
        &mut self,
        exe: &Path,
        title: &str,
        now: i64,
    ) -> rusqlite::Result<(i64, bool)> {
        let dir = exe.parent().map(|d| d.to_string_lossy().into_owned());
        let target = exe.to_string_lossy().into_owned();
        let key = install_key("manual", None, None, &target);
        let tx = self.conn.transaction()?;
        let had: Option<(i64, bool)> = tx
            .query_row(
                "SELECT g.id,g.removed FROM installs i JOIN games g ON g.id=i.game_id WHERE i.key=?1",
                [&key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((id, removed)) = had {
            // adding by hand is the user changing their mind about a removed game
            tx.execute("UPDATE games SET removed=0, hidden=0 WHERE id=?1", [id])?;
            tx.execute(
                "UPDATE installs SET gone=0, available=1 WHERE key=?1",
                [&key],
            )?;
            tx.execute("DELETE FROM decisions WHERE key=?1", [&key])?;
            sync_games(&tx)?;
            tx.commit()?;
            return Ok((id, !removed));
        }
        let id: i64 = tx.query_row(
            "INSERT INTO games(source,title,platform,launch_kind,launch_target,install_dir,added_at,available,present)
             VALUES(?1,?2,'manual','exe',?3,?4,?5,1,1)
             ON CONFLICT(source) DO UPDATE SET removed=0, present=1 RETURNING id",
            params![format!("manual:{key}"), title, target, dir, now],
            |r| r.get(0),
        )?;
        tx.execute(
            "INSERT INTO installs(key,game_id,platform,title,install_dir,launch_kind,launch_target,exe,origin,seen_at)
             VALUES(?1,?2,'manual',?3,?4,'exe',?5,?5,'manual',?6)",
            params![key, id, title, dir, target, now],
        )?;
        tx.execute("DELETE FROM decisions WHERE key=?1", [&key])?;
        tx.commit()?;
        Ok((id, false))
    }

    /// Where each game lives, for recording play time. Emulated games share their
    /// emulator, and a folder shared by several games or holding a launcher would count
    /// one program for many games, so those are left out.
    pub fn watch_list(
        &self,
        launcher_dirs: &[String],
        tracked: &dyn Fn(i64, Option<bool>, &str) -> bool,
    ) -> rusqlite::Result<Vec<WatchEntry>> {
        let mut st = self.conn.prepare(
            "SELECT g.id,g.track,g.genres,i.platform,i.install_dir,i.launch_kind,i.launch_target,i.exe
             FROM installs i JOIN games g ON g.id=i.game_id
             WHERE i.gone=0 AND g.removed=0 AND g.present=1",
        )?;
        let rows: Vec<WatchRow> = st
            .query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut owners: HashMap<String, HashSet<i64>> = HashMap::new();
        for r in &rows {
            if let Some(k) = folder_key(r.4.as_deref()) {
                owners.entry(k).or_default().insert(r.0);
            }
        }
        let mut out: HashMap<i64, (Vec<PathBuf>, Vec<PathBuf>)> = HashMap::new();
        for (id, track, genres, platform, dir, kind, target, exe) in rows {
            if platform == "emulator" || !tracked(id, track, &genres) {
                continue;
            }
            let entry = out.entry(id).or_default();
            let mut inside = None;
            if let Some(k) = folder_key(dir.as_deref()) {
                let shared = owners.iter().any(|(o, games)| {
                    (o == &k && games.len() > 1)
                        || (o != &k && space::paths::within(o, &k) && !games.contains(&id))
                });
                let root = space::paths::is_drive_root(&k);
                let launcher = launcher_dirs
                    .iter()
                    .any(|l| space::paths::within(l, &k) || l == &k);
                if !shared && !root && !launcher {
                    entry.0.push(PathBuf::from(dir.clone().unwrap_or_default()));
                    inside = Some(k);
                }
            }
            for program in [exe, (kind == "exe").then_some(target)]
                .into_iter()
                .flatten()
            {
                let p = PathBuf::from(&program);
                if !is_drive_path(&p) {
                    continue;
                }
                let pk = scan::dir_key(&p);
                if inside
                    .as_ref()
                    .is_some_and(|k| space::paths::within(&pk, k))
                {
                    continue;
                }
                if !entry.1.contains(&p) {
                    entry.1.push(p);
                }
            }
        }
        Ok(out
            .into_iter()
            .filter(|(_, (d, e))| !d.is_empty() || !e.is_empty())
            .map(|(id, (d, e))| (id, d, e))
            .collect())
    }
}

/// Programs that run all the time rather than being played (wallpaper engines, frame
/// generators, recording tools). Their time is not recorded unless the user asks.
pub fn tracked_by_default(genres: &str) -> bool {
    const TOOLS: &[&str] = &[
        "utilities",
        "software",
        "animation & modeling",
        "design & illustration",
        "photo editing",
        "video production",
        "audio production",
        "web publishing",
        "software training",
        "game development",
    ];
    !genres
        .split(['|', ','])
        .map(|g| g.trim().to_lowercase())
        .any(|g| TOOLS.contains(&g.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_game_with_two_copies_starts_either_and_remembers_the_default() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .conn
            .execute_batch(
                "INSERT INTO games(id,source,title,platform,launch_kind,launch_target)
                   VALUES(1,'a','Made-up Game','steam','url','steam://rungameid/1');
                 INSERT INTO installs(id,key,game_id,platform,title,launch_kind,launch_target,origin)
                   VALUES(10,'s',1,'steam','Made-up Game','url','steam://rungameid/1','v2'),
                         (11,'e',1,'epic','Made-up Game','exe','D:\\Epic\\game.exe','v2'),
                         (12,'x',1,'xbox','Made-up Game','exe','E:\\gone.exe','v2');
                 UPDATE installs SET gone=1 WHERE id=12;",
            )
            .unwrap();
        let copies = store.copies(1).unwrap();
        assert_eq!(
            copies.iter().map(|c| c.id).collect::<Vec<_>>(),
            vec![10, 11]
        );
        assert!(copies[0].main && !copies[1].main);
        let epic = store.copy_launch(1, 11).unwrap().unwrap();
        assert_eq!(epic.target, "D:\\Epic\\game.exe");
        // a copy of another game, or one that is gone, is never started
        assert!(store.copy_launch(2, 11).unwrap().is_none());
        assert!(store.copy_launch(1, 12).unwrap().is_none());
        assert!(store.make_default(1, 11).unwrap());
        assert_eq!(
            store.launch_info(1).unwrap().unwrap().target,
            "D:\\Epic\\game.exe"
        );
        assert_eq!(store.copies(1).unwrap()[0].id, 11);
        // a later search keeps the chosen copy
        let tx = store.conn.transaction().unwrap();
        sync_games(&tx).unwrap();
        tx.commit().unwrap();
        assert_eq!(
            store.launch_info(1).unwrap().unwrap().target,
            "D:\\Epic\\game.exe"
        );
        assert!(!store.make_default(1, 12).unwrap());
    }

    fn found(platform: scan::Platform, id: Option<&str>, title: &str, dir: &str) -> scan::Install {
        scan::Install {
            platform,
            external_id: id.map(str::to_string),
            title: title.into(),
            install_dir: Some(PathBuf::from(dir)),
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

    fn v1_game(
        store: &Store,
        key: &str,
        title: &str,
        platform: &str,
        ext: Option<&str>,
        dir: &str,
    ) -> i64 {
        store
            .conn
            .execute(
                "INSERT INTO games(source,title,platform,launch_kind,launch_target,install_dir,external_id,favorite)
                 VALUES(?1,?2,?3,'exe',?4,?5,?6,1)",
                params![format!("v1:{key}"), title, platform, format!("{dir}\\game.exe"), dir, ext],
            )
            .unwrap();
        let id = store.conn.last_insert_rowid();
        store
            .conn
            .execute(
                "INSERT INTO installs(key,game_id,platform,title,install_dir,launch_kind,launch_target,external_id,origin)
                 VALUES(?1,?2,?3,?4,?5,'exe',?6,?7,'v1')",
                params![install_key(platform, ext, Some(dir), ""), id, platform, title, dir, format!("{dir}\\game.exe"), ext],
            )
            .unwrap();
        id
    }

    fn count(store: &Store, sql: &str) -> i64 {
        store.conn.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn keys_match_the_search() {
        let i = found(scan::Platform::Steam, Some("ABC"), "A", "D:\\Games\\A\\");
        assert_eq!(install_key("steam", Some("abc"), None, ""), i.key());
        let j = found(scan::Platform::Standalone, None, "B", "D:/Games/B");
        assert_eq!(
            install_key("standalone", None, Some("D:\\Games\\B"), "x"),
            j.key()
        );
        assert_eq!(install_key("goggalaxy", Some("1"), None, ""), "gog:1");
    }

    #[test]
    fn finds_join_existing_games_without_duplicates_or_lost_choices() {
        let mut store = Store::open_in_memory().unwrap();
        let a = v1_game(&store, "a", "Alpha", "steam", Some("10"), "D:\\S\\Alpha");
        let b = v1_game(&store, "b", "Beta", "standalone", None, "D:\\G\\Beta");
        store.set_hidden(b, true).unwrap();
        let r = v1_game(&store, "r", "Removed", "standalone", None, "D:\\G\\Removed");
        store.remove(r).unwrap();
        reject_game(&store, r).unwrap();
        let all = [
            found(scan::Platform::Steam, Some("10"), "Alpha", "D:\\S\\Alpha"),
            // Beta found by another method with the same folder
            found(scan::Platform::Standalone, None, "Beta", "d:\\g\\beta\\"),
            found(
                scan::Platform::Standalone,
                None,
                "Removed",
                "D:\\G\\Removed",
            ),
            found(
                scan::Platform::Epic,
                Some("Gamma"),
                "Gamma",
                "E:\\Epic\\Gamma",
            ),
            scan::Install {
                confidence: 0.5,
                ..found(scan::Platform::Standalone, None, "Maybe", "D:\\G\\Maybe")
            },
        ];
        let m = merge_scan(&mut store, &all, 100, &['D', 'E'], &|_| true).unwrap();
        assert_eq!(m.added, 1, "only Gamma is new");
        assert_eq!(
            count(&store, "SELECT COUNT(*) FROM games WHERE removed=0"),
            3
        );
        assert!(
            store.games(true).unwrap().iter().any(|g| g.id == b),
            "Beta stays hidden"
        );
        assert!(store
            .games(false)
            .unwrap()
            .iter()
            .any(|g| g.id == a && g.fav));
        assert_eq!(
            count(&store, "SELECT COUNT(*) FROM games WHERE title='Maybe'"),
            0
        );
        // again: nothing new
        let m = merge_scan(&mut store, &all, 200, &['D', 'E'], &|_| true).unwrap();
        assert_eq!(m.added, 0);
    }

    #[test]
    fn unplugged_drives_make_games_unavailable_and_missing_folders_gone() {
        let mut store = Store::open_in_memory().unwrap();
        let a = v1_game(&store, "a", "Alpha", "standalone", None, "E:\\G\\Alpha");
        let b = v1_game(&store, "b", "Beta", "standalone", None, "D:\\G\\Beta");
        merge_scan(&mut store, &[], 1, &['D'], &|_| false).unwrap();
        let listed = store.games(false).unwrap();
        let alpha = listed.iter().find(|g| g.id == a).unwrap();
        assert!(!alpha.avail, "E: is not connected");
        assert!(listed.iter().all(|g| g.id != b), "Beta's folder is gone");
        // Beta is found again later
        let m = merge_scan(
            &mut store,
            &[found(
                scan::Platform::Standalone,
                None,
                "Beta",
                "D:\\G\\Beta",
            )],
            2,
            &['D', 'E'],
            &|_| true,
        )
        .unwrap();
        assert_eq!(m.added, 0);
        assert!(store
            .games(false)
            .unwrap()
            .iter()
            .any(|g| g.id == b && g.avail));
    }

    #[test]
    fn a_turned_down_folder_keeps_finds_around_it_out() {
        let mut store = Store::open_in_memory().unwrap();
        store
            .conn
            .execute_batch(
                "INSERT INTO decisions VALUES('standalone:d:\\wrc\\binaries\\win64','rejected');
                 INSERT INTO decisions VALUES('standalone:d:\\','rejected');",
            )
            .unwrap();
        let all = [
            found(scan::Platform::Ea, Some("WRC"), "WRC", "D:\\WRC"),
            found(scan::Platform::Epic, Some("Other"), "Other", "D:\\Other"),
        ];
        let m = merge_scan(&mut store, &all, 1, &['D'], &|_| true).unwrap();
        assert_eq!(
            m.added, 1,
            "only Other: a drive root never counts as turned down"
        );
        assert_eq!(
            count(&store, "SELECT COUNT(*) FROM games WHERE title='WRC'"),
            0
        );
    }

    #[test]
    fn utilities_are_not_recorded_by_default() {
        assert!(!tracked_by_default("Utilities"));
        assert!(!tracked_by_default("Casual|Animation & Modeling"));
        assert!(tracked_by_default("Action|Indie"));
        assert!(tracked_by_default(""));
    }

    #[test]
    fn a_program_added_by_hand_is_listed_once() {
        let mut store = Store::open_in_memory().unwrap();
        let exe = Path::new("D:\\Tools\\thing.exe");
        let (id, existed) = store.add_program(exe, "Thing", 5).unwrap();
        assert!(!existed);
        store.remove(id).unwrap();
        reject_game(&store, id).unwrap();
        let (again, _) = store.add_program(exe, "Thing", 6).unwrap();
        assert_eq!(again, id);
        assert_eq!(store.games(false).unwrap().len(), 1);
    }
}
