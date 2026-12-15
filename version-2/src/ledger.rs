//! Hours and last-played dates that launchers and imported files recorded, one row per
//! game, platform and origin. Kept apart from Launched's own sessions: a game's time is
//! the larger of the two, never their sum, and re-reading a source never adds time again.

use crate::store::Store;
use crate::Shared;
use history::{LibraryGame, Origin, Platform, SourceRow};
use rusqlite::{params, Connection};
use serde::Serialize;

/// Schema step 7.
pub const MIGRATION: &str = "CREATE TABLE IF NOT EXISTS launcher_history (
         game_id INTEGER NOT NULL,
         platform TEXT NOT NULL,
         origin TEXT NOT NULL,
         seconds INTEGER CHECK (seconds >= 0),
         last_played INTEGER,
         observed_at INTEGER NOT NULL DEFAULT 0,
         PRIMARY KEY (game_id, platform, origin)
     );";

/// The largest source total of a game, for the library query.
pub const MAX_SECONDS_SQL: &str =
    "(SELECT MAX(h.seconds) FROM launcher_history h WHERE h.game_id=games.id)";
/// The latest source play date of a game.
pub const LAST_PLAYED_SQL: &str =
    "(SELECT MAX(h.last_played) FROM launcher_history h WHERE h.game_id=games.id)";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Option<SourceRow>> {
    let platform: String = r.get(1)?;
    let origin: String = r.get(2)?;
    let (Some(platform), Some(origin)) = (Platform::from_id(&platform), Origin::from_id(&origin))
    else {
        return Ok(None);
    };
    Ok(Some(SourceRow {
        game_id: r.get(0)?,
        platform,
        origin,
        seconds: r.get::<_, Option<i64>>(3)?.map(|s| s.max(0) as u64),
        last_played: r.get(4)?,
        observed_at: r.get(5)?,
    }))
}

/// Every stored row.
pub fn stored(store: &Store) -> rusqlite::Result<Vec<SourceRow>> {
    query(&store.conn, "", [])
}

/// One game's rows.
pub fn for_game(store: &Store, id: i64) -> rusqlite::Result<Vec<SourceRow>> {
    query(&store.conn, "WHERE game_id=?1", [id])
}

fn query<P: rusqlite::Params>(
    conn: &Connection,
    filter: &str,
    p: P,
) -> rusqlite::Result<Vec<SourceRow>> {
    let mut st = conn.prepare(&format!(
        "SELECT game_id,platform,origin,seconds,last_played,observed_at FROM launcher_history {filter}"
    ))?;
    let rows = st
        .query_map(p, row)?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows.into_iter().flatten().collect())
}

/// Writes rows, keeping the larger total and the later date of what is stored and what
/// is given, so the same hours are never counted twice.
pub fn upsert_max(conn: &Connection, rows: &[SourceRow]) -> rusqlite::Result<()> {
    let mut st = conn.prepare(
        "INSERT INTO launcher_history(game_id,platform,origin,seconds,last_played,observed_at)
         VALUES(?1,?2,?3,?4,?5,?6)
         ON CONFLICT(game_id,platform,origin) DO UPDATE SET
           seconds=CASE WHEN excluded.seconds IS NULL THEN seconds
                        WHEN seconds IS NULL THEN excluded.seconds
                        ELSE MAX(seconds,excluded.seconds) END,
           last_played=CASE WHEN excluded.last_played IS NULL THEN last_played
                        WHEN last_played IS NULL THEN excluded.last_played
                        ELSE MAX(last_played,excluded.last_played) END,
           observed_at=MAX(observed_at,excluded.observed_at)",
    )?;
    for r in rows {
        st.execute(params![
            r.game_id,
            r.platform.as_str(),
            r.origin.as_str(),
            r.seconds.map(|s| s.min(i64::MAX as u64) as i64),
            r.last_played,
            r.observed_at
        ])?;
    }
    Ok(())
}

/// The library as the matcher needs it: titles (found and chosen) and launcher ids.
fn library_games(store: &Store) -> rusqlite::Result<Vec<LibraryGame>> {
    let mut st = store.conn.prepare(
        "SELECT g.id,g.title,g.user_title,i.platform,i.external_id,i.steam_appid
         FROM games g LEFT JOIN installs i ON i.game_id=g.id AND i.gone=0
         WHERE g.removed=0 ORDER BY g.id",
    )?;
    let mut out: Vec<LibraryGame> = Vec::new();
    let rows = st.query_map([], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, Option<String>>(2)?,
            r.get::<_, Option<String>>(3)?,
            r.get::<_, Option<String>>(4)?,
            r.get::<_, Option<i64>>(5)?,
        ))
    })?;
    for r in rows {
        let (id, title, user_title, platform, ext, appid) = r?;
        if out.last().is_none_or(|g| g.id != id) {
            let mut titles = vec![title];
            titles.extend(user_title);
            out.push(LibraryGame {
                id,
                titles,
                ids: Vec::new(),
            });
        }
        let g = out.last_mut().expect("pushed above");
        let platform = platform.as_deref().and_then(Platform::parse);
        if let Some(p) = platform {
            let id = match (p, appid) {
                (Platform::Steam, Some(a)) => Some(a.to_string()),
                _ => ext.filter(|e| !e.trim().is_empty()),
            };
            if let Some(id) = id {
                if !g.ids.contains(&(p, id.clone())) {
                    g.ids.push((p, id));
                }
            }
        }
    }
    Ok(out)
}

