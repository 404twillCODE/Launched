//! Finding artwork and details for the library in the background (the art-fetch crate),
//! off the interface's thread. Pictures go into `<data>\artcache`; each one is recorded on
//! its game as it arrives and the window is told, so tiles fill in one by one. The user's
//! own pictures always come first (see `store::COVER_SQL` and friends).

use crate::store::Store;
use crate::{prefs, Shared};
use art_fetch::{Config, Event, Game, Platform, Slot};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// The user's own SteamGridDB key, kept out of the settings (and so out of exports).
const KEY: &str = "sgdb_key";
const RUN_KEY: &str = "art_run";

/// A running search: its number, whether it covers the whole library, and how to stop it.
struct Running {
    id: u64,
    full: bool,
    cancel: art_fetch::Cancel,
}

#[derive(Default)]
pub struct State {
    jobs: Mutex<Vec<Running>>,
    next: std::sync::atomic::AtomicU64,
}

impl State {
    /// Whether this job is still wanted (not replaced, stopped or cleared away).
    fn current(&self, id: u64) -> bool {
        self.jobs.lock().is_ok_and(|j| j.iter().any(|r| r.id == id))
    }
}

pub fn cache_dir(shared: &Shared) -> PathBuf {
    shared.paths.root.join("artcache")
}

fn games(store: &Store, only: Option<i64>) -> rusqlite::Result<Vec<Game>> {
    let mut st = store.conn.prepare(
        "SELECT g.id,g.title,g.platform,g.steam_appid,g.external_id,g.install_dir,
                (SELECT i.exe FROM installs i WHERE i.game_id=g.id AND i.gone=0 AND i.exe IS NOT NULL
                   ORDER BY i.is_default DESC,i.id LIMIT 1),
                (SELECT group_concat(DISTINCT i.external_id) FROM installs i
                   WHERE i.game_id=g.id AND i.gone=0 AND i.external_id IS NOT NULL)
         FROM games g WHERE g.present=1 AND g.removed=0 AND (?1 IS NULL OR g.id=?1)
         ORDER BY g.last_played IS NULL, g.last_played DESC, g.id",
    )?;
    let rows = st.query_map([only], |r| {
        let id: i64 = r.get(0)?;
        let mut g = Game::new(
            id.to_string(),
            r.get::<_, String>(1)?,
            Platform::parse(&r.get::<_, String>(2)?),
        );
        g.steam_appid = r
            .get::<_, Option<i64>>(3)?
            .and_then(|a| u32::try_from(a).ok())
            .filter(|a| *a > 0);
        let mut ids: Vec<String> = r.get::<_, Option<String>>(4)?.into_iter().collect();
        if let Some(more) = r.get::<_, Option<String>>(7)? {
            ids.extend(more.split(',').map(str::to_string));
        }
        ids.retain(|s| !s.trim().is_empty());
        ids.dedup();
        g.store_ids = ids;
        g.install_dir = r
            .get::<_, Option<String>>(5)?
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        g.exe = r.get::<_, Option<String>>(6)?.map(PathBuf::from);
        g.own_program = matches!(r.get::<_, String>(2)?.as_str(), "manual" | "standalone");
        Ok(g)
    })?;
    rows.collect()
}

fn column(slot: Slot) -> Option<&'static str> {
    Some(match slot {
        Slot::Cover => "art_cover",
        Slot::Background => "art_background",
        Slot::Logo => "art_logo",
        Slot::Icon => return None,
    })
}

#[derive(Serialize, Clone)]
pub struct RunView {
    running: bool,
    /// The last finished run: games looked at, pictures found, details filled, when.
    last: Option<serde_json::Value>,
    /// The cache's size in bytes.
    bytes: u64,
    has_key: bool,
    online: bool,
    note: Option<String>,
}

