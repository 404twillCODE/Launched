#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Launched 2: a fast, quiet game launcher for Windows.

mod art;
mod artwork;
mod care;
mod custom;
mod desk;
mod emulators;
mod finder;
mod foryou;
mod import;
mod launch;
mod ledger;
mod library;
mod manage;
mod paths;
mod play;
mod prefs;
#[cfg(windows)]
mod registry;
mod shortcut;
mod single;
mod store;
mod upgrade;
mod user;

use paths::Paths;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use store::{Details, GameRow, Store};
use tauri::{Emitter, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};

/// Turns off WebView2 features this app does not use, so nothing talks to the network,
/// and keeps the (unused) network service inside the main WebView2 process to save memory.
const BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,\
msEdgeTranslate,msImplicitSignin,msEdgeShopping,AutofillServerCommunication,Translate,\
OptimizationHints,MediaRouter,SpareRendererForSitePerProcess,BackForwardCache \
--disable-background-networking --disable-component-update --disable-domain-reliability \
--enable-features=NetworkServiceInProcess2,NetworkServiceInProcess --disable-sync --no-pings --no-default-browser-check --no-first-run --autoplay-policy=user-gesture-required";

/// Bumped when the import reads more from Launched 1, so existing libraries are refreshed.
const IMPORT_FORMAT: &str = "i8";

/// A value produced once on a background thread and awaited by commands.
struct Gate<T> {
    value: Mutex<Option<T>>,
    ready: Condvar,
}

impl<T: Clone> Gate<T> {
    fn new() -> Self {
        Gate {
            value: Mutex::new(None),
            ready: Condvar::new(),
        }
    }
    fn set(&self, v: T) {
        if let Ok(mut slot) = self.value.lock() {
            *slot = Some(v);
            self.ready.notify_all();
        }
    }
    fn wait(&self) -> Option<T> {
        let mut slot = self.value.lock().ok()?;
        while slot.is_none() {
            slot = self.ready.wait(slot).ok()?;
        }
        slot.clone()
    }
}

#[derive(Clone)]
struct Loaded {
    name: String,
    /// The Launched 1 library that was imported, if one was found.
    source: Option<String>,
    /// A problem worth telling the user about (for example an unreadable library).
    note: Option<String>,
}

struct Shared {
    paths: Paths,
    started: Instant,
    art: Arc<art::Art>,
    loaded: Gate<Loaded>,
    store: OnceLock<Mutex<Store>>,
    shown: AtomicBool,
    app: OnceLock<tauri::AppHandle>,
    tracker: Mutex<Option<playtime::tracker::Tracker>>,
    sizing: Mutex<
        Option<(
            space::size::Sizer,
            Arc<std::sync::atomic::AtomicUsize>,
            usize,
        )>,
    >,
    updates: Mutex<Option<(i64, care::UpdatesView)>>,
    /// The first quick look for games is still running.
    searching: AtomicBool,
    foryou_busy: AtomicBool,
    /// Updating Launched itself.
    upgrade: upgrade::State,
    /// The tray, the close button, the window's place and backups.
    desk: desk::State,
    /// The background search for artwork and details.
    artwork: artwork::State,
    /// The controller watch for the Guide and Start buttons, while Big Picture wants it.
    pad: Mutex<Option<pad::Watch>>,
}

impl Shared {
    fn store(&self) -> Result<std::sync::MutexGuard<'_, Store>, String> {
        self.store
            .get()
            .ok_or("The library is not open.")?
            .lock()
            // a panic elsewhere rolled its transaction back; the data is still whole
            .or_else(|e| Ok(e.into_inner()))
    }

    /// Tells the window something changed in the background.
    fn emit<S: Serialize + Clone>(&self, event: &str, payload: S) {
        if let Some(app) = self.app.get() {
            let _ = app.emit(event, payload);
        }
    }
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Opens the store, refreshes it from Launched 1 if that library changed, and
/// prepares the artwork table. Runs while WebView2 is starting.
fn load(shared: &Shared) -> Loaded {
    let paths = &shared.paths;
    let mut note = None;
    if let Err(e) = paths.ensure() {
        note = Some(format!("Could not create {}: {e}", paths.root.display()));
    }
    let mut store = match Store::open(&paths.db) {
        Ok(s) => s,
        Err(e) => {
            return Loaded {
                name: user::greeting_name(None),
                source: None,
                note: Some(format!("Could not open the Launched 2 library: {e}")),
            }
        }
    };
    let v1_db = paths.v1_db();
    if let Some(v1) = &v1_db {
        // the import format is part of the stamp, so a newer Launched 2 imports again
        let stamp = format!("{IMPORT_FORMAT}|{}", import::stamp(v1));
        if store.meta("v1_stamp").ok().flatten().as_deref() != Some(stamp.as_str()) {
            match import::read_snapshot(v1, &paths.import).and_then(|(lib, read)| {
                import::apply(&mut store, &lib)
                    .map(|_| read)
                    .map_err(|e| e.to_string())
            }) {
                Ok(read) => {
                    let _ = store.set_meta("v1_stamp", &format!("{IMPORT_FORMAT}|{read}"));
                }
                Err(e) => note = Some(e),
            }
        }
    }
    if let Ok(rows) = store.art() {
        shared.art.set_sources(rows);
    }
    let own = settings_of(&store)
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|n| !n.is_empty())
        .map(str::to_string);
    let chosen = own.or_else(|| store.meta("v1_display_name").ok().flatten());
    let name = user::greeting_name(chosen.as_deref());
    let _ = shared.store.set(Mutex::new(store));
    Loaded {
        name,
        source: v1_db.map(|p| p.display().to_string()),
        note,
    }
}

/// Launched 2's own preferences, kept as one JSON object in the store.
fn settings_of(store: &Store) -> serde_json::Value {
    store
        .meta("settings")
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
        .filter(|v| v.is_object())
        .unwrap_or_else(|| serde_json::json!({}))
}

