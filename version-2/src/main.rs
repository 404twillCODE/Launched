#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! Launched 2: a fast, quiet game launcher for Windows.

mod art;
mod care;
mod finder;
mod foryou;
mod import;
mod launch;
mod library;
mod manage;
mod paths;
mod play;
#[cfg(windows)]
mod registry;
mod single;
mod store;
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
const IMPORT_FORMAT: &str = "i5";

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
        Ok(d)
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
    let obj = settings.as_object().ok_or("Settings must be an object.")?;
    let simple = obj
        .values()
        .all(|v| v.is_boolean() || v.is_number() || v.as_str().is_some_and(|s| s.len() <= 200));
    let text = settings.to_string();
    if !simple || obj.len() > 64 || text.len() > 8192 {
        return Err("Those settings could not be saved.".into());
    }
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
) -> Result<Played, String> {
    let (at, note, minimize) = blocking(&shared, move |s| {
        let (info, prefs) = {
            let store = s.store()?;
            (
                store
                    .launch_info(id)
                    .map_err(|e| e.to_string())?
                    .ok_or(GONE)?,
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
        Ok((at, note, minimize_on_launch(&prefs)))
    })
    .await?;
    if minimize {
        // get out of the way so the launcher costs nothing while the game runs
        let _ = window.minimize();
    }
    Ok(Played { at, note })
}

fn minimize_on_launch(prefs: &serde_json::Value) -> bool {
    prefs
        .get("minimize_on_launch")
        .and_then(|v| v.as_bool())
        .unwrap_or(true)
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
    if !shared.shown.swap(true, Ordering::SeqCst) {
        let _ = window.show();
        let _ = window.set_focus();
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

fn main() {
    let started = Instant::now();
    let paths = Paths::resolve();
    // a second start brings the open window forward instead of opening another
    let _instance = match single::claim(&paths.root) {
        Some(guard) => guard,
        None => {
            single::bring_forward();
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
        });
    }

    let art = Arc::clone(&shared.art);
    let setup_shared = Arc::clone(&shared);
    let exit_shared = Arc::clone(&shared);
    tauri::Builder::default()
        .manage(Arc::clone(&shared))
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
            daily,
            save_settings,
            play,
            ready,
            zoom,
            window_op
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
            let window =
                WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                    .title("Launched")
                    .decorations(false)
                    .visible(false)
                    .inner_size(w.max(1060.0), h.max(600.0))
                    .min_inner_size(1060.0, 560.0)
                    .center()
                    .background_color(tauri::window::Color(10, 12, 18, 255))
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
            let events = window.clone();
            window.on_window_event(move |e| match e {
                WindowEvent::Focused(focused) => {
                    let _ = events.emit("focus", *focused);
                }
                WindowEvent::Resized(_) => {
                    let minimized = events.is_minimized().unwrap_or(false);
                    let _ = events.emit("minimized", minimized);
                    memory_target(&events, minimized);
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
            }
        });
}
