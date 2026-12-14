//! Looking after installed games: waiting updates, freeing up space and uninstalling.

use crate::{now, play, Shared};
use serde::Serialize;
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn unix(t: SystemTime) -> i64 {
    t.duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

// ---------- updates ----------

#[derive(Serialize, Clone)]
pub struct Pending {
    /// The library's game, when it is in the library.
    game: Option<i64>,
    title: String,
    appid: u32,
    bytes: Option<u64>,
    /// Steam planned to apply it by itself at this time and has not: it is holding it back.
    held_since: Option<i64>,
    scheduled: Option<i64>,
    recorded_at: Option<i64>,
}

#[derive(Serialize, Clone)]
pub struct Unchecked {
    name: &'static str,
    reason: &'static str,
}

#[derive(Serialize, Clone)]
pub struct UpdatesView {
    pending: Vec<Pending>,
    /// Steam: `checked`, `not_installed` or `cannot`.
    steam: &'static str,
    steam_reason: Option<&'static str>,
    /// Steam's records are as of this time (it was last seen writing them).
    as_of: Option<i64>,
    steam_running: Option<bool>,
    checked_games: usize,
    /// Launchers on this PC whose updates cannot be checked.
    others: Vec<Unchecked>,
    at: i64,
}

/// Reads the launchers' own update records (files only). Kept for a few minutes.
pub fn updates(shared: &Shared, fresh: bool) -> Result<UpdatesView, String> {
    if !fresh {
        if let Some((at, v)) = shared.updates.lock().ok().and_then(|u| u.clone()) {
            if now() - at < 300 {
                return Ok(v);
            }
        }
    }
    let report = updates::scan();
    let by_appid: HashMap<u32, i64> = shared
        .store()?
        .installs()
        .map_err(|e| e.to_string())?
        .into_iter()
        .filter(|i| i.game.platform == "steam")
        .filter_map(|i| Some((i.game.steam_id()?, i.game_id)))
        .collect();
    let mut view = UpdatesView {
        pending: Vec::new(),
        steam: "not_installed",
        steam_reason: None,
        as_of: None,
        steam_running: None,
        checked_games: 0,
        others: Vec::new(),
        at: now(),
    };
    for p in &report.platforms {
        match (&p.platform, &p.status) {
            (
                updates::Platform::Steam,
                updates::PlatformStatus::Checked {
                    as_of,
                    launcher_running,
                    games,
                },
            ) => {
                view.steam = "checked";
                view.as_of = as_of.map(unix);
                view.steam_running = *launcher_running;
                view.checked_games = games.len();
                for g in games {
                    let updates::UpdateState::Pending(u) = &g.state else {
                        continue;
                    };
                    let Ok(appid) = g.id.parse::<u32>() else {
                        continue;
                    };
                    let held = u.overdue(*as_of);
                    view.pending.push(Pending {
                        game: by_appid.get(&appid).copied(),
                        title: g.name.clone(),
                        appid,
                        bytes: u.download_bytes,
                        held_since: if held {
                            u.scheduled_for.map(unix)
                        } else {
                            None
                        },
                        scheduled: if held {
                            None
                        } else {
                            u.scheduled_for.map(unix)
                        },
                        recorded_at: u.recorded_at.map(unix),
                    });
                }
            }
            (updates::Platform::Steam, updates::PlatformStatus::CannotCheck { reason, .. }) => {
                view.steam = "cannot";
                view.steam_reason = Some(reason);
            }
            (other, updates::PlatformStatus::CannotCheck { reason, .. }) => {
                view.others.push(Unchecked {
                    name: other.display_name(),
                    reason,
                })
            }
            _ => {}
        }
    }
    // the games in the library first, then by size
    view.pending
        .sort_by_key(|p| (p.game.is_none(), std::cmp::Reverse(p.bytes.unwrap_or(0))));
    if let Ok(mut slot) = shared.updates.lock() {
        *slot = Some((view.at, view.clone()));
    }
    Ok(view)
}

/// Opens Steam on a game with an update waiting: its page, or "run", which updates it
/// first. Only app ids from the last read of Steam's records are accepted.
#[cfg(windows)]
pub fn open_update(shared: &Shared, appid: u32, play_after: bool) -> Result<(), String> {
    let pending = updates(shared, false)?;
    let item = pending
        .pending
        .iter()
        .find(|p| p.appid == appid)
        .ok_or("That update is no longer waiting.")?;
    crate::launch::open_update_link(&crate::launch::steam_update_link(appid, play_after))?;
    if play_after {
        if let Some(id) = item.game {
            if let Ok(store) = shared.store() {
                let _ = store.mark_played(id, now());
            }
            play::launched(shared, id);
        }
    }
    Ok(())
}

// ---------- free up space ----------

#[derive(Serialize)]
pub struct SpaceGame {
    install: i64,
    game: i64,
    title: String,
    platform: String,
    drive: Option<char>,
    bytes: u64,
    partial: bool,
    idle_days: Option<i64>,
    never_played: bool,
    uninstallable: bool,
}

#[derive(Serialize)]
pub struct Copy {
    install: i64,
    game: i64,
    platform: String,
    bytes: Option<u64>,
    drive: Option<char>,
    last_played: Option<i64>,
}

#[derive(Serialize)]
pub struct DuplicateView {
    title: String,
    copies: Vec<Copy>,
}

#[derive(Serialize)]
pub struct DriveView {
    letter: char,
    total: Option<u64>,
    free: Option<u64>,
    games_bytes: u64,
    games: usize,
    partial: bool,
    suggested_bytes: u64,
    suggested: usize,
}

#[derive(Serialize)]
pub struct SpaceView {
    drives: Vec<DriveView>,
    suggestions: Vec<SpaceGame>,
    /// Every measured game, largest first.
    largest: Vec<SpaceGame>,
    duplicates: Vec<DuplicateView>,
    measuring: Option<(usize, usize)>,
    unmeasured: usize,
}

#[cfg(windows)]
struct Machine {
    entries: Vec<space::entries::UninstallEntry>,
    schemes: Vec<String>,
    launcher_dirs: Vec<String>,
    system_dir: std::path::PathBuf,
}

#[cfg(windows)]
impl Machine {
    fn read() -> Machine {
        const SCHEMES: &[&str] = &[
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
        let handlers: Vec<_> = SCHEMES
            .iter()
            .filter_map(|s| space::system::link_handler(s))
            .collect();
        Machine {
            entries: space::system::uninstall_entries(),
            schemes: handlers.iter().map(|h| h.scheme.clone()).collect(),
            launcher_dirs: handlers
                .iter()
                .filter_map(|h| h.program.as_ref().and_then(|p| space::paths::path_key(p)))
                .filter_map(|k| space::paths::parent(&k))
                .collect(),
            system_dir: space::system::system_dir(),
        }
    }

    fn plan(
        &self,
        row: &crate::library::InstallRow,
        all: &[crate::library::InstallRow],
    ) -> space::uninstall::Plan {
        let others: Vec<String> = all
            .iter()
            .filter(|o| o.game_id != row.game_id)
            .filter_map(|o| o.game.space_path().and_then(|p| space::paths::path_key(&p)))
            .collect();
        let exists = |p: &Path| p.is_file();
        space::uninstall::plan(
            &row.game,
            &space::uninstall::Facts {
                entries: &self.entries,
                link_schemes: &self.schemes,
                launcher_dirs: &self.launcher_dirs,
                other_folders: &others,
                system_dir: &self.system_dir,
                exists: &exists,
            },
        )
    }
}

#[cfg(windows)]
pub fn space_view(shared: &Arc<Shared>) -> Result<SpaceView, String> {
    let (rows, stored) = {
        let store = shared.store()?;
        (
            store.installs().map_err(|e| e.to_string())?,
            store.stored_sizes().map_err(|e| e.to_string())?,
        )
    };
    let machine = Machine::read();
    let t = now();
    let mut jobs = Vec::new();
    let mut installed = Vec::new();
    for r in &rows {
        let Some(path) = r.game.space_path() else {
            continue;
        };
        let key = space::paths::path_key(&path).unwrap_or_default();
        let s = stored.get(&key).copied().unwrap_or_default();
        if r.available
            && space::size::needs_measuring(s, r.last_played, t, space::size::MAX_AGE_SECS)
        {
            jobs.push(space::size::Job {
                id: r.id,
                path: space::size::real_location(&path),
            });
        }
        let uninstallable = !matches!(
            machine.plan(r, &rows),
            space::uninstall::Plan::RemoveFromLaunched { .. }
        );
        installed.push(space::space::Installed {
            id: r.id,
            title: r.game.title.clone(),
            platform: r.game.platform.clone(),
            path: Some(path),
            bytes: s.measured_at.and(s.bytes),
            complete: s.complete,
            last_played: r.last_played,
            added_at: r.added_at,
            group: Some(r.game_id),
            uninstallable,
        });
    }
    start_sizing(shared, jobs);
    let game_of: HashMap<i64, i64> = rows.iter().map(|r| (r.id, r.game_id)).collect();
    let suggestions = space::space::suggest(&installed, &space::space::Options::new(t));
    let drives = space::space::drives(&installed, &suggestions, &space::system::disks());
    let to_view = |s: &space::space::Suggestion| SpaceGame {
        install: s.id,
        game: game_of.get(&s.id).copied().unwrap_or(0),
        title: s.title.clone(),
        platform: s.platform.clone(),
        drive: s.drive,
        bytes: s.bytes,
        partial: s.partial,
        idle_days: s.idle_days,
        never_played: s.never_played,
        uninstallable: s.uninstallable,
    };
    // everything measured, largest first (the same ranking with no idle or size floor)
    let all = space::space::suggest(
        &installed,
        &space::space::Options {
            now: t,
            idle_days: 0,
            min_bytes: 1,
        },
    );
    let mut largest: Vec<SpaceGame> = all.iter().map(to_view).collect();
    largest.sort_by_key(|g| std::cmp::Reverse(g.bytes));
    let measuring = shared.sizing.lock().ok().and_then(|s| {
        s.as_ref()
            .filter(|s| !s.0.is_finished())
            .map(|s| (s.1.load(Ordering::Relaxed), s.2))
    });
    Ok(SpaceView {
        unmeasured: installed.iter().filter(|i| i.bytes.is_none()).count(),
        drives: drives
            .into_iter()
            .filter(|d| d.games > 0)
            .map(|d| DriveView {
                letter: d.letter,
                total: d.total,
                free: d.free,
                games_bytes: d.games_bytes,
                games: d.games,
                partial: d.partial,
                suggested_bytes: d.suggested_bytes,
                suggested: d.suggested,
            })
            .collect(),
        suggestions: suggestions.iter().map(to_view).collect(),
        largest,
        duplicates: space::space::duplicates(&installed)
            .into_iter()
            .map(|d| DuplicateView {
                title: d.title,
                copies: d
                    .copies
                    .into_iter()
                    .map(|c| Copy {
                        install: c.id,
                        game: game_of.get(&c.id).copied().unwrap_or(0),
                        platform: c.platform,
                        bytes: c.bytes,
                        drive: c.drive,
                        last_played: c.last_played,
                    })
                    .collect(),
            })
            .collect(),
        measuring,
    })
}

/// Measures folders in the background (low priority); the screen is told as each lands.
#[cfg(windows)]
fn start_sizing(shared: &Arc<Shared>, jobs: Vec<space::size::Job>) {
    if jobs.is_empty() {
        return;
    }
    let Ok(mut slot) = shared.sizing.lock() else {
        return;
    };
    if slot.as_ref().is_some_and(|s| !s.0.is_finished()) {
        return;
    }
    let total = jobs.len();
    let done = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (counter, me) = (Arc::clone(&done), Arc::clone(shared));
    let sizer = space::size::Sizer::spawn(jobs, move |d| {
        let n = counter.fetch_add(1, Ordering::Relaxed) + 1;
        if let (Ok(m), Some(key)) = (&d.result, space::paths::path_key(&d.path)) {
            if let Ok(store) = me.store() {
                let _ = store.store_size(&key, Some(m.bytes), now(), m.complete());
            }
        }
        // a few updates are enough for the screen
        if n == total || n % 8 == 0 {
            me.emit("sizes", [n, total]);
        }
    });
    if let Ok(s) = sizer {
        *slot = Some((s, done, total));
    }
}

// ---------- uninstall ----------

#[derive(Serialize)]
pub struct UninstallPlan {
    install: i64,
    title: String,
    /// `run`, `link`, `apps` or `remove`.
    kind: &'static str,
    /// What will happen, shown before anything is done.
    text: String,
    /// The game is already gone from this PC: only the list needs updating.
    gone: bool,
}

#[cfg(windows)]
fn find(
    shared: &Shared,
    game: i64,
    install: Option<i64>,
) -> Result<(crate::library::InstallRow, Vec<crate::library::InstallRow>), String> {
    let store = shared.store()?;
    let rows = store.installs().map_err(|e| e.to_string())?;
    let id = match install {
        Some(i) => i,
        None => store
            .main_install(game)
            .map_err(|e| e.to_string())?
            .ok_or("Nothing of this game is installed.")?,
    };
    let row = rows
        .iter()
        .find(|r| r.id == id && r.game_id == game)
        .cloned()
        .ok_or("Nothing of this game is installed.")?;
    Ok((row, rows))
}

#[cfg(windows)]
fn probe_presence(
    row: &crate::library::InstallRow,
    plan: &space::uninstall::Plan,
) -> space::uninstall::Presence {
    let entries = space::system::uninstall_entries();
    let drives = space::system::drives();
    let is_dir = |p: &Path| p.is_dir();
    let is_file = |p: &Path| p.is_file();
    let pkg = |f: &str| space::system::package_installed(f);
    space::uninstall::presence(
        &row.game,
        plan,
        &space::uninstall::Probe {
            entries: &entries,
            drives: &drives,
            is_dir: &is_dir,
            is_file: &is_file,
            package_installed: &pkg,
        },
    )
}

#[cfg(windows)]
pub fn uninstall_plan(
    shared: &Shared,
    game: i64,
    install: Option<i64>,
) -> Result<UninstallPlan, String> {
    use space::uninstall::{Plan, Presence};
    let (row, rows) = find(shared, game, install)?;
    let plan = Machine::read().plan(&row, &rows);
    let gone = matches!(probe_presence(&row, &plan), Presence::Gone(_));
    let title = row.game.title.clone();
    let (kind, text) = if gone {
        ("remove", format!("{title} is no longer on this PC. Launched will stop listing it; no files are touched."))
    } else {
        (
            match &plan {
                Plan::Run { .. } => "run",
                Plan::OpenLink { .. } => "link",
                Plan::InstalledApps { .. } => "apps",
                Plan::RemoveFromLaunched { .. } => "remove",
            },
            plan.describe(&title),
        )
    };
    Ok(UninstallPlan {
        install: row.id,
        title,
        kind,
        text,
        gone,
    })
}

/// Carries out the plan the user confirmed (worked out again here, never taken from the
/// screen), then watches until the game is gone and drops it from the list.
#[cfg(windows)]
pub fn uninstall(
    shared: &Arc<Shared>,
    game: i64,
    install: i64,
    confirmed: &str,
) -> Result<String, String> {
    use space::uninstall::{Plan, Presence};
    let (row, rows) = find(shared, game, Some(install))?;
    let plan = Machine::read().plan(&row, &rows);
    let kind = match &plan {
        Plan::Run { .. } => "run",
        Plan::OpenLink { .. } => "link",
        Plan::InstalledApps { .. } => "apps",
        Plan::RemoveFromLaunched { .. } => "remove",
    };
    if matches!(probe_presence(&row, &plan), Presence::Gone(_)) {
        gone(shared, &row);
        return Ok(format!("{} was already uninstalled.", row.game.title));
    }
    // only what the user was shown and confirmed is ever carried out
    if kind != confirmed {
        return Err("Something changed since you confirmed. Try uninstalling again.".into());
    }
    let said = match &plan {
        Plan::Run { command, via, .. } => {
            crate::launch::run_uninstaller(command)?;
            format!(
                "{via} is uninstalling {}. Follow its steps.",
                row.game.title
            )
        }
        Plan::OpenLink { link, via, .. } => {
            crate::launch::open_manage_link(link)?;
            format!(
                "{via} is uninstalling {}. Follow its steps.",
                row.game.title
            )
        }
        Plan::InstalledApps { search, .. } => {
            crate::launch::open_manage_link(space::uninstall::INSTALLED_APPS)?;
            format!("Opened Installed apps. Look for \"{search}\".")
        }
        Plan::RemoveFromLaunched { .. } => {
            let mut store = shared.store()?;
            let others = rows
                .iter()
                .filter(|r| r.game_id == game && r.id != row.id)
                .count();
            if others > 0 {
                // only this copy: the game stays listed with its other copies
                store
                    .conn
                    .execute(
                        "INSERT OR REPLACE INTO decisions(key,verdict) SELECT key,'rejected' FROM installs WHERE id=?1",
                        [row.id],
                    )
                    .map_err(|e| e.to_string())?;
                store.mark_gone(row.id).map_err(|e| e.to_string())?;
            } else {
                crate::library::reject_game(&store, game).map_err(|e| e.to_string())?;
                store.remove(game).map_err(|e| e.to_string())?;
            }
            drop(store);
            shared.emit("library-changed", game);
            return Ok(format!("{} is no longer listed.", row.game.title));
        }
    };
    // one watcher per install, however often the button is pressed
    static WATCHED: std::sync::Mutex<Vec<i64>> = std::sync::Mutex::new(Vec::new());
    let mut watched = WATCHED.lock().unwrap_or_else(|e| e.into_inner());
    if watched.contains(&row.id) {
        return Ok(said);
    }
    watched.push(row.id);
    drop(watched);
    let me = Arc::clone(shared);
    std::thread::Builder::new()
        .name("uninstall-watch".into())
        .spawn(move || {
            // the uninstaller asks its own questions; give it up to an hour
            let until = std::time::Instant::now() + Duration::from_secs(3600);
            while std::time::Instant::now() < until {
                std::thread::sleep(Duration::from_secs(5));
                if let Presence::Gone(_) = probe_presence(&row, &plan) {
                    gone(&me, &row);
                    break;
                }
            }
            WATCHED
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .retain(|&i| i != row.id);
        })
        .map_err(|e| e.to_string())?;
    Ok(said)
}

#[cfg(windows)]
fn gone(shared: &Arc<Shared>, row: &crate::library::InstallRow) {
    if let Ok(mut store) = shared.store() {
        let _ = store.mark_gone(row.id);
    }
    shared.emit(
        "uninstalled",
        serde_json::json!({ "game": row.game_id, "title": row.game.title }),
    );
    crate::play::refresh(shared);
}