/// Folds records into the stored rows. Returns how many games were matched and how many
/// records matched none (or more than one).
pub fn take(store: &Store, records: Vec<history::Observation>) -> Result<(usize, usize), String> {
    let games = library_games(store).map_err(|e| e.to_string())?;
    let report = history::match_library(&games, records);
    let have = stored(store).map_err(|e| e.to_string())?;
    let changed = history::merge(&have, &report.matched);
    upsert_max(&store.conn, &changed).map_err(|e| e.to_string())?;
    let mut ids: Vec<i64> = report.matched.iter().map(|m| m.game_id).collect();
    ids.sort_unstable();
    ids.dedup();
    Ok((ids.len(), report.unmatched.len() + report.ambiguous.len()))
}

#[derive(Serialize, Clone)]
pub struct LauncherState {
    platform: &'static str,
    label: &'static str,
    status: history::Status,
    /// What to do to get history saved on this PC.
    hint: &'static str,
    can_open: bool,
}

#[derive(Serialize, Clone)]
pub struct SyncReport {
    launchers: Vec<LauncherState>,
    games: usize,
    unmatched: usize,
    at: i64,
}

const SYNC_KEY: &str = "history_sync";

/// The same read, unless the user switched it off (Settings). True when it ran.
pub fn sync_if_wanted(shared: &Shared) -> bool {
    let wanted = shared
        .store()
        .map(|s| crate::prefs::flag(&s, "import_launcher_playtime", true))
        .unwrap_or(false);
    wanted && sync(shared).is_ok()
}

/// Reads the four launchers' saved history on this PC and stores what matches the library.
pub fn sync(shared: &Shared) -> Result<SyncReport, String> {
    // one read at a time, so the one that started last reports on the newest library
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let mut from = history::Locations::from_env();
    // Steam may be on any drive: the registry says where
    from.steam_root = scan::steam_folder(&scan::Env::system()).or(from.steam_root);
    let result = history::sync(&from);
    let store = shared.store()?;
    let (games, unmatched) = take(&store, result.observations)?;
    let report = SyncReport {
        launchers: result
            .launchers
            .into_iter()
            .map(|l| LauncherState {
                platform: l.platform.as_str(),
                label: l.platform.label(),
                hint: history::sign_in_hint(l.platform),
                can_open: history::open_target(l.platform).is_some(),
                status: l.status,
            })
            .collect(),
        games,
        unmatched,
        at: crate::now(),
    };
    if let Ok(text) = serde_json::to_string(&report) {
        let _ = store.set_meta(SYNC_KEY, &text);
    }
    Ok(report)
}

/// The last sync's report, if there was one.
pub fn last_sync(store: &Store) -> Option<serde_json::Value> {
    store
        .meta(SYNC_KEY)
        .ok()
        .flatten()
        .and_then(|t| serde_json::from_str(&t).ok())
}

/// Reads a playtime file (JSON or CSV) and stores what matches the library.
pub fn import_file(shared: &Shared, path: &std::path::Path) -> Result<(usize, usize), String> {
    let records = history::import::read_file(path, crate::now()).map_err(|e| e.to_string())?;
    let store = shared.store()?;
    take(&store, records)
}

/// Opens a launcher so the user can sign in or let it save its history.
pub fn open_launcher(platform: &str) -> Result<(), String> {
    let p = Platform::from_id(platform).ok_or("Unknown launcher.")?;
    let target = history::open_target(p).ok_or("That launcher cannot be opened from here.")?;
    crate::launch::open_launcher_target(target)
}

/// What Game Details shows: each source separately, and Launched's own time apart.
pub fn summary(store: &Store, id: i64) -> Option<history::GameHistory> {
    let rows = for_game(store, id).ok()?;
    let (recorded, last): (i64, Option<i64>) = store
        .conn
        .query_row(
            "SELECT COALESCE(SUM(secs),0),MAX(started_at+secs) FROM sessions WHERE game_id=?1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok()?;
    Some(history::summarize(&rows, recorded.max(0) as u64, last))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn obs(platform: Platform, ext: &str, secs: u64) -> history::Observation {
        let mut o = history::Observation::new(platform, Origin::Launcher);
        o.external_id = Some(ext.into());
        o.title = "Made-up Game".into();
        o.seconds = Some(secs);
        o.last_played = Some(1_700_000_000);
        o.observed_at = 5;
        o
    }

    #[test]
    fn syncing_twice_never_adds_hours_and_recorded_time_is_not_summed() {
        let store = Store::open_in_memory().unwrap();
        store
            .conn
            .execute_batch(
                "INSERT INTO games(id,source,title,platform,launch_kind,launch_target,imported_secs)
                   VALUES(1,'x','Made-up Game','steam','exe','C:\\g.exe',0);
                 INSERT INTO installs(key,game_id,platform,title,launch_kind,launch_target,origin,steam_appid)
                   VALUES('k',1,'steam','Made-up Game','exe','C:\\g.exe','v2',4242);
                 INSERT INTO sessions(game_id,started_at,secs,source) VALUES(1,1000,5400,'tracker');",
            )
            .unwrap();
        assert_eq!(
            take(&store, vec![obs(Platform::Steam, "4242", 3600)]).unwrap(),
            (1, 0)
        );
        assert_eq!(
            take(&store, vec![obs(Platform::Steam, "4242", 3600)]).unwrap(),
            (1, 0)
        );
        let rows = stored(&store).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].seconds, Some(3600));
        // a smaller figure later never lowers the total
        take(&store, vec![obs(Platform::Steam, "4242", 60)]).unwrap();
        assert_eq!(stored(&store).unwrap()[0].seconds, Some(3600));
        let g = &store.games(false).unwrap()[0];
        // recorded 1.5 h and Steam 1 h: the larger stands, never 2.5 h
        assert_eq!(g.secs, 5400);
        assert_eq!(g.last, Some(1_700_000_000));
        let s = summary(&store, 1).unwrap();
        assert_eq!(s.recorded_secs, 5400);
        assert_eq!(s.launcher_secs, Some(3600));
    }
}