pub fn view(shared: &Shared) -> Result<RunView, String> {
    let store = shared.store()?;
    Ok(RunView {
        running: shared.artwork.jobs.lock().is_ok_and(|j| !j.is_empty()),
        last: store
            .meta(RUN_KEY)
            .ok()
            .flatten()
            .and_then(|t| serde_json::from_str(&t).ok()),
        bytes: art_fetch::cache_size(&cache_dir(shared)),
        has_key: store.meta(KEY).ok().flatten().is_some(),
        online: prefs::flag(&store, "online_metadata", true),
        note: None,
    })
}

/// Looks for artwork and details: for every game (`only` None) or one. `force` asks
/// again even for games already complete (Refresh).
pub fn start(shared: &Arc<Shared>, only: Option<i64>, force: bool) -> Result<(), String> {
    let (list, config) = {
        let store = shared.store()?;
        let list = games(&store, only).map_err(|e| e.to_string())?;
        let mut config = Config::new(cache_dir(shared));
        config.online = prefs::flag(&store, "online_metadata", true);
        config.steamgriddb_key = store.meta(KEY).ok().flatten().filter(|k| !k.is_empty());
        config.force = force;
        (list, config)
    };
    if list.is_empty() {
        return Ok(());
    }
    let job = art_fetch::Job::start(config, list).map_err(|e| e.to_string())?;
    let id = shared
        .artwork
        .next
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    {
        let mut jobs = shared.artwork.jobs.lock().map_err(|e| e.to_string())?;
        // a new look at the whole library replaces the last one; one game's runs alongside
        if only.is_none() {
            jobs.retain(|r| {
                if r.full {
                    r.cancel.cancel();
                }
                !r.full
            });
        }
        jobs.push(Running {
            id,
            full: only.is_none(),
            cancel: job.canceller(),
        });
    }
    let shared = Arc::clone(shared);
    std::thread::spawn(move || follow(&shared, job, id));
    Ok(())
}

/// Records each picture and detail as it arrives, telling the window now and then.
fn follow(shared: &Arc<Shared>, job: art_fetch::Job, me: u64) {
    let mut last_note = Instant::now();
    let mut pending = false;
    let mut warning: Option<String> = None;
    let tell = |shared: &Shared| {
        if let Ok(store) = shared.store() {
            if let Ok(rows) = store.art() {
                shared.art.set_sources(rows);
            }
        }
        shared.emit("art", ());
    };
    loop {
        let event = match job.events().recv_timeout(Duration::from_millis(800)) {
            Ok(e) => e,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if pending {
                    tell(shared);
                    pending = false;
                    last_note = Instant::now();
                }
                continue;
            }
            Err(_) => break,
        };
        // replaced or cleared away: nothing more of this run is recorded
        if !shared.artwork.current(me) {
            break;
        }
        match event {
            Event::Art(f) => {
                if let (Some(col), Ok(id)) = (column(f.slot), f.key.parse::<i64>()) {
                    if let Ok(store) = shared.store() {
                        // checked under the library's lock, so a cache cleared meanwhile
                        // never gets a path to a deleted file back
                        if !shared.artwork.current(me) {
                            break;
                        }
                        let _ = store.conn.execute(
                            &format!("UPDATE games SET {col}=?2 WHERE id=?1"),
                            rusqlite::params![id, f.path.to_string_lossy()],
                        );
                    }
                    pending = true;
                }
            }
            Event::Details { key, details } => {
                if let (Ok(id), Ok(store)) = (key.parse::<i64>(), shared.store()) {
                    let _ = store.conn.execute(
                        "UPDATE games SET art_desc=COALESCE(?2,art_desc),art_dev=COALESCE(?3,art_dev),
                           art_genres=COALESCE(NULLIF(?4,''),art_genres) WHERE id=?1",
                        rusqlite::params![
                            id,
                            details.description,
                            details.developer,
                            details.genres.join("|")
                        ],
                    );
                    pending = true;
                }
            }
            Event::Warning { message } => warning = Some(message),
            Event::Offline { reason } => warning = Some(format!("Offline: {reason}")),
            Event::Done(_) => {}
            Event::Finished(summary) => {
                if let Ok(store) = shared.store() {
                    let run = serde_json::json!({
                        "at": crate::now(),
                        "games": summary.games,
                        "files": summary.files_written,
                        "details": summary.details_updated,
                        "later": summary.retry_later,
                        "offline": summary.offline,
                        "cancelled": summary.cancelled,
                        "warning": warning,
                    });
                    let _ = store.set_meta(RUN_KEY, &run.to_string());
                }
                break;
            }
        }
        if pending && last_note.elapsed() > Duration::from_millis(1500) {
            tell(shared);
            pending = false;
            last_note = Instant::now();
        }
    }
    if let Ok(mut j) = shared.artwork.jobs.lock() {
        j.retain(|r| r.id != me);
    }
    tell(shared);
    shared.emit("art-done", ());
}

