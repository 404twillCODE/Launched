//! Recording play time, "Your week" and "Pick for me".

use crate::{library, now, settings_of, Shared};
use serde::Serialize;
use std::sync::Arc;

/// Link schemes of the launchers whose folders must never be watched as a game.
const LAUNCHER_SCHEMES: &[&str] = &[
    "steam",
    "com.epicgames.launcher",
    "uplay",
    "riotclient",
    "origin2",
    "eadesktop",
    "battlenet",
    "goggalaxy",
    "amazon-games",
    "itch",
    "rockstar",
];

#[cfg(windows)]
fn launcher_dirs() -> Vec<String> {
    LAUNCHER_SCHEMES
        .iter()
        .filter_map(|s| space::system::link_handler(s))
        .filter_map(|h| h.program)
        .filter_map(|p| space::paths::path_key(&p))
        .filter_map(|k| space::paths::parent(&k))
        .collect()
}

/// Whether play time is recorded at all (Settings, on by default).
pub fn wanted(prefs: &serde_json::Value) -> bool {
    prefs
        .get("track_play")
        .and_then(|v| v.as_bool())
        .unwrap_or(true)
}

#[cfg(windows)]
fn watch_games(shared: &Shared) -> Vec<playtime::tracker::WatchGame> {
    let dirs = launcher_dirs();
    let Ok(store) = shared.store() else {
        return Vec::new();
    };
    let tracked = |_: i64, choice: Option<bool>, genres: &str| {
        choice.unwrap_or_else(|| library::tracked_by_default(genres))
    };
    store
        .watch_list(&dirs, &tracked)
        .unwrap_or_default()
        .into_iter()
        .map(|(game_id, dirs, exes)| playtime::tracker::WatchGame {
            game_id,
            dirs,
            exes,
        })
        .collect()
}

/// Starts or stops recording to match the setting, and refreshes what is watched.
#[cfg(windows)]
pub fn refresh(shared: &Arc<Shared>) {
    let on = shared
        .store()
        .map(|s| wanted(&settings_of(&s)))
        .unwrap_or(false);
    let Ok(mut slot) = shared.tracker.lock() else {
        return;
    };
    if !on {
        if let Some(t) = slot.take() {
            // open sessions stay in the journal and are closed properly next time
            t.stop();
        }
        return;
    }
    let games = watch_games(shared);
    if let Some(t) = slot.as_ref() {
        t.set_games(games);
        return;
    }
    if let Ok(store) = shared.store() {
        if store.meta("tracking_since").ok().flatten().is_none() {
            let _ = store.set_meta("tracking_since", &now().to_string());
        }
    }
    let config = playtime::tracker::Config {
        journal: Some(shared.paths.root.join("playtime-journal.txt")),
        ..Default::default()
    };
    let Ok((tracker, events)) = playtime::tracker::Tracker::start(config, games) else {
        return;
    };
    *slot = Some(tracker);
    let shared = Arc::clone(shared);
    std::thread::Builder::new()
        .name("playtime-events".into())
        .spawn(move || {
            for e in events {
                match e {
                    playtime::Event::Ended(r) if r.worth_keeping() => {
                        if let Ok(store) = shared.store() {
                            let _ = store.add_session(r.session(), "tracked");
                        }
                        shared.emit("played", r.game_id);
                    }
                    playtime::Event::Started { game_id, .. } => shared.emit("running", game_id),
                    _ => {}
                }
            }
        })
        .ok();
}

#[cfg(windows)]
pub fn stop(shared: &Shared) {
    if let Some(t) = shared.tracker.lock().ok().and_then(|mut s| s.take()) {
        t.stop();
    }
}

pub fn running(shared: &Shared) -> Vec<i64> {
    shared
        .tracker
        .lock()
        .ok()
        .and_then(|t| t.as_ref().map(|t| t.running()))
        .unwrap_or_default()
}

/// Tells the tracker a game was just started, so it looks for it straight away.
pub fn launched(shared: &Shared, id: i64) {
    if let Ok(g) = shared.tracker.lock() {
        if let Some(t) = g.as_ref() {
            t.launched(id);
        }
    }
}

fn library_games(shared: &Shared) -> Result<LibraryData, String> {
    let store = shared.store()?;
    let rows = store.games(false).map_err(|e| e.to_string())?;
    let sessions = store.sessions().map_err(|e| e.to_string())?;
    let since = store
        .meta("tracking_since")
        .ok()
        .flatten()
        .and_then(|s| s.parse().ok());
    let games = rows
        .into_iter()
        .map(|g| playtime::Game {
            id: g.id,
            title: g.title,
            favourite: g.fav,
            genres: g
                .genres
                .split(['|', ','])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string)
                .collect(),
            total_secs: g.secs,
            last_played: g.last,
            added_at: g.added,
            available: g.avail,
        })
        .collect();
    Ok((games, sessions, since))
}

/// Games, merged sessions and when recording started.
type LibraryData = (Vec<playtime::Game>, Vec<playtime::Session>, Option<i64>);

#[derive(Serialize)]
pub struct DayGame {
    id: i64,
    title: String,
    secs: i64,
    sessions: usize,
}

#[derive(Serialize)]
pub struct WeekView {
    headline: String,
    has_history: bool,
    recorded_since: Option<i64>,
    first_day: i64,
    per_day: [i64; 7],
    total: i64,
    sessions: usize,
    days_played: usize,
    partial: bool,
    games: Vec<DayGame>,
    previous: Option<i64>,
    previous_partial: bool,
    highlights: Vec<String>,
    tracking: bool,
}

pub fn week(shared: &Shared, offset: i64) -> Result<WeekView, String> {
    let (games, sessions, since) = library_games(shared)?;
    let tracking = shared
        .store()
        .map(|s| wanted(&settings_of(&s)))
        .unwrap_or(false);
    let r = playtime::recap(&games, &sessions, now(), offset, since);
    let title = |id: i64| {
        games
            .iter()
            .find(|g| g.id == id)
            .map(|g| g.title.clone())
            .unwrap_or_else(|| "A removed game".into())
    };
    let w = &r.this_week;
    Ok(WeekView {
        headline: r.headline(),
        has_history: r.has_history(),
        recorded_since: r.recorded_since,
        first_day: w.first_day,
        per_day: w.per_day,
        total: w.total_secs,
        sessions: w.sessions,
        days_played: w.days_played,
        partial: w.partial,
        games: w
            .games
            .iter()
            .map(|g| DayGame {
                id: g.game_id,
                title: title(g.game_id),
                secs: g.secs,
                sessions: g.sessions,
            })
            .collect(),
        previous: r.previous.as_ref().map(|p| p.total_secs),
        previous_partial: r.previous.as_ref().is_some_and(|p| p.partial),
        highlights: r.highlights.iter().map(|h| h.text(&title)).collect(),
        tracking,
    })
}
