//! Launched on the desktop: the tray icon, what the close button does, starting minimised,
//! the window's place, starting with Windows, backups, and export and import of library data.

use crate::store::Store;
use crate::{prefs, Shared};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use system::{args, backup, startup, tauri_glue, transfer, tray, window as place};
use tauri::{AppHandle, Manager, WebviewWindow};

/// Where the window was, kept apart from the settings the window rewrites.
const PLACE_KEY: &str = "window_place";
/// When the last backup was made (Unix seconds).
const LAST_BACKUP_KEY: &str = "last_backup";
const BACKUP_PREFIX: &str = "library-";
/// Tables every Launched 2 library has; a file without them is not a backup of one.
const BACKUP_TABLES: &[&str] = &["games", "installs", "meta", "sessions"];

pub struct State {
    pub args: args::StartArgs,
    /// Quit was chosen: close for real even when the close button hides to the tray.
    quitting: AtomicBool,
    /// The window stays in the tray at this start (`--minimized` from sign-in).
    pub hidden_start: AtomicBool,
    /// The saved place, the tray and the hidden start are settled.
    pub prepared: AtomicBool,
    /// The page asked to be shown (it is, once prepared).
    pub wanted: AtomicBool,
    place: Mutex<place::Tracker>,
}

impl State {
    pub fn new() -> State {
        State {
            args: args::parse(std::env::args_os()),
            quitting: AtomicBool::new(false),
            hidden_start: AtomicBool::new(false),
            prepared: AtomicBool::new(false),
            wanted: AtomicBool::new(false),
            place: Mutex::new(place::Tracker::new(None)),
        }
    }
}

/// A copy started for testing (its own scratch data folder) never touches the registry.
pub fn test_copy() -> bool {
    std::env::var_os(crate::paths::HOME_ENV).is_some_and(|v| !v.is_empty())
}

fn now() -> i64 {
    crate::now()
}

/* ---------- tray, close button, start minimised ---------- */

fn recent(store: &Store) -> Vec<tray::RecentGame> {
    let games = store.games(false).unwrap_or_default();
    tray::recent(
        games
            .iter()
            .map(|g| (g.id, g.title.as_str(), g.last, g.avail)),
    )
}

fn main_window(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window("main")
}

/// Shows the window from the tray (also when a second copy was started).
pub fn show(shared: &Shared) {
    if let Some(w) = shared.app.get().and_then(main_window) {
        shared.desk.hidden_start.store(false, Ordering::SeqCst);
        shared.shown.store(true, Ordering::SeqCst);
        tauri_glue::show(&w);
        crate::memory_target(&w, false);
        // the page's ambient motion starts again
        shared.emit("minimized", false);
    }
}

/// Adds the tray icon with Open, the recently played games and Quit.
pub fn install_tray(app: &AppHandle, shared: &Arc<Shared>) {
    let list = shared.store().map(|s| recent(&s)).unwrap_or_default();
    let tray_shared = Arc::clone(shared);
    let _ = tauri_glue::install(app, &list, move |app, cmd| match cmd {
        tray::TrayCommand::Open => show(&tray_shared),
        tray::TrayCommand::Play(id) => {
            let s = Arc::clone(&tray_shared);
            std::thread::spawn(move || match crate::start_game(&s, id) {
                Ok(_) => {
                    s.emit("played", id);
                    refresh_tray(&s);
                }
                Err(e) => {
                    show(&s);
                    s.emit("notice", e);
                }
            });
        }
        tray::TrayCommand::Quit => {
            tray_shared.desk.quitting.store(true, Ordering::SeqCst);
            save_place(&tray_shared);
            app.exit(0);
        }
    });
}

/// Rebuilds the tray's Play list (after a game was played, added or removed).
pub fn refresh_tray(shared: &Shared) {
    let Some(app) = shared.app.get() else { return };
    let list = shared.store().map(|s| recent(&s)).unwrap_or_default();
    let app2 = app.clone();
    let _ = app.run_on_main_thread(move || {
        let _ = tauri_glue::set_recent(&app2, &list);
    });
}