pub fn stop(shared: &Shared) {
    if let Ok(mut jobs) = shared.artwork.jobs.lock() {
        for r in jobs.drain(..) {
            r.cancel.cancel();
        }
    }
}

/// Removes every downloaded picture (the user's own and Launched 1's stay); they are found
/// again on the next run.
pub fn clear(shared: &Shared) -> Result<u64, String> {
    stop(shared);
    let freed = art_fetch::clear_cache(&cache_dir(shared)).map_err(|e| e.to_string())?;
    let store = shared.store()?;
    store
        .conn
        .execute(
            "UPDATE games SET art_cover=NULL,art_background=NULL,art_logo=NULL",
            [],
        )
        .map_err(|e| e.to_string())?;
    if let Ok(rows) = store.art() {
        shared.art.set_sources(rows);
    }
    drop(store);
    shared.emit("art", ());
    Ok(freed)
}

/// Saves or removes (empty) the user's SteamGridDB key.
pub fn set_key(shared: &Shared, key: &str) -> Result<(), String> {
    let key = key.trim();
    if key.len() > 100 || !key.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err("That does not look like a SteamGridDB API key.".into());
    }
    let store = shared.store()?;
    if key.is_empty() {
        store
            .conn
            .execute("DELETE FROM meta WHERE key=?1", [KEY])
            .map_err(|e| e.to_string())?;
    } else {
        store.set_meta(KEY, key).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn games_carry_their_ids_and_found_art_never_beats_the_users_own() {
        let store = Store::open_in_memory().unwrap();
        store
            .conn
            .execute_batch(
                "INSERT INTO games(id,source,title,platform,launch_kind,launch_target,steam_appid,user_cover)
                   VALUES(1,'a','Made-up Game','steam','exe','C:\\g.exe',4242,'C:\\mine.png');
                 INSERT INTO installs(key,game_id,platform,title,launch_kind,launch_target,origin,external_id)
                   VALUES('k',1,'steam','Made-up Game','exe','C:\\g.exe','v2','abc');
                 UPDATE games SET art_cover='C:\\found.png',art_background='C:\\wide.jpg' WHERE id=1;",
            )
            .unwrap();
        let g = &games(&store, None).unwrap()[0];
        assert_eq!(g.steam_appid, Some(4242));
        assert_eq!(g.store_ids, vec!["abc".to_string()]);
        let a = &store.art().unwrap()[0];
        assert_eq!(
            a.cover.as_deref(),
            Some(std::path::Path::new("C:\\mine.png"))
        );
        assert_eq!(
            a.background.as_deref(),
            Some(std::path::Path::new("C:\\wide.jpg"))
        );
        // a background chosen in Launched 1 stays ahead of found art
        store
            .conn
            .execute_batch(
                "UPDATE games SET background='C:\\\\mine-v1.jpg',v1_user_bg=1 WHERE id=1;",
            )
            .unwrap();
        let a = &store.art().unwrap()[0];
        assert_eq!(
            a.background.as_deref(),
            Some(std::path::Path::new("C:\\mine-v1.jpg"))
        );
    }
}