#[derive(Serialize)]
struct LibraryView {
    name: String,
    /// The Windows account's own name, for the Settings page.
    account: String,
    now: i64,
    games: Vec<GameRow>,
    hidden: Vec<GameRow>,
    source: Option<String>,
    note: Option<String>,
    data: String,
    version: &'static str,
    settings: serde_json::Value,
    /// Launched 1's preferences, without secrets.
    v1: serde_json::Value,
    /// Changes whenever the imported library (and so its artwork) changes.
    artv: String,
    /// Launched is still looking for games for the first time.
    searching: bool,
}

#[tauri::command]
async fn library(shared: tauri::State<'_, Arc<Shared>>) -> Result<LibraryView, String> {
    let shared = Arc::clone(&shared);
    tauri::async_runtime::spawn_blocking(move || {
        let loaded = shared.loaded.wait().ok_or("The library did not load.")?;
        let empty = || serde_json::json!({});
        let (games, hidden, settings, v1, stamp) = match shared.store() {
            Ok(store) => (
                store.games(false).map_err(|e| e.to_string())?,
                store.games(true).map_err(|e| e.to_string())?,
                settings_of(&store),
                store
                    .meta("v1_settings")
                    .ok()
                    .flatten()
                    .and_then(|s| serde_json::from_str(&s).ok())
                    .unwrap_or_else(empty),
                store.meta("v1_stamp").ok().flatten().unwrap_or_default(),
            ),
            Err(_) => (Vec::new(), Vec::new(), empty(), empty(), String::new()),
        };
        let artv = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            stamp.hash(&mut h);
            format!("{:x}", h.finish() & 0xffff_ffff)
        };
        Ok(LibraryView {
            name: loaded.name,
            account: user::greeting_name(None),
            now: now(),
            games,
            hidden,
            source: loaded.source,
            note: loaded.note,
            data: shared.paths.root.display().to_string(),
            version: env!("CARGO_PKG_VERSION"),
            settings,
            v1,
            artv,
            searching: shared.searching.load(Ordering::SeqCst),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Runs store and file work off the main thread, so the window never stalls on a slow disk.
async fn blocking<T: Send + 'static>(
    shared: &Arc<Shared>,
    f: impl FnOnce(&Shared) -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let shared = Arc::clone(shared);
    tauri::async_runtime::spawn_blocking(move || f(&shared))
        .await
        .map_err(|e| e.to_string())?
}

const GONE: &str = "That game is no longer in the library.";

#[tauri::command]
async fn favorite(
    shared: tauri::State<'_, Arc<Shared>>,
    id: i64,
    on: bool,
) -> Result<bool, String> {
    blocking(&shared, move |s| {
        s.store()?
            .set_favorite(id, on)
            .map_err(|_| GONE.to_string())
    })
    .await
}

#[tauri::command]
async fn hide(shared: tauri::State<'_, Arc<Shared>>, id: i64, on: bool) -> Result<bool, String> {
    blocking(&shared, move |s| {
        s.store()?.set_hidden(id, on).map_err(|_| GONE.to_string())
    })
    .await
}

/// Stops listing a game that no platform installed. Its files are not touched.
#[tauri::command]
async fn remove(shared: tauri::State<'_, Arc<Shared>>, id: i64) -> Result<(), String> {
    blocking(&shared, move |s| {
        let store = s.store()?;
        store
            .manage_info(id)
            .map_err(|e| e.to_string())?
            .ok_or(GONE)?;
        // remembered, so finding the game again never brings it back
        library::reject_game(&store, id).map_err(|e| e.to_string())?;
        store.remove(id).map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
async fn open_folder(shared: tauri::State<'_, Arc<Shared>>, id: i64) -> Result<(), String> {
    blocking(&shared, move |s| {
        let info = s
            .store()?
            .manage_info(id)
            .map_err(|e| e.to_string())?
            .ok_or(GONE)?;
        launch::show_folder(&manage::folder(&info)?)
    })
    .await
}

/// Shows Launched 2's own data folder.
#[tauri::command]
async fn open_data(shared: tauri::State<'_, Arc<Shared>>) -> Result<(), String> {
    blocking(&shared, |s| launch::show_folder(&s.paths.root)).await
}

/// What uninstalling would do, shown for confirmation before anything happens.
#[tauri::command]
async fn uninstall_plan(
    shared: tauri::State<'_, Arc<Shared>>,
    id: i64,
    install: Option<i64>,
) -> Result<care::UninstallPlan, String> {
    blocking(&shared, move |s| care::uninstall_plan(s, id, install)).await
}

/// Carries out a confirmed uninstall and watches for the game to go.
#[tauri::command]
async fn uninstall(
    shared: tauri::State<'_, Arc<Shared>>,
    id: i64,
    install: i64,
    kind: String,
) -> Result<String, String> {
    let shared = Arc::clone(&shared);
    tauri::async_runtime::spawn_blocking(move || care::uninstall(&shared, id, install, &kind))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn space(shared: tauri::State<'_, Arc<Shared>>) -> Result<care::SpaceView, String> {
    let shared = Arc::clone(&shared);
    tauri::async_runtime::spawn_blocking(move || care::space_view(&shared))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn updates(
    shared: tauri::State<'_, Arc<Shared>>,
    fresh: bool,
) -> Result<care::UpdatesView, String> {
    blocking(&shared, move |s| care::updates(s, fresh)).await
}

#[tauri::command]
async fn open_update(
    shared: tauri::State<'_, Arc<Shared>>,
    appid: u32,
    play: bool,
) -> Result<(), String> {
    blocking(&shared, move |s| care::open_update(s, appid, play)).await
}

#[tauri::command]
async fn week(
    shared: tauri::State<'_, Arc<Shared>>,
    offset_minutes: i64,
) -> Result<play::WeekView, String> {
    let offset = offset_minutes.clamp(-14 * 60, 14 * 60) * 60;
    blocking(&shared, move |s| play::week(s, offset)).await
}

#[tauri::command]
async fn set_track(
    shared: tauri::State<'_, Arc<Shared>>,
    id: i64,
    on: Option<bool>,
) -> Result<(), String> {
    let shared = Arc::clone(&shared);
    tauri::async_runtime::spawn_blocking(move || {
        shared
            .store()?
            .set_track(id, on)
            .map_err(|_| GONE.to_string())?;
        play::refresh(&shared);
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn for_you(
    shared: tauri::State<'_, Arc<Shared>>,
    refresh: bool,
) -> Result<foryou::ForYou, String> {
    blocking(&shared, move |s| foryou::for_you(s, refresh)).await
}

#[tauri::command]
async fn open_offer(shared: tauri::State<'_, Arc<Shared>>, url: String) -> Result<(), String> {
    blocking(&shared, move |s| foryou::open_offer(s, &url)).await
}

/// Adds a program the user picks. Returns its game id, or nothing if they cancelled.
#[tauri::command]
async fn add_game(
    window: WebviewWindow,
    shared: tauri::State<'_, Arc<Shared>>,
) -> Result<Option<i64>, String> {
    let owner = window.hwnd().map(|h| h.0 as isize).unwrap_or(0);
    let shared = Arc::clone(&shared);
    tauri::async_runtime::spawn_blocking(move || {
        let Some(exe) = user::pick_program(owner) else {
            return Ok(None);
        };
        launch::plan(launch::Spec {
            kind: "exe",
            target: &exe.to_string_lossy(),
            args: "",
            working_dir: None,
            available: true,
        })?;
        let title = exe
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "New game".into());
        let (id, _) = shared
            .store()?
            .add_program(&exe, &title, now())
            .map_err(|e| e.to_string())?;
        if let Ok(rows) = shared.store()?.art() {
            shared.art.set_sources(rows);
        }
        play::refresh(&shared);
        // its pictures and details, as for a game the search found
        let _ = artwork::start(&shared, Some(id), false);
        Ok(Some(id))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// What the details page shows beyond the library list.
#[tauri::command]
async fn details(shared: tauri::State<'_, Arc<Shared>>, id: i64) -> Result<Details, String> {
    blocking(&shared, move |s| {
        let store = s.store()?;
        let mut d = store
            .details(id)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| GONE.to_string())?;
        let genres: String = store
            .conn
            .query_row("SELECT genres FROM games WHERE id=?1", [id], |r| r.get(0))
            .unwrap_or_default();
        d.track_default = library::tracked_by_default(&genres);
        d.history = ledger::summary(&store, id);
        d.copies = store.copies(id).map_err(|e| e.to_string())?;
        if d.copies.len() < 2 {
            d.copies.clear();
        }
        Ok(d)
    })
    .await
}

/// Start with Windows (and whether that start stays in the tray), for this Windows account.
#[tauri::command]
async fn set_startup(
    shared: tauri::State<'_, Arc<Shared>>,
    on: bool,
    minimized: bool,
) -> Result<(), String> {
    blocking(&shared, move |_| desk::apply_startup(on, minimized)).await
}

/// "Back up now": returns the new file's name.
#[tauri::command]
async fn backup_now(shared: tauri::State<'_, Arc<Shared>>) -> Result<String, String> {
    blocking(&shared, desk::back_up).await
}

/// The backups there are, newest first.
#[tauri::command]
async fn backups(shared: tauri::State<'_, Arc<Shared>>) -> Result<desk::BackupView, String> {
    blocking(&shared, desk::backup_view).await
}

#[tauri::command]
async fn open_backups(shared: tauri::State<'_, Arc<Shared>>) -> Result<(), String> {
    blocking(&shared, desk::open_backups).await
}

/// Puts a backup back (the library as it is now is kept as a copy first).
#[tauri::command]
async fn restore_backup(shared: tauri::State<'_, Arc<Shared>>, name: String) -> Result<(), String> {
    let shared = Arc::clone(&shared);
    tauri::async_runtime::spawn_blocking(move || desk::restore(&shared, &name))
        .await
        .map_err(|e| e.to_string())?
}

/// Saves favourites, hidden games, names, tags, collections, launcher hours and settings
/// to a file the user picks. `None` when cancelled.
#[tauri::command]
async fn export_library(
    window: WebviewWindow,
    shared: tauri::State<'_, Arc<Shared>>,
) -> Result<Option<String>, String> {
    let owner = window.hwnd().map(|h| h.0 as isize).unwrap_or(0);
    blocking(&shared, move |s| {
        let Some(file) = user::save_json(owner, "Export library data", "Launched library.json")
        else {
            return Ok(None);
        };
        let text = desk::export_text(&*s.store()?)?;
        std::fs::write(&file, text).map_err(|e| format!("Could not save the file: {e}"))?;
        Ok(Some(file.display().to_string()))
    })
    .await
}

/// Reads an export file the user picks (from Launched 1 or 2). `None` when cancelled.
#[tauri::command]
async fn import_library(
    window: WebviewWindow,
    shared: tauri::State<'_, Arc<Shared>>,
) -> Result<Option<desk::ImportReport>, String> {
    let owner = window.hwnd().map(|h| h.0 as isize).unwrap_or(0);
    let report = blocking(&shared, move |s| {
        let Some(file) = user::pick_data(
            owner,
            "Import library data",
            "Launched library (*.json)",
            "*.json",
        ) else {
            return Ok(None);
        };
        let meta = std::fs::metadata(&file).map_err(|e| e.to_string())?;
        if meta.len() > system::transfer::MAX_FILE_BYTES as u64 {
            return Err("That file is too big to be a Launched export.".into());
        }
        let text = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
        let report = desk::import_text(&mut *s.store()?, &text)?;
        Ok(Some(report))
    })
    .await?;
    if report.is_some() {
        shared.emit("library-changed", ());
    }
    Ok(report)
}

/// "Sync now": reads the hours and dates the launchers saved on this PC.
#[tauri::command]
async fn history_sync(shared: tauri::State<'_, Arc<Shared>>) -> Result<ledger::SyncReport, String> {
    let r = blocking(&shared, ledger::sync).await?;
    shared.emit("library-changed", ());
    Ok(r)
}

/// Reads a playtime file (JSON or CSV) the user picks. `None` when cancelled; otherwise
/// (games matched, records that matched none).
#[tauri::command]
async fn history_import(
    window: WebviewWindow,
    shared: tauri::State<'_, Arc<Shared>>,
) -> Result<Option<(usize, usize)>, String> {
    let owner = window.hwnd().map(|h| h.0 as isize).unwrap_or(0);
    let r = blocking(&shared, move |s| {
        let Some(file) = user::pick_data(
            owner,
            "Import playtime file",
            "Playtime history (*.json, *.csv)",
            "*.json;*.csv",
        ) else {
            return Ok(None);
        };
        ledger::import_file(s, &file).map(Some)
    })
    .await?;
    if r.is_some() {
        shared.emit("library-changed", ());
    }
    Ok(r)
}

/// The last sync's report, for the Launchers settings.
#[tauri::command]
async fn history_state(
    shared: tauri::State<'_, Arc<Shared>>,
) -> Result<Option<serde_json::Value>, String> {
    blocking(&shared, |s| Ok(ledger::last_sync(&*s.store()?))).await
}

/// Makes one installed copy the one Play starts.
#[tauri::command]
async fn default_copy(
    shared: tauri::State<'_, Arc<Shared>>,
    id: i64,
    copy: i64,
) -> Result<(), String> {
    let changed = blocking(&shared, move |s| {
        s.store()?.make_default(id, copy).map_err(|e| e.to_string())
    })
    .await?;
    if !changed {
        return Err(GONE.into());
    }
    shared.emit("library-changed", ());
    Ok(())
}

/// Whether the window is waiting in the tray (a hidden start), so the page can rest.
#[tauri::command]
fn in_tray(window: WebviewWindow, shared: tauri::State<'_, Arc<Shared>>) -> bool {
    shared.desk.hidden_start.load(Ordering::SeqCst) && !window.is_visible().unwrap_or(true)
}

/// Where the artwork search stands, for the Artwork settings.
#[tauri::command]
async fn art_state(shared: tauri::State<'_, Arc<Shared>>) -> Result<artwork::RunView, String> {
    blocking(&shared, artwork::view).await
}

/// Looks for artwork and details again: every game, or one (`id`); `force` asks again
/// even where nothing is missing.
#[tauri::command]
async fn art_refresh(
    shared: tauri::State<'_, Arc<Shared>>,
    id: Option<i64>,
    force: bool,
) -> Result<(), String> {
    let shared = Arc::clone(&shared);
    tauri::async_runtime::spawn_blocking(move || artwork::start(&shared, id, force))
        .await
        .map_err(|e| e.to_string())?
}

/// Removes downloaded artwork; it is found again later.
#[tauri::command]
async fn art_clear(shared: tauri::State<'_, Arc<Shared>>) -> Result<u64, String> {
    blocking(&shared, artwork::clear).await
}

/// Saves the user's SteamGridDB key (empty removes it).
#[tauri::command]
async fn art_key(shared: tauri::State<'_, Arc<Shared>>, key: String) -> Result<(), String> {
    blocking(&shared, move |s| artwork::set_key(s, &key)).await
}

/// Starts or stops watching the controller's Guide and Start buttons. Each press is sent
/// to the window as a `pad` event; Guide also brings the window forward when "Open with
/// the Guide button" is on. Returns whether a controller watch is running.
#[tauri::command]
async fn pad_watch(shared: tauri::State<'_, Arc<Shared>>, on: bool) -> Result<bool, String> {
    let shared = Arc::clone(&shared);
    tauri::async_runtime::spawn_blocking(move || {
        let mut slot = shared.pad.lock().map_err(|e| e.to_string())?;
        if !on {
            // dropping the watch stops its thread
            *slot = None;
            return Ok(false);
        }
        if slot.is_none() {
            let s = Arc::clone(&shared);
            *slot = pad::watch(move |b| {
                let name = match b {
                    pad::Button::Guide => "guide",
                    pad::Button::Start => "start",
                };
                let guide_wakes = b == pad::Button::Guide
                    && s.store()
                        .map(|st| prefs::flag(&st, "bp_guide", false))
                        .unwrap_or(false);
                if guide_wakes {
                    let s2 = Arc::clone(&s);
                    if let Some(app) = s.app.get() {
                        let _ = app.run_on_main_thread(move || desk::show(&s2));
                    }
                }
                s.emit("pad", name);
            });
        }
        Ok(slot.is_some())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// "Open launcher", so the user can sign in there.
#[tauri::command]
fn open_launcher(platform: String) -> Result<(), String> {
    ledger::open_launcher(&platform)
}

fn tauri_glue_present(app: &tauri::AppHandle) -> bool {
    system::tauri_glue::present(app)
}

/// `--launch <Launched 1 id>`: starts that game without opening a window. Returns the
/// process exit code.
fn launch_only(paths: &Paths, v1_id: i64) -> i32 {
    let fail = |msg: &str| {
        user::message("Launched", msg);
        1
    };
    let shared = Shared {
        art: art::Art::new(paths.thumbs.clone(), 1),
        paths: paths.clone(),
        started: Instant::now(),
        loaded: Gate::new(),
        store: OnceLock::new(),
        shown: AtomicBool::new(false),
        app: OnceLock::new(),
        tracker: Mutex::new(None),
        sizing: Mutex::new(None),
        updates: Mutex::new(None),
        searching: AtomicBool::new(false),
        foryou_busy: AtomicBool::new(false),
        upgrade: upgrade::State::default(),
        desk: desk::State::new(),
        artwork: artwork::State::default(),
        pad: Mutex::new(None),
    };
    // the same opening as a normal start: the folder, the tables and Launched 1's library
    let loaded = load(&shared);
    let Ok(store) = shared.store() else {
        return fail(
            &loaded
                .note
                .unwrap_or_else(|| "The library could not be opened.".into()),
        );
    };
    let Some(id) = store.by_v1_id(v1_id).ok().flatten() else {
        return fail("That game is no longer in the library.");
    };
    drop(store);
    match start_game(&shared, id) {
        Ok(_) => 0,
        Err(e) => fail(&e),
    }
}

/// Where updating Launched itself stands.
#[tauri::command]
fn app_update(shared: tauri::State<'_, Arc<Shared>>) -> upgrade::View {
    upgrade::view(&shared)
}

/// Looks for a newer Launched now; a found one downloads in the background.
#[tauri::command]
fn app_update_check(shared: tauri::State<'_, Arc<Shared>>) -> upgrade::View {
    upgrade::check(&shared);
    upgrade::view(&shared)
}

/// Installs a downloaded update now: Launched closes and opens again as the new version.
#[tauri::command]
fn app_update_restart(shared: tauri::State<'_, Arc<Shared>>) -> Result<(), String> {
    upgrade::restart(&shared)
}

/// Opens a page of Launched's own: the release notes or the installer download.
#[tauri::command]
fn open_project(which: String) -> Result<(), String> {
    let url = match which.as_str() {
        "releases" => upgrade::RELEASES,
        "project" => "https://github.com/404twillCODE/Launched",
        _ => return Err("Unknown page.".into()),
    };
    launch::open_url(url)
}

/// Lets the user pick a picture for a game's cover, background or logo. Returns false if
/// they cancelled.
#[tauri::command]
async fn set_art(
    window: WebviewWindow,
    shared: tauri::State<'_, Arc<Shared>>,
    id: i64,
    kind: String,
) -> Result<bool, String> {
    let kind = custom::ArtKind::parse(&kind).ok_or("Unknown kind of artwork.")?;
    let owner = window.hwnd().map(|h| h.0 as isize).unwrap_or(0);
    blocking(&shared, move |s| {
        let what = match kind {
            custom::ArtKind::Cover => "Choose a cover",
            custom::ArtKind::Background => "Choose a background",
            custom::ArtKind::Logo => "Choose a logo",
        };
        let Some(file) = user::pick_image(owner, what) else {
            return Ok(false);
        };
        let copy = custom::copy_art(&s.paths.root, id, kind, &file)?;
        let store = s.store()?;
        custom::use_art(&store, &s.paths.root, id, kind, &copy)?;
        if let Ok(rows) = store.art() {
            s.art.set_sources(rows);
        }
        Ok(true)
    })
    .await
}

/// Goes back to the artwork Launched 1 or the launcher has for a game.
#[tauri::command]
async fn reset_art(
    shared: tauri::State<'_, Arc<Shared>>,
    id: i64,
    kind: String,
) -> Result<(), String> {
    let kind = custom::ArtKind::parse(&kind).ok_or("Unknown kind of artwork.")?;
    blocking(&shared, move |s| {
        let store = s.store()?;
        custom::reset_art(&store, &s.paths.root, id, kind)?;
        if let Ok(rows) = store.art() {
            s.art.set_sources(rows);
        }
        Ok(())
    })
    .await
}

/// Renames a game in Launched; an empty name goes back to the original one.
#[tauri::command]
async fn rename(
    shared: tauri::State<'_, Arc<Shared>>,
    id: i64,
    title: Option<String>,
) -> Result<(), String> {
    blocking(&shared, move |s| {
        custom::rename(&*s.store()?, id, title.as_deref())
    })
    .await
}

/// Saves a game's launch options; with neither given, goes back to the original ones.
#[tauri::command]
async fn set_launch(
    shared: tauri::State<'_, Arc<Shared>>,
    id: i64,
    args: Option<String>,
    wd: Option<String>,
) -> Result<(), String> {
    blocking(&shared, move |s| {
        let options = match (&args, &wd) {
            (None, None) => None,
            _ => Some((args.as_deref().unwrap_or(""), wd.as_deref().unwrap_or(""))),
        };
        custom::set_launch(&*s.store()?, id, options)
    })
    .await
}

/// Sets a game's tags or collections. Returns them as saved.
#[tauri::command]
async fn set_labels(
    shared: tauri::State<'_, Arc<Shared>>,
    id: i64,
    collections: bool,
    labels: Vec<String>,
) -> Result<Vec<String>, String> {
    blocking(&shared, move |s| {
        custom::set_labels(&*s.store()?, id, collections, &labels)
    })
    .await
}

/// Puts a shortcut that starts the game on the Desktop. Returns its file name.
#[tauri::command]
async fn desktop_shortcut(
    shared: tauri::State<'_, Arc<Shared>>,
    id: i64,
) -> Result<String, String> {
    blocking(&shared, move |s| {
        let (info, icon) = {
            let store = s.store()?;
            (
                store
                    .launch_info(id)
                    .map_err(|e| e.to_string())?
                    .ok_or(GONE)?,
                custom::icon_source(&store, id),
            )
        };
        let plan = shortcut::plan(&info, icon)?;
        let path = shortcut::write(&plan, &shortcut::desktop()?, &info.title)?;
        Ok(path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default())
    })
    .await
}

/// Recorded play time per local day and game over the last year: `[day, game, seconds]`.
#[tauri::command]
async fn daily(
    shared: tauri::State<'_, Arc<Shared>>,
    offset_minutes: i64,
) -> Result<Vec<[i64; 3]>, String> {
    let offset = offset_minutes.clamp(-14 * 60, 14 * 60) * 60;
    blocking(&shared, move |s| {
        s.store()?
            .daily(now() - 400 * 86_400, offset)
            .map_err(|e| e.to_string())
    })
    .await
}

/// Saves Launched 2's preferences (a small JSON object of simple values).
#[tauri::command]
async fn save_settings(
    shared: tauri::State<'_, Arc<Shared>>,
    settings: serde_json::Value,
) -> Result<(), String> {
    if !prefs::acceptable(&settings) {
        return Err("Those settings could not be saved.".into());
    }
    let text = settings.to_string();
    let shared = Arc::clone(&shared);
    tauri::async_runtime::spawn_blocking(move || {
        shared
            .store()?
            .set_meta("settings", &text)
            .map_err(|e| e.to_string())?;
        // recording play time follows its switch
        play::refresh(&shared);
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Serialize)]
struct Played {
    at: i64,
    /// Something to tell the user about how it was started, if anything.
    note: Option<String>,
}

/// Starts a game.
#[tauri::command]
async fn play(
    window: WebviewWindow,
    shared: tauri::State<'_, Arc<Shared>>,
    id: i64,
    copy: Option<i64>,
) -> Result<Played, String> {
    let (at, note, then) = blocking(&shared, move |s| start_copy(s, id, copy)).await?;
    desk::refresh_tray(&shared);
    // get out of the way so the launcher costs nothing while the game runs
    desk::make_way(&shared, &window, then);
    Ok(Played { at, note })
}

/// Starts a game (from the window, the tray or `--launch`): returns when it was started,
/// a note for the user, and whether the window should get out of the way.
fn start_game(s: &Shared, id: i64) -> Result<(i64, Option<String>, OnStart), String> {
    start_copy(s, id, None)
}

/// Starts a game, or one particular installed copy of it.
fn start_copy(
    s: &Shared,
    id: i64,
    copy: Option<i64>,
) -> Result<(i64, Option<String>, OnStart), String> {
    let (info, prefs) = {
        let store = s.store()?;
        let info = match copy {
            None => store.launch_info(id),
            Some(c) => store.copy_launch(id, c),
        };
        (
            info.map_err(|e| e.to_string())?.ok_or(GONE)?,
            settings_of(&store),
        )
    };
    let game = launch::Spec {
        kind: &info.kind,
        target: &info.target,
        args: &info.args,
        working_dir: info.working_dir.as_deref(),
        available: info.available,
    };
    // Escape from Tarkov is started through its own launcher, as Launched 1 did
    let redirect = match info.kind.as_str() {
        "exe" => launch::battlestate(std::path::Path::new(&info.target)),
        _ => None,
    };
    let note = match redirect {
        Some((name, launcher)) => {
            // make sure the game itself is a valid local program before going further
            launch::plan(game)?;
            let launcher = launcher?;
            let target = launcher.to_string_lossy().into_owned();
            launch::execute(&launch::plan(launch::Spec {
                kind: "exe",
                target: &target,
                // the game's own arguments do not belong to its launcher
                args: "",
                working_dir: None,
                available: true,
            })?)?;
            Some(format!(
                "Opened the Battlestate Games Launcher. Select {name} and press Play there."
            ))
        }
        None => {
            launch::execute(&launch::plan(game)?)?;
            None
        }
    };
    let at = now();
    let _ = s.store()?.mark_played(id, at);
    play::launched(s, id);
    Ok((at, note, on_game_start(&prefs)))
}

/// What the window does when a game starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum OnStart {
    Tray,
    Minimise,
    Stay,
}

/// The chosen behaviour. Not chosen yet: the tray, unless "Minimise when you launch a
/// game" had been switched off.
fn on_game_start(prefs: &serde_json::Value) -> OnStart {
    match prefs.get("on_game_start").and_then(|v| v.as_str()) {
        Some("tray") => OnStart::Tray,
        Some("minimise") => OnStart::Minimise,
        Some("stay") => OnStart::Stay,
        _ if prefs.get("minimize_on_launch").and_then(|v| v.as_bool()) == Some(false) => {
            OnStart::Stay
        }
        _ => OnStart::Tray,
    }
}

/// The emulators set up (Settings, Launchers).
#[tauri::command]
async fn emulators(
    shared: tauri::State<'_, Arc<Shared>>,
) -> Result<Vec<emulators::Emulator>, String> {
    blocking(&shared, |s| Ok(emulators::list(&*s.store()?))).await
}

/// Saves the emulators and looks for their ROMs.
#[tauri::command]
async fn save_emulators(
    shared: tauri::State<'_, Arc<Shared>>,
    list: Vec<emulators::Emulator>,
) -> Result<(), String> {
    let shared = Arc::clone(&shared);
    tauri::async_runtime::spawn_blocking(move || {
        emulators::save(&mut *shared.store()?, &list, &|exe| {
            launch::plan(launch::Spec {
                kind: "exe",
                target: exe,
                args: "",
                working_dir: None,
                available: true,
            })
            .map(|_| ())
        })?;
        shared.emit("library-changed", 0);
        finder::rescan(&shared);
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Windows' own dialog for an emulator's program or its ROM folder.
#[tauri::command]
async fn pick_path(window: WebviewWindow, folder: bool) -> Result<Option<String>, String> {
    let owner = window.hwnd().map(|h| h.0 as isize).unwrap_or(0);
    tauri::async_runtime::spawn_blocking(move || {
        let chosen = if folder {
            user::pick_folder(owner, "The folder the ROMs are in")
        } else {
            user::pick_emulator(owner)
        };
        chosen.map(|p| p.display().to_string())
    })
    .await
    .map_err(|e| e.to_string())
}

/// The interface has painted its first frame: show the window.
#[tauri::command]
fn ready(window: WebviewWindow, shared: tauri::State<'_, Arc<Shared>>) {
    reveal(&window, &shared);
    if let Some(path) = std::env::var_os("LAUNCHED2_TRACE") {
        use std::io::Write;
        let wall = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(
                f,
                "ready since_main_ms={} wall_ms={wall}",
                shared.started.elapsed().as_millis()
            );
        }
    }
}

fn reveal(window: &WebviewWindow, shared: &Shared) {
    // not before the saved place is applied and a hidden start is decided
    shared.desk.wanted.store(true, Ordering::SeqCst);
    if !shared.desk.prepared.load(Ordering::SeqCst) {
        return;
    }
    if shared.desk.hidden_start.load(Ordering::SeqCst) {
        return;
    }
    if !shared.shown.swap(true, Ordering::SeqCst) {
        let _ = window.show();
        let _ = window.set_focus();
        // placing the window while it was hidden told WebView2 it was out of sight
        memory_target(window, false);
        let _ = window.emit("minimized", false);
    }
}

/// Scales the whole interface (Settings, Interface scale).
#[tauri::command]
fn zoom(window: WebviewWindow, scale: f64) -> Result<(), String> {
    if !scale.is_finite() {
        return Err("Not a scale.".into());
    }
    window
        .set_zoom(scale.clamp(0.8, 1.6))
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn window_op(window: WebviewWindow, op: &str) -> Result<(), String> {
    let r = match op {
        "min" => window.minimize(),
        "max" => {
            if window.is_maximized().unwrap_or(false) {
                window.unmaximize()
            } else {
                window.maximize()
            }
        }
        "close" => window.close(),
        _ => return Err(format!("unknown window action {op}")),
    };
    r.map_err(|e| e.to_string())
}

/// Only the Glass theme lets the desktop through. The others are solid: maximised beside a
/// taskbar that hides itself, Windows leaves the bottom pixel of the screen unpainted, and
/// a see-through window showed whatever was behind it there, as a bright line.
#[tauri::command]
fn see_through(window: WebviewWindow, on: bool) {
    #[cfg(windows)]
    if std::env::var_os("LAUNCHED_OPAQUE").is_none() {
        use windows_sys::Win32::Graphics::Dwm::{
            DwmEnableBlurBehindWindow, DWM_BB_BLURREGION, DWM_BB_ENABLE, DWM_BLURBEHIND,
        };
        use windows_sys::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject};
        if let Ok(hwnd) = window.hwnd() {
            // SAFETY: the handle is this window's own; the region lives through the call
            // and is freed after it. An empty region is how the window was made see-through.
            unsafe {
                let region = CreateRectRgn(0, 0, -1, -1);
                let blur = DWM_BLURBEHIND {
                    // a region is refused when switching it off
                    dwFlags: DWM_BB_ENABLE | if on { DWM_BB_BLURREGION } else { 0 },
                    fEnable: i32::from(on),
                    hRgnBlur: region,
                    fTransitionOnMaximized: 0,
                };
                DwmEnableBlurBehindWindow(hwnd.0 as _, &blur);
                DeleteObject(region as _);
            }
        }
    }
    #[cfg(not(windows))]
    let _ = (window, on);
}

/// Asks WebView2 to give memory back while the window is minimised (for example while a
/// game is running), and to work normally again once it is restored.
fn memory_target(window: &WebviewWindow, low: bool) {
    #[cfg(windows)]
    {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
        };
        use windows_core::Interface;
        let _ = window.with_webview(move |webview| {
            let level = if low {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
            } else {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
            };
            // SAFETY: called on the thread that owns the WebView2 controller, as with_webview guarantees.
            unsafe {
                // hidden (in the tray): Chromium also stops drawing the page
                let _ = webview.controller().SetIsVisible(!low);
                if let Ok(core) = webview.controller().CoreWebView2() {
                    if let Ok(core) = core.cast::<ICoreWebView2_19>() {
                        let _ = core.SetMemoryUsageTargetLevel(level);
                    }
                }
            }
        });
    }
}

/// The interface draws its own context menu; the browser's own one never appears.
fn no_default_menus(window: &WebviewWindow) {
    #[cfg(windows)]
    {
        let _ = window.with_webview(|webview| {
            // SAFETY: called on the thread that owns the WebView2 controller, as with_webview guarantees.
            unsafe {
                if let Ok(settings) = webview
                    .controller()
                    .CoreWebView2()
                    .and_then(|c| c.Settings())
                {
                    let _ = settings.SetAreDefaultContextMenusEnabled(false);
                }
            }
        });
    }
}

/// Whether WebView2 can really start: asked of the WebView2 loader itself, so a runtime
/// the registry does not show is not mistaken for a missing one.
fn webview2_loads() -> bool {
    use webview2_com::Microsoft::Web::WebView2::Win32::GetAvailableCoreWebView2BrowserVersionString;
    let mut version = windows_core::PWSTR::null();
    // SAFETY: the loader fills `version` with a CoTaskMem string, freed below.
    let ok = unsafe {
        GetAvailableCoreWebView2BrowserVersionString(windows_core::PCWSTR::null(), &mut version)
    }
    .is_ok()
        && !version.is_null();
    if !version.is_null() {
        // SAFETY: allocated by the loader with CoTaskMemAlloc.
        unsafe { windows::Win32::System::Com::CoTaskMemFree(Some(version.0 as _)) };
    }
    ok
}

fn main() {
    // the update helper is this same program started with --apply-update
    if let Some(code) = self_update::run_helper_if_requested() {
        std::process::exit(code);
    }
    let paths = Paths::resolve();
    let start = system::args::parse(std::env::args_os());
    // `--launch <id>` (Launched 1's desktop shortcuts): start the game and leave, as before;
    // no window, so no WebView2 needed
    if let Some(v1_id) = start.launch {
        std::process::exit(launch_only(&paths, v1_id));
    }
    // without WebView2 there is no window: say so, and offer Microsoft's download (only
    // when the loader agrees it is really missing)
    if self_update::webview2::runtime_version().is_none()
        && !webview2_loads()
        && !self_update::webview2::ensure_runtime()
    {
        return;
    }
    let started = Instant::now();
    // a second start brings the open window forward instead of opening another
    let _instance = match single::claim(&paths.root) {
        Some(guard) => guard,
        None => {
            if !single::signal(&paths.root) {
                single::bring_forward();
            }
            return;
        }
    };
    let shared = Arc::new(Shared {
        art: art::Art::new(paths.thumbs.clone(), 2),
        paths,
        started,
        loaded: Gate::new(),
        store: OnceLock::new(),
        shown: AtomicBool::new(false),
        app: OnceLock::new(),
        tracker: Mutex::new(None),
        sizing: Mutex::new(None),
        updates: Mutex::new(None),
        searching: AtomicBool::new(false),
        foryou_busy: AtomicBool::new(false),
        upgrade: upgrade::State::default(),
        desk: desk::State::new(),
        artwork: artwork::State::default(),
        pad: Mutex::new(None),
    });
    {
        let shared = Arc::clone(&shared);
        std::thread::spawn(move || {
            let loaded = load(&shared);
            // games already listed are no longer "being found for the first time"
            let empty = shared
                .store()
                .map(|s| s.games(false).map(|g| g.is_empty()).unwrap_or(true))
                .unwrap_or(true);
            shared.searching.store(empty, Ordering::SeqCst);
            shared.loaded.set(loaded);
            play::refresh(&shared);
            finder::start(&shared);
            upgrade::tidy(&shared);
            let _ = artwork::start(&shared, None, false);
            // the hours launchers saved on this PC, as Launched 1 read them at start
            if ledger::sync_if_wanted(&shared) {
                shared.emit("library-changed", ());
            }
            desk::daily_backup(&shared);
            if let Ok(s) = shared.store() {
                desk::follow_startup(&s);
            }
            desk::refresh_tray(&shared);
            let check = shared
                .store()
                .map(|s| prefs::flag(&s, "check_updates_on_start", true))
                .unwrap_or(false)
                && !desk::test_copy();
            if check {
                upgrade::check(&shared);
            }
        });
    }

    let art = Arc::clone(&shared.art);
    let setup_shared = Arc::clone(&shared);
    let exit_shared = Arc::clone(&shared);
    tauri::Builder::default()
        .manage(Arc::clone(&shared))
        .manage(together::commands::Together::new({
            let s = Arc::clone(&shared);
            move || {
                let Ok(store) = s.store() else {
                    return Vec::new();
                };
                together::store_ids(&store.conn).unwrap_or_default()
            }
        }))
        .register_asynchronous_uri_scheme_protocol("art", move |_ctx, request, responder| {
            art.request(request.uri().path(), move |r| responder.respond(r));
        })
        .invoke_handler(tauri::generate_handler![
            library,
            favorite,
            hide,
            remove,
            open_folder,
            open_data,
            uninstall_plan,
            uninstall,
            space,
            updates,
            open_update,
            week,
            set_track,
            for_you,
            open_offer,
            add_game,
            details,
            set_art,
            reset_art,
            rename,
            set_launch,
            set_labels,
            desktop_shortcut,
            app_update,
            app_update_check,
            app_update_restart,
            open_project,
            set_startup,
            backup_now,
            backups,
            open_backups,
            restore_backup,
            export_library,
            import_library,
            in_tray,
            default_copy,
            art_state,
            art_refresh,
            art_clear,
            art_key,
            pad_watch,
            history_sync,
            history_import,
            history_state,
            open_launcher,
            daily,
            save_settings,
            emulators,
            save_emulators,
            pick_path,
            together::commands::together_enabled,
            together::commands::together_open,
            together::commands::together_games,
            together::commands::together_look,
            together::commands::together_action,
            together::commands::together_leave,
            together::commands::together_state,
            play,
            ready,
            zoom,
            window_op,
            see_through
        ])
        .setup(move |app| {
            let _ = setup_shared.app.set(app.handle().clone());
            let (w, h) = app
                .primary_monitor()
                .ok()
                .flatten()
                .map(|m| {
                    let s = m.size().to_logical::<f64>(m.scale_factor());
                    ((s.width * 0.86).min(1600.0), (s.height * 0.86).min(1000.0))
                })
                .unwrap_or((1360.0, 860.0));
            let transparent = std::env::var_os("LAUNCHED_OPAQUE").is_none();
            let window =
                WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                    .title("Launched")
                    .decorations(false)
                    .visible(false)
                    .inner_size(w.max(1060.0), h.max(600.0))
                    .min_inner_size(1060.0, 560.0)
                    .center()
                    // see-through, as in Launched 1, so the Glass theme shows the desktop;
                    // the other themes paint the whole page (LAUNCHED_OPAQUE turns it off)
                    .transparent(transparent)
                    .background_color(tauri::window::Color(
                        10,
                        12,
                        18,
                        if transparent { 0 } else { 255 },
                    ))
                    .data_directory(setup_shared.paths.webview.clone())
                    .additional_browser_args(BROWSER_ARGS)
                    .build()?;

            // never leave the user without a window, even if the page fails to report in
            let (late, late_shared) = (window.clone(), Arc::clone(&setup_shared));
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(4));
                reveal(&late, &late_shared);
            });

            no_default_menus(&window);
            // where the window was last time, the tray, and whether this start stays there
            // the window's place, the tray and a hidden start need the library: done on
            // the main thread once it is open; the window is shown only after that
            {
                let s = Arc::clone(&setup_shared);
                let w = window.clone();
                std::thread::spawn(move || {
                    let _ = s.loaded.wait();
                    let s2 = Arc::clone(&s);
                    let posted = s.app.get().is_some_and(|app| {
                        let handle = app.clone();
                        app.run_on_main_thread(move || {
                            desk::restore_place(&s2, &w);
                            desk::install_tray(&handle, &s2);
                            desk::decide_hidden_start(&s2, tauri_glue_present(&handle));
                            s2.desk.prepared.store(true, Ordering::SeqCst);
                            if s2.desk.wanted.load(Ordering::SeqCst) {
                                reveal(&w, &s2);
                            }
                        })
                        .is_ok()
                    });
                    // never leave the window unable to appear
                    if !posted {
                        s.desk.prepared.store(true, Ordering::SeqCst);
                    }
                });
            }
            {
                let s = Arc::clone(&setup_shared);
                single::listen(&setup_shared.paths.root, move || {
                    let s2 = Arc::clone(&s);
                    if let Some(app) = s.app.get() {
                        let _ = app.run_on_main_thread(move || desk::show(&s2));
                    }
                });
            }
            let events = window.clone();
            let window_shared = Arc::clone(&setup_shared);
            window.on_window_event(move |e| match e {
                WindowEvent::Focused(focused) => {
                    let _ = events.emit("focus", *focused);
                    if *focused {
                        finder::refresh(&window_shared);
                    }
                }
                WindowEvent::Resized(_) => {
                    // minimised, or still in the tray: out of sight either way
                    let hidden = events.is_minimized().unwrap_or(false)
                        || !events.is_visible().unwrap_or(true);
                    let _ = events.emit("minimized", hidden);
                    memory_target(&events, hidden);
                    desk::observe(&window_shared, &events);
                }
                WindowEvent::Moved(_) => desk::observe(&window_shared, &events),
                WindowEvent::CloseRequested { api, .. } => {
                    if desk::close_requested(&window_shared, &events) {
                        api.prevent_close();
                        memory_target(&events, true);
                    }
                }
                _ => {}
            });
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("Launched could not start")
        .run(move |_, event| {
            if let tauri::RunEvent::Exit = event {
                // sessions still open go to the journal and are finished next time
                play::stop(&exit_shared);
                artwork::stop(&exit_shared);
                if let Ok(mut p) = exit_shared.pad.lock() {
                    *p = None;
                }
                desk::save_place(&exit_shared);
                upgrade::on_exit(&exit_shared);
            }
        });
}

#[cfg(test)]
mod game_start_tests {
    use super::{on_game_start, OnStart};
    use serde_json::json;

    #[test]
    fn an_unset_choice_follows_the_old_minimise_switch() {
        assert_eq!(on_game_start(&json!({})), OnStart::Tray);
        assert_eq!(
            on_game_start(&json!({"minimize_on_launch": false})),
            OnStart::Stay
        );
        assert_eq!(
            on_game_start(&json!({"minimize_on_launch": false, "on_game_start": "minimise"})),
            OnStart::Minimise
        );
    }
}