/// The close button: hide to the tray when that is chosen, otherwise close.
pub fn close_requested(shared: &Shared, window: &WebviewWindow) -> bool {
    save_place(shared);
    let to_tray = shared
        .store()
        .map(|s| prefs::flag(&s, "close_to_tray", false))
        .unwrap_or(false);
    let present = shared.app.get().is_some_and(tauri_glue::present);
    let quitting = shared.desk.quitting.load(Ordering::SeqCst);
    if tray::on_close(to_tray, present, quitting) == tray::CloseAction::HideToTray {
        let _ = window.hide();
        // nothing is on screen: the page rests and WebView2 gives memory back
        shared.emit("minimized", true);
        true
    } else {
        false
    }
}

/// Puts the window out of sight while a game runs, as chosen in Settings. Without a tray
/// icon to come back from, the tray becomes the taskbar.
pub fn make_way(shared: &Shared, window: &WebviewWindow, then: crate::OnStart) {
    let tray = shared.app.get().is_some_and(tauri_glue::present);
    match then {
        crate::OnStart::Stay => {}
        crate::OnStart::Tray if tray && window.hide().is_ok() => {
            shared.emit("minimized", true);
            crate::memory_target(window, true);
        }
        _ => {
            let _ = window.minimize();
        }
    }
}

/// Whether this start stays in the tray: `--minimized`, with "Start minimised" and "Close
/// button hides to tray" on, as in Launched 1.
pub fn decide_hidden_start(shared: &Shared, tray_present: bool) {
    let (start_min, to_tray) = shared
        .store()
        .map(|s| {
            (
                prefs::flag(&s, "start_minimized", false),
                prefs::flag(&s, "close_to_tray", false),
            )
        })
        .unwrap_or((false, false));
    let hidden = args::start_hidden(&shared.desk.args, start_min, to_tray, tray_present);
    shared.desk.hidden_start.store(hidden, Ordering::SeqCst);
    if let Some(path) = std::env::var_os("LAUNCHED2_TRACE") {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(
                f,
                "hidden_start={hidden} minimized_arg={} start_min={start_min} to_tray={to_tray} tray={tray_present}",
                shared.desk.args.minimized
            );
        }
    }
    if hidden {
        if let Some(w) = shared.app.get().and_then(main_window) {
            crate::memory_target(&w, true);
        }
        shared.emit("minimized", true);
    }
}

/* ---------- the window's place ---------- */

/// Puts the (still hidden) window where it was last time.
pub fn restore_place(shared: &Shared, window: &WebviewWindow) {
    let saved = shared
        .store()
        .ok()
        .and_then(|s| s.meta(PLACE_KEY).ok().flatten())
        .and_then(|t| place::Placement::from_json(&t));
    if let Some(p) = &saved {
        let min = (1060, 560);
        tauri_glue::apply(window, p, min);
    }
    if let Ok(mut t) = shared.desk.place.lock() {
        *t = place::Tracker::new(saved);
    }
}

/// Notes a move or resize.
pub fn observe(shared: &Shared, window: &WebviewWindow) {
    if let (Some(o), Ok(mut t)) = (tauri_glue::observe(window), shared.desk.place.lock()) {
        t.observe(o);
    }
}

pub fn save_place(shared: &Shared) {
    let Some(p) = shared.desk.place.lock().ok().and_then(|t| t.placement()) else {
        return;
    };
    if let Ok(s) = shared.store() {
        let _ = s.set_meta(PLACE_KEY, &p.to_json());
    }
}

/* ---------- start with Windows ---------- */

fn exe() -> Result<PathBuf, String> {
    std::env::current_exe().map_err(|e| e.to_string())
}

/// Makes the sign-in entry match the settings. Uses the same value name as Launched 1, which
/// this program replaces, and clears names older copies used.
pub fn apply_startup(enabled: bool, minimized: bool) -> Result<(), String> {
    if test_copy() {
        return Ok(());
    }
    let exe = exe()?;
    // a build in progress never takes the place of the copy the user runs
    if enabled && (cfg!(debug_assertions) || in_build_folder(&exe)) {
        return Ok(());
    }
    // turning it off here leaves the entry of a copy installed somewhere else alone
    if !enabled && !entry_is_ours() {
        return Ok(());
    }
    startup::Startup::current_user()
        .apply(enabled, &exe, minimized)
        .map_err(|e| format!("Could not change the startup setting: {e}"))?;
    for old in startup::OLD_VALUE_NAMES {
        let _ = startup::Startup::at(startup::RUN_KEY, old).disable();
    }
    Ok(())
}

/// Whether a program sits in a build output folder (`target\release` and the like).
fn in_build_folder(exe: &std::path::Path) -> bool {
    let parts: Vec<String> = exe
        .components()
        .map(|c| c.as_os_str().to_string_lossy().to_lowercase())
        .collect();
    let profile = |s: &String| s == "debug" || s == "release";
    parts
        .iter()
        .enumerate()
        .any(|(i, p)| p == "target" && parts.iter().skip(i + 1).take(2).any(profile))
}

/// At start: when Launched should start with Windows, refresh the entry if it already starts
/// a program in this folder (this copy, or the Launched 1 it replaced in place). A copy run
/// from somewhere else, such as an unzipped download, never takes the entry over, and no
/// entry is created or removed by itself.
pub fn follow_startup(store: &Store) {
    if prefs::flag(store, "start_with_windows", false) && entry_is_ours() {
        let _ = apply_startup(true, prefs::flag(store, "start_minimized", false));
    }
}

fn entry_is_ours() -> bool {
    let Ok(exe) = exe() else { return false };
    let Some(dir) = exe.parent() else {
        return false;
    };
    std::iter::once(startup::VALUE_NAME)
        .chain(startup::OLD_VALUE_NAMES.iter().copied())
        .filter_map(|name| startup::Startup::at(startup::RUN_KEY, name).read().ok()?)
        .any(|command| same_folder(&command, dir))
}

/// Whether the program a command line starts sits directly in `dir`.
fn same_folder(command: &str, dir: &std::path::Path) -> bool {
    let command = command.trim().to_lowercase();
    let program = match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next().unwrap_or(rest),
        None => command.split(" --").next().unwrap_or(&command),
    };
    let dir = dir.to_string_lossy().to_lowercase();
    std::path::Path::new(program)
        .parent()
        .is_some_and(|p| p.to_string_lossy() == dir)
}

/* ---------- backups ---------- */

fn backups(shared: &Shared) -> backup::Backups {
    backup::Backups::new(shared.paths.root.join("backups"), BACKUP_PREFIX)
}

fn keep(store: &Store) -> usize {
    backup::clamp_keep(prefs::number(store, "backups_to_keep", backup::DEFAULT_KEEP as f64) as i64)
}

/// Makes a backup now and removes the oldest beyond "Backups to keep".
pub fn back_up(shared: &Shared) -> Result<String, String> {
    let b = backups(shared);
    let store = shared.store()?;
    let made = b
        .create_from(&store.conn, backup::Stamp::now())
        .map_err(|e| e.to_string())?;
    let _ = b.prune(keep(&store));
    let _ = store.set_meta(LAST_BACKUP_KEY, &now().to_string());
    Ok(made
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default())
}

/// The daily backup, when automatic backups are on and one is due.
pub fn daily_backup(shared: &Shared) {
    let due = shared
        .store()
        .map(|s| {
            let last = s
                .meta(LAST_BACKUP_KEY)
                .ok()
                .flatten()
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(0);
            backup::due(prefs::flag(&s, "auto_backup", true), last, now())
        })
        .unwrap_or(false);
    if due {
        let _ = back_up(shared);
    }
}

#[derive(Serialize)]
pub struct BackupItem {
    name: String,
    bytes: u64,
    /// "2026-12-14 09:30"
    made: String,
    before_restore: bool,
}

#[derive(Serialize)]
pub struct BackupView {
    folder: String,
    last: Option<i64>,
    list: Vec<BackupItem>,
}

pub fn backup_view(shared: &Shared) -> Result<BackupView, String> {
    let b = backups(shared);
    let last = shared
        .store()?
        .meta(LAST_BACKUP_KEY)
        .ok()
        .flatten()
        .and_then(|v| v.parse().ok());
    Ok(BackupView {
        folder: b.dir().display().to_string(),
        last,
        list: b
            .list()
            .into_iter()
            .map(|f| BackupItem {
                made: format!(
                    "{:04}-{:02}-{:02} {:02}:{:02}",
                    f.made.year, f.made.month, f.made.day, f.made.hour, f.made.minute
                ),
                name: f.name,
                bytes: f.bytes,
                before_restore: f.before_restore,
            })
            .collect(),
    })
}

pub fn open_backups(shared: &Shared) -> Result<(), String> {
    let b = backups(shared);
    let dir = b.ensure_dir().map_err(|e| e.to_string())?;
    crate::launch::show_folder(dir)
}

/// Puts a backup from the backup folder back: the library as it is now is kept as a
/// "before restore" copy first; then the tables are brought up to this version and
/// everything is read again.
pub fn restore(shared: &Arc<Shared>, name: &str) -> Result<(), String> {
    crate::artwork::stop(shared);
    let b = backups(shared);
    let file = b
        .list()
        .into_iter()
        .find(|f| f.name == name)
        .ok_or("That backup is no longer there.")?;
    {
        let mut store = shared.store()?;
        b.restore(
            &mut store.conn,
            &file.path,
            BACKUP_TABLES,
            Store::schema_version(),
            backup::Stamp::now(),
        )
        .map_err(|e| e.to_string())?;
        Store::migrate(&mut store.conn).map_err(|e| e.to_string())?;
        if let Ok(rows) = store.art() {
            shared.art.set_sources(rows);
        }
    }
    shared.emit("library-changed", ());
    refresh_tray(shared);
    #[cfg(windows)]
    crate::play::refresh(shared);
    if let Ok(s) = shared.store() {
        follow_startup(&s);
    }
    Ok(())
}

/* ---------- export and import ---------- */

/// Preferences an imported file may set: the ones this Launched has, with the same meaning.
const IMPORTABLE: &[&str] = &[
    "name",
    "reduce_motion",
    "ui_scale",
    "card_size",
    "theme",
    "glass_clarity",
    "minimize_on_launch",
    "on_game_start",
    "big_picture",
    "auto_install_updates",
    "together_on",
    "close_to_tray",
    "start_minimized",
    "track_play",
    "lib_view",
    "lib_sort",
    "lib_rev",
    "check_updates_on_start",
    "auto_backup",
    "backups_to_keep",
    "online_metadata",
    "import_launcher_playtime",
    "bp_start",
    "bp_pad",
    "bp_guide",
];

/// Launched 2 keeps tags and collections as `|`-separated lists.
fn split(list: &str) -> Vec<String> {
    list.split('|')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// The library as an export file.
pub fn export_text(store: &Store) -> Result<String, String> {
    let rows: Vec<transfer::GameEntry> = {
        let mut stmt = store
            .conn
            .prepare(
                "SELECT g.id,g.title,g.user_title,g.favorite,g.hidden,
                        COALESCE(g.user_tags,g.tags),COALESCE(g.user_cols,g.collections),
                        (SELECT group_concat(DISTINCT i.platform) FROM installs i WHERE i.game_id=g.id)
                 FROM games g WHERE g.removed=0",
            )
            .map_err(|e| e.to_string())?;
        let games = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    transfer::GameEntry {
                        title: r.get(1)?,
                        user_title: r.get(2)?,
                        favorite: r.get::<_, i64>(3)? != 0,
                        hidden: r.get::<_, i64>(4)? != 0,
                        tags: split(&r.get::<_, String>(5).unwrap_or_default()),
                        collections: split(&r.get::<_, String>(6).unwrap_or_default()),
                        platforms: split(&r.get::<_, Option<String>>(7)?.unwrap_or_default()),
                        ..Default::default()
                    },
                ))
            })
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        let hours = crate::ledger::stored(store).unwrap_or_default();
        games
            .into_iter()
            .map(|(id, mut g)| {
                g.launcher_playtime = hours
                    .iter()
                    .filter(|h| h.game_id == id)
                    .filter_map(|h| {
                        Some(transfer::LauncherHours {
                            platform: h.platform.as_str().to_string(),
                            seconds: h.seconds? as i64,
                            observed_at: h.observed_at,
                        })
                    })
                    .collect();
                g
            })
            .collect()
    };
    Ok(transfer::export(&rows, &prefs::own(store), now()))
}

#[derive(Serialize)]
pub struct ImportReport {
    matched: usize,
    changed: usize,
    unmatched: usize,
    settings: bool,
}

/// Applies an export file: only adds or turns on (favourites, hidden, names, tags,
/// collections, launcher hours that are larger), and takes the plain preferences.
pub fn import_text(store: &mut Store, text: &str) -> Result<ImportReport, String> {
    let lib = transfer::parse(text).map_err(|e| e.to_string())?;
    let games: Vec<(i64, String, String)> = {
        let mut stmt = store
            .conn
            .prepare(
                "SELECT g.id,g.title,COALESCE((SELECT i.platform FROM installs i WHERE i.game_id=g.id
                   ORDER BY i.is_default DESC,i.id LIMIT 1),'')
                 FROM games g WHERE g.removed=0",
            )
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        rows
    };
    let local: Vec<transfer::LocalGame<'_>> = games
        .iter()
        .map(|(id, title, platform)| transfer::LocalGame {
            id: *id,
            title,
            platform,
        })
        .collect();
    let plan = transfer::plan(&lib, &local, &prefs::own(store), IMPORTABLE);
    let tx = store.conn.transaction().map_err(|e| e.to_string())?;
    let mut hours: Vec<history::SourceRow> = Vec::new();
    for c in &plan.changes {
        if c.favorite {
            tx.execute("UPDATE games SET favorite=1 WHERE id=?1", [c.id])
                .map_err(|e| e.to_string())?;
        }
        if c.hidden {
            tx.execute("UPDATE games SET hidden=1 WHERE id=?1", [c.id])
                .map_err(|e| e.to_string())?;
        }
        if let Some(t) = &c.user_title {
            tx.execute(
                "UPDATE games SET user_title=?2 WHERE id=?1",
                rusqlite::params![c.id, t],
            )
            .map_err(|e| e.to_string())?;
        }
        for (column, base, add) in [
            ("user_tags", "tags", &c.tags),
            ("user_cols", "collections", &c.collections),
        ] {
            if add.is_empty() {
                continue;
            }
            let now: String = tx
                .query_row(
                    &format!("SELECT COALESCE({column},{base},'') FROM games WHERE id=?1"),
                    [c.id],
                    |r| r.get(0),
                )
                .map_err(|e| e.to_string())?;
            let mut list = split(&now);
            for a in add {
                let a = a.replace('|', " ").trim().to_string();
                if !a.is_empty() && !list.iter().any(|x| x.eq_ignore_ascii_case(&a)) {
                    list.push(a);
                }
            }
            tx.execute(
                &format!("UPDATE games SET {column}=?2 WHERE id=?1"),
                rusqlite::params![c.id, list.join("|")],
            )
            .map_err(|e| e.to_string())?;
        }
        for h in &c.launcher_playtime {
            if let Some(platform) = history::Platform::parse(&h.platform) {
                hours.push(history::SourceRow {
                    game_id: c.id,
                    platform,
                    origin: history::Origin::File,
                    seconds: Some(h.seconds.max(0) as u64),
                    last_played: None,
                    observed_at: h.observed_at,
                });
            }
        }
    }
    crate::ledger::upsert_max(&tx, &hours).map_err(|e| e.to_string())?;
    if let Some(settings) = &plan.settings {
        if prefs::acceptable(settings) {
            tx.execute(
                "INSERT INTO meta(key,value) VALUES('settings',?1)
                 ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                [settings.to_string()],
            )
            .map_err(|e| e.to_string())?;
        }
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(ImportReport {
        matched: plan.matched,
        changed: plan.changes.len(),
        unmatched: plan.unmatched.len(),
        settings: plan.settings.is_some(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library() -> Store {
        let store = Store::open_in_memory().unwrap();
        store
            .conn
            .execute_batch(
                "INSERT INTO games(id,title,source,platform,launch_kind,launch_target) VALUES(1,'Hades','v1:a','steam','exe','C:\\x.exe'),(2,'Celeste','v1:b','epic','exe','C:\\y.exe');
                 INSERT INTO installs(key,game_id,platform,title,launch_kind,launch_target,origin)
                   VALUES('a',1,'steam','Hades','exe','C:\\x.exe','v1'),('b',2,'epic','Celeste','exe','C:\\y.exe','v1');",
            )
            .unwrap();
        store
    }

    #[test]
    fn export_then_import_carries_choices_and_never_adds_hours_twice() {
        let from = library();
        from.conn
            .execute_batch(
                "UPDATE games SET favorite=1,user_title='Hades I',user_tags='rogue|myth|Hack, Slash' WHERE id=1;
                 UPDATE games SET hidden=1 WHERE id=2;",
            )
            .unwrap();
        crate::ledger::upsert_max(
            &from.conn,
            &[history::SourceRow {
                game_id: 1,
                platform: history::Platform::Steam,
                origin: history::Origin::Launcher,
                seconds: Some(7200),
                last_played: Some(100),
                observed_at: 5,
            }],
        )
        .unwrap();
        from.set_meta(
            "settings",
            r#"{"theme":"Light","steamgriddb_key":"x","accent":3}"#,
        )
        .unwrap();
        let text = export_text(&from).unwrap();
        assert!(!text.contains("steamgriddb_key"));

        let mut to = library();
        to.conn
            .execute("UPDATE games SET user_tags='myth|cozy' WHERE id=1", [])
            .unwrap();
        let r = import_text(&mut to, &text).unwrap();
        assert_eq!((r.matched, r.unmatched), (2, 0));
        let (fav, title, tags): (i64, String, String) = to
            .conn
            .query_row(
                "SELECT favorite,user_title,user_tags FROM games WHERE id=1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(
            (fav, title.as_str(), tags.as_str()),
            (1, "Hades I", "myth|cozy|rogue|Hack, Slash")
        );
        // Launched 1's numeric accent is never taken
        assert!(prefs::own(&to).get("accent").is_none());
        let hidden: i64 = to
            .conn
            .query_row("SELECT hidden FROM games WHERE id=2", [], |r| r.get(0))
            .unwrap();
        assert_eq!(hidden, 1);
        assert!(prefs::own(&to).get("theme").is_some());
        // the same file again changes no hours
        import_text(&mut to, &text).unwrap();
        let rows = crate::ledger::stored(&to).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].seconds, Some(7200));
    }

    #[test]
    fn a_backup_is_restored_and_migrated() {
        let dir = std::env::temp_dir().join(format!("launched-desk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let b = backup::Backups::new(dir.join("backups"), BACKUP_PREFIX);
        let mut store = Store::open(&dir.join("library.db")).unwrap();
        store
            .conn
            .execute(
                "INSERT INTO games(id,title,source,platform,launch_kind,launch_target) VALUES(1,'Hades','x','steam','exe','C:\\x.exe')",
                [],
            )
            .unwrap();
        let made = b.create_from(&store.conn, backup::Stamp::now()).unwrap();
        store.conn.execute("DELETE FROM games", []).unwrap();
        b.restore(
            &mut store.conn,
            &made,
            BACKUP_TABLES,
            Store::schema_version(),
            backup::Stamp::now(),
        )
        .unwrap();
        Store::migrate(&mut store.conn).unwrap();
        let n: i64 = store
            .conn
            .query_row("SELECT count(*) FROM games", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 1);
        drop(store);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod startup_tests {
    use super::in_build_folder;
    use std::path::Path;

    #[test]
    fn build_output_never_takes_the_run_entry() {
        assert!(in_build_folder(Path::new(
            r"C:\src\app\target\release\launched.exe"
        )));
        assert!(in_build_folder(Path::new(
            r"C:\src\app\Target\x86_64-pc-windows-msvc\debug\launched.exe"
        )));
        assert!(!in_build_folder(Path::new(
            r"C:\Users\a\AppData\Local\Programs\Launched\launched.exe"
        )));
        assert!(!in_build_folder(Path::new(r"D:\target\launched.exe")));
    }
}

#[cfg(test)]
mod startup_entry_tests {
    use super::same_folder;
    use std::path::Path;

    #[test]
    fn only_an_entry_for_this_folder_is_ours() {
        let here = Path::new(r"C:\Apps\Launched");
        assert!(same_folder(
            r#""c:\apps\launched\launched.exe" --minimized"#,
            here
        ));
        assert!(same_folder(
            r"C:\Apps\Launched\launched.exe --minimized",
            here
        ));
        assert!(!same_folder(r#""C:\Downloads\preview\launched.exe""#, here));
        assert!(!same_folder(r#""C:\Apps\Launched\old\launched.exe""#, here));
    }
}
