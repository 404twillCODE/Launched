//! Application state, the frame loop, window chrome, and action handling.

use crate::art::{Art, ArtCache, Kind};
use crate::backend::*;
use crate::icons::Icon;
use crate::theme::{self, p};
use crate::widgets as w;
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, FontId, Key, Rect, Sense, Stroke, StrokeKind,
};
use parking_lot::RwLock;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use stowaway_core::config::{EmulatorConfig, Settings};
use stowaway_core::db::{ArtSlot, Db};
use stowaway_core::detect::LauncherStatus;
use stowaway_core::model::*;
use stowaway_core::paths::AppPaths;
use stowaway_core::process::RunState;
use stowaway_core::util::DriveInfo;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Home,
    Library,
    Details(i64),
    Platforms,
    Discovery,
    Stats,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Avail {
    All,
    Installed,
    Unavailable,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(dead_code)]
pub enum SortKey {
    Alpha,
    Playtime,
    Size,
    LastPlayed,
    Installed,
    Added,
    Platform,
}

#[allow(dead_code)]
impl SortKey {
    pub const ALL: [SortKey; 7] = [
        SortKey::Alpha,
        SortKey::Playtime,
        SortKey::Size,
        SortKey::LastPlayed,
        SortKey::Installed,
        SortKey::Added,
        SortKey::Platform,
    ];
    pub fn label(self) -> &'static str {
        match self {
            SortKey::Alpha => "Alphabetical",
            SortKey::Playtime => "Playtime",
            SortKey::Size => "Install size",
            SortKey::LastPlayed => "Last played",
            SortKey::Installed => "Install date",
            SortKey::Added => "Recently added",
            SortKey::Platform => "Platform",
        }
    }
}

/// Sort only the filtered view; each library entry remains unique.
fn sort_library_view(
    games: &[Game],
    v: &mut [usize],
    sort: SortKey,
    descending: bool,
    settings: &Settings,
) {
    let key_alpha = |g: &Game| {
        let t = g.display_title().to_lowercase();
        t.strip_prefix("the ").map(String::from).unwrap_or(t)
    };
    match sort {
        SortKey::Platform => {
            let order = settings.ordered_library_platforms();
            v.sort_by_cached_key(|&i| {
                let game = &games[i];
                let rank = order
                    .iter()
                    .position(|&p| p == game.primary_platform())
                    .unwrap_or(order.len());
                (rank, key_alpha(game))
            });
        }
        SortKey::Alpha => v.sort_by_cached_key(|&i| key_alpha(&games[i])),
        SortKey::Playtime => v.sort_by_key(|&i| games[i].total_playtime()),
        SortKey::Size => v.sort_by_key(|&i| games[i].size_bytes()),
        SortKey::LastPlayed => v.sort_by_key(|&i| games[i].last_played.unwrap_or(0)),
        SortKey::Installed => {
            v.sort_by_key(|&i| games[i].installed_at().unwrap_or(games[i].added_at))
        }
        SortKey::Added => v.sort_by_key(|&i| games[i].added_at),
    }
    let natural_desc = !matches!(sort, SortKey::Alpha | SortKey::Platform);
    if natural_desc != descending {
        v.reverse();
    }
}

#[cfg(test)]
mod library_sort_tests {
    use super::*;

    #[test]
    fn platform_sort_groups_default_launchers_without_duplicating_games() {
        let mut db = Db::open_memory().unwrap();
        for (platform, title) in [
            (Platform::Steam, "Zulu"),
            (Platform::Epic, "Cobalt"),
            (Platform::Steam, "The Alpha"),
            (Platform::Xbox, "Bravo"),
            (Platform::Standalone, "Delta"),
            (Platform::Epic, "The Alpha"),
        ] {
            let mut found =
                Discovered::new(platform, title, Launch::Uri("test://game".into()), "test");
            found.external_id = Some(title.to_string());
            db.upsert_discovered(&found).unwrap();
        }
        let mut games = db.load_games().unwrap();
        assert_eq!(games.len(), 5);
        games
            .iter_mut()
            .find(|g| g.title == "Zulu")
            .unwrap()
            .user_title = Some("Beta renamed".into());
        let mut view: Vec<usize> = (0..games.len()).rev().collect();
        sort_library_view(
            &games,
            &mut view,
            SortKey::Platform,
            false,
            &Settings::default(),
        );
        let titles: Vec<_> = view.iter().map(|&i| games[i].display_title()).collect();
        assert_eq!(
            titles,
            ["The Alpha", "Beta renamed", "Cobalt", "Bravo", "Delta"]
        );
        assert_eq!(games[view[0]].installs.len(), 2);
        let platforms: Vec<_> = view.iter().map(|&i| games[i].primary_platform()).collect();
        assert_eq!(
            platforms,
            [
                Platform::Steam,
                Platform::Steam,
                Platform::Epic,
                Platform::Xbox,
                Platform::Standalone,
            ]
        );
        let settings = Settings {
            library_platform_order: vec![Platform::Xbox, Platform::Standalone, Platform::Xbox],
            ..Default::default()
        };
        settings.save(&db);
        sort_library_view(
            &games,
            &mut view,
            SortKey::Platform,
            false,
            &Settings::load(&db),
        );
        let titles: Vec<_> = view.iter().map(|&i| games[i].display_title()).collect();
        assert_eq!(
            titles,
            ["Bravo", "Delta", "The Alpha", "Beta renamed", "Cobalt"]
        );
    }

    #[test]
    fn existing_sorts_keep_alphabetical_and_most_played_directions() {
        let games = vec![
            Game {
                title: "Zulu".into(),
                local_playtime_secs: 100,
                ..Default::default()
            },
            Game {
                title: "The Alpha".into(),
                local_playtime_secs: 300,
                ..Default::default()
            },
            Game {
                title: "Bravo".into(),
                local_playtime_secs: 200,
                ..Default::default()
            },
        ];
        let mut view = vec![0, 1, 2];
        let settings = Settings::default();
        sort_library_view(&games, &mut view, SortKey::Alpha, false, &settings);
        assert_eq!(view, [1, 2, 0]);
        sort_library_view(&games, &mut view, SortKey::Playtime, false, &settings);
        assert_eq!(view, [1, 2, 0]);
        sort_library_view(&games, &mut view, SortKey::Playtime, true, &settings);
        assert_eq!(view, [0, 2, 1]);
    }
}

#[derive(Clone, Debug)]
pub struct Filters {
    pub platform: Option<Platform>,
    pub genre: Option<String>,
    pub avail: Avail,
    pub favorites: bool,
    pub collection: Option<i64>,
    pub tag: Option<String>,
    pub show_hidden: bool,
}

impl Default for Filters {
    fn default() -> Self {
        Filters {
            platform: None,
            genre: None,
            avail: Avail::All,
            favorites: false,
            collection: None,
            tag: None,
            show_hidden: false,
        }
    }
}

impl Filters {
    pub fn active(&self) -> bool {
        self.platform.is_some()
            || self.genre.is_some()
            || self.avail != Avail::All
            || self.favorites
            || self.collection.is_some()
            || self.tag.is_some()
            || self.show_hidden
    }
}

pub enum Action {
    Goto(Page),
    Back,
    Play(i64),
    PlayInstall(i64, i64),
    CloseGame(i64),
    ForceKill(i64),
    ToggleFav(i64),
    SetHidden(i64, bool),
    Remove(i64),
    Rename(i64, Option<String>),
    OpenFolder(PathBuf),
    AddTag(i64, String),
    RemoveTag(i64, String),
    SetCollection(i64, i64, bool),
    CreateCollection(String),
    DeleteCollection(i64),
    SetDefaultInstall(i64, i64),
    SetLaunchOptions {
        install: i64,
        args: String,
        wd: Option<PathBuf>,
    },
    PickArt(i64, ArtSlot),
    ResetArt(i64, ArtSlot),
    RefreshMeta(i64),
    Shortcut(i64),
    ConfirmInstall(i64),
    RejectInstall(i64),
    QuickScan,
    DeepScan(Vec<PathBuf>),
    /// Save + restyle only (no watcher restart): used while dragging a slider.
    SaveLook,
    AddExclusion(PathBuf),
    RemoveExclusion(PathBuf),
    AddScanRoot(PathBuf),
    RemoveScanRoot(PathBuf),
    OpenLauncher(Platform),
    #[allow(dead_code)]
    ShowInLibrary(Platform),
    AddManualGame {
        title: String,
        exe: PathBuf,
        args: String,
    },
    SaveSettings,
    BackupNow,
    RestoreBackup(PathBuf),
    ExportLibrary,
    ImportLibrary,
    ClearArtCache,
    ClearScanCache,
    ApplyStartup,
    CheckUpdates,
    DownloadUpdate,
    ApplyUpdate,
    SyncPlaytime,
    ImportPlaytime,
    RepairCovers,
    EnterBigPicture,
    ExitBigPicture,
    ClearHistory,
}

pub enum Dialog {
    None,
    AddGame {
        title: String,
        exe: String,
        args: String,
    },
    ConfirmRemove(i64),
    Rename(i64, String),
    NewCollection(String),
    AddEmulator(EmulatorConfig),
    ConfirmRestore(PathBuf),
}

pub struct Toast {
    pub text: String,
    pub kind: ToastKind,
    pub born: f64,
}

#[derive(Default)]
pub struct UiState {
    pub tag_input: String,
    pub args_edit: HashMap<i64, (String, String)>,
    pub selected_drives: HashSet<char>,
    pub stats_range: usize,
    pub settings_tab: usize,
    pub art_cache_bytes: Option<u64>,
    /// Short-lived cache of read-only database queries made while drawing pages.
    pub qcache: HashMap<String, (u64, f64, Box<dyn std::any::Any>)>,
    pub qgen: u64,
    pub last_art_size_check: f64,
    #[allow(dead_code)]
    pub home_pick: Option<i64>,
    pub setup: Option<crate::pages::setup::Setup>,
    pub pal_open: bool,
    pub pal_q: String,
    pub pal_sel: usize,
    pub pal_focus: bool,
    /// Where the top bar's search pill sits; the palette grows out of it.
    pub search_rect: Option<Rect>,
    pub bp_index: usize,
    pub bp_row: usize,
    pub details_scroll_reset: bool,
    pub backups: Vec<(String, PathBuf, u64)>,
    pub update_msg: Option<String>,
    pub update_checking: bool,
    pub update_downloading: bool,
    pub update_progress: Option<(u64, u64)>,
    pub update_release: Option<crate::updater::Release>,
    pub update_ready: Option<crate::updater::StagedUpdate>,
    /// The updater helper is already running (Restart and install was used).
    pub update_launched: bool,
    pub playtime_busy: bool,
    pub playtime_message: Option<String>,
    pub key_visible: bool,
}

pub struct App {
    pub paths: AppPaths,
    pub db: Db,
    pub settings: SharedSettings,
    pub backend: Backend,
    pub games: Arc<Vec<Game>>,
    pub blobs: Vec<String>,
    pub index: HashMap<i64, usize>,
    pub view: Vec<usize>,
    pub view_dirty: bool,
    pub collections: Vec<(i64, String)>,
    pub review: Vec<(i64, Install)>, // (game id, install awaiting confirmation)
    pub page: Page,
    pub history: Vec<Page>,
    pub page_t0: f64,
    pub q: String,
    pub filters: Filters,
    pub sort: SortKey,
    pub sort_desc: bool,
    pub art: ArtCache,
    pub running: HashMap<i64, RunState>,
    pub toasts: Vec<Toast>,
    pub actions: Vec<Action>,
    pub dialog: Dialog,
    pub ui: UiState,
    pub scan_step: String,
    pub drives: Vec<DriveInfo>,
    #[allow(dead_code)]
    pub launchers: Vec<LauncherStatus>,
    pub drives_checked: f64,
    pub bigpicture: bool,
    pub tray: Option<crate::tray::TrayHandle>,
    pub loaded_once: bool,
    pub quitting: bool,
    /// Backend asked for a reload; done once per frame however many results arrived.
    pub reload_pending: bool,
    /// Last normal (not maximised) window rect: x, y, width, height.
    pub win_rect: Option<[f32; 4]>,
    pub win_maximized: bool,
    pub exe_path: PathBuf,
    pub window_hidden: bool,
    /// Games started from this app (only those may hide the window when they start).
    launched_here: std::collections::HashSet<i64>,
    /// Hide-on-launch waits a few seconds so the game's own window can appear first.
    hide_after: Option<(i64, f64)>,
    started_hidden: bool,
}

#[allow(dead_code)]
pub fn greeting() -> (&'static str, &'static str) {
    use chrono::Timelike;
    let h = chrono::Local::now().hour();
    match h {
        5..=11 => (
            "Good morning",
            "Ready for a quick round before the day starts?",
        ),
        12..=16 => ("Good afternoon", "Pick up where you left off."),
        17..=21 => ("Good evening", "The evening is yours. What are we playing?"),
        _ => ("Late night", "One more match? Your library is right here."),
    }
}

impl App {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        paths: AppPaths,
        db: Db,
        start_hidden: bool,
    ) -> App {
        let mut settings_v = Settings::load(&db);
        // dev/testing aids: `STOWAWAY_THEME=dark|light|glass`, `STOWAWAY_CLARITY=0..100`
        if let Ok(t) = std::env::var("STOWAWAY_THEME") {
            settings_v.theme = match t.as_str() {
                "light" => stowaway_core::config::Theme::Light,
                "glass" => stowaway_core::config::Theme::Glass,
                _ => stowaway_core::config::Theme::Dark,
            };
        }
        if let Some(c) = std::env::var("STOWAWAY_CLARITY")
            .ok()
            .and_then(|v| v.parse::<f32>().ok())
        {
            settings_v.glass_clarity = c / 100.0;
        }
        let settings: SharedSettings = Arc::new(RwLock::new(settings_v.clone()));
        theme::install_fonts(&cc.egui_ctx);
        theme::set_reduce_motion(settings_v.reduce_motion);
        theme::apply(
            &cc.egui_ctx,
            theme::palette_for(&settings_v),
            settings_v.reduce_motion,
            settings_v.ui_scale,
        );
        let backend = Backend::new(cc.egui_ctx.clone(), paths.clone(), settings.clone());
        let _ = db.close_stale_scans();
        let tray = crate::tray::create(cc.egui_ctx.clone(), backend.tx.clone());
        let exe_path = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("launched.exe"));
        let mut app = App {
            paths,
            db,
            settings,
            art: ArtCache::new(&cc.egui_ctx),
            backend,
            games: Arc::new(Vec::new()),
            blobs: Vec::new(),
            index: HashMap::new(),
            view: Vec::new(),
            view_dirty: true,
            collections: Vec::new(),
            review: Vec::new(),
            page: Page::Home,
            history: Vec::new(),
            page_t0: 0.0,
            q: String::new(),
            filters: Filters::default(),
            sort: SortKey::Alpha,
            sort_desc: false,
            running: HashMap::new(),
            toasts: Vec::new(),
            actions: Vec::new(),
            dialog: Dialog::None,
            ui: UiState {
                stats_range: 1,
                ..Default::default()
            },
            scan_step: String::new(),
            drives: stowaway_core::util::list_drives(),
            launchers: stowaway_core::detect::launcher_status(),
            drives_checked: 0.0,
            bigpicture: false,
            tray,
            loaded_once: false,
            quitting: false,
            reload_pending: false,
            win_rect: None,
            win_maximized: false,
            exe_path,
            window_hidden: start_hidden,
            launched_here: Default::default(),
            hide_after: None,
            started_hidden: false,
        };
        app.reload();
        let first_run = !settings_v.first_run_done;
        let (auto_scan, watch) = (
            settings_v.auto_scan_on_start || first_run,
            settings_v.watch_filesystem,
        );
        let dev_mode = ["STOWAWAY_SHOT", "STOWAWAY_BENCH", "STOWAWAY_AUTOPLAY"]
            .iter()
            .any(|k| std::env::var_os(k).is_some());
        let setup_needed = !settings_v.setup_done && !dev_mode && !start_hidden;
        if setup_needed || std::env::var_os("STOWAWAY_SETUP").is_some() {
            app.ui.setup = Some(crate::pages::setup::Setup::default());
        }
        if auto_scan && app.ui.setup.is_none() {
            app.backend.quick_scan(true);
        }
        if watch {
            app.backend.start_watching();
        }
        app.backend.auto_backup();
        start_gamepad(cc.egui_ctx.clone(), app.backend.tx.clone());
        if first_run && app.ui.setup.is_none() {
            let mut s = app.settings.write();
            s.first_run_done = true;
            s.save(&app.db);
        }
        if !auto_scan && settings_v.import_launcher_playtime {
            app.ui.playtime_busy = true;
            app.backend.sync_playtime(None);
        }
        if settings_v.check_updates_on_start {
            app.ui.update_checking = true;
            app.backend.check_updates();
        }
        app
    }

    // ------------------------------------------------------------ data

    pub fn reload(&mut self) {
        self.ui.qgen += 1;
        match self.db.load_games() {
            Ok(g) => {
                self.blobs = g.iter().map(build_blob).collect();
                self.index = g.iter().enumerate().map(|(i, g)| (g.id, i)).collect();
                self.review = g
                    .iter()
                    .flat_map(|g| {
                        g.installs
                            .iter()
                            .filter(|i| i.status == InstallStatus::Review)
                            .map(move |i| (g.id, i.clone()))
                    })
                    .collect();
                self.games = Arc::new(g);
                self.view_dirty = true;
                self.backend.sync_watch_entries(&self.games);
                if let Some(t) = &self.tray {
                    let mut recent: Vec<&Game> = self
                        .games
                        .iter()
                        .filter(|g| g.last_played.is_some() && g.is_available())
                        .collect();
                    recent.sort_by_key(|g| std::cmp::Reverse(g.last_played));
                    t.set_recent(
                        recent
                            .iter()
                            .take(8)
                            .map(|g| (g.id, g.display_title().to_string()))
                            .collect(),
                    );
                }
            }
            Err(e) => self.toast(format!("Could not read the library: {e}"), ToastKind::Error),
        }
        self.collections = self.db.collections().unwrap_or_default();
        self.loaded_once = true;
    }

    pub fn game(&self, id: i64) -> Option<&Game> {
        self.index.get(&id).and_then(|i| self.games.get(*i))
    }

    pub fn toast(&mut self, text: impl Into<String>, kind: ToastKind) {
        self.toasts.push(Toast {
            text: text.into(),
            kind,
            born: 0.0,
        });
        if self.toasts.len() > 5 {
            self.toasts.remove(0);
        }
    }

    pub fn rebuild_view(&mut self) {
        let tokens: Vec<String> = self
            .q
            .to_lowercase()
            .split_whitespace()
            .map(String::from)
            .collect();
        let f = self.filters.clone();
        let mut v: Vec<usize> = Vec::with_capacity(self.games.len());
        for (i, g) in self.games.iter().enumerate() {
            let has_confirmed = g
                .installs
                .iter()
                .any(|i| i.status == InstallStatus::Confirmed);
            if !has_confirmed {
                continue;
            }
            if g.hidden && !f.show_hidden {
                continue;
            }
            if let Some(pl) = f.platform {
                if !g
                    .installs
                    .iter()
                    .any(|i| i.platform == pl && i.status == InstallStatus::Confirmed)
                {
                    continue;
                }
            }
            if let Some(ge) = &f.genre {
                if !g.genres.iter().any(|x| x == ge) {
                    continue;
                }
            }
            match f.avail {
                Avail::Installed if !g.is_available() => continue,
                Avail::Unavailable if g.is_available() => continue,
                _ => {}
            }
            if f.favorites && !g.favorite {
                continue;
            }
            if let Some(c) = f.collection {
                if !g.collections.contains(&c) {
                    continue;
                }
            }
            if let Some(t) = &f.tag {
                if !g.tags.contains(t) {
                    continue;
                }
            }
            if !tokens.iter().all(|t| self.blobs[i].contains(t.as_str())) {
                continue;
            }
            v.push(i);
        }
        sort_library_view(
            &self.games,
            &mut v,
            self.sort,
            self.sort_desc,
            &self.settings.read(),
        );
        self.view = v;
        self.view_dirty = false;
    }

    /// Full-size cover (Big Picture, backdrops).
    pub fn cover(&mut self, ctx: &egui::Context, g: &Game) -> Option<Art> {
        self.cover_of(ctx, g, Kind::Cover)
    }
    /// Small cover for cards and lists.
    pub fn thumb(&mut self, ctx: &egui::Context, g: &Game) -> Option<Art> {
        self.cover_of(ctx, g, Kind::Thumb)
    }
    fn cover_of(&mut self, ctx: &egui::Context, g: &Game, kind: Kind) -> Option<Art> {
        let anim = !theme::reduced();
        // A missing/broken custom cover must not mask a working provider image.
        for p in [
            &g.user_cover,
            &g.cover_path,
            &g.user_background,
            &g.background_path,
        ]
        .into_iter()
        .flatten()
        {
            if let Some(a) = self.art.get(ctx, p, kind, anim) {
                return Some(a);
            }
            // still decoding: wait for it instead of decoding the fallback images too
            if self.art.is_pending(p, kind) {
                return None;
            }
        }
        None
    }
    pub fn background(&mut self, ctx: &egui::Context, g: &Game) -> Option<Art> {
        let anim = !theme::reduced();
        g.background()
            .cloned()
            .and_then(|p| self.art.get(ctx, &p, Kind::Background, anim))
    }
    pub fn logo(&mut self, ctx: &egui::Context, g: &Game) -> Option<Art> {
        let anim = !theme::reduced();
        g.logo()
            .cloned()
            .and_then(|p| self.art.get(ctx, &p, Kind::Logo, anim))
    }

    pub fn run_state(&self, id: i64) -> RunState {
        self.running
            .get(&id)
            .copied()
            .unwrap_or(RunState::NotRunning)
    }

    pub fn goto(&mut self, page: Page, ctx: &egui::Context) {
        if self.page == page {
            return;
        }
        if !matches!(page, Page::Details(_)) || !matches!(self.page, Page::Details(_)) {
            self.history.push(self.page);
            if self.history.len() > 30 {
                self.history.remove(0);
            }
        }
        self.page = page;
        self.page_t0 = ctx.input(|i| i.time);
        self.ui.details_scroll_reset = true;
    }

    // ------------------------------------------------------------ frame

    fn pump_backend(&mut self, ctx: &egui::Context) {
        if std::mem::take(&mut self.reload_pending) {
            self.reload();
        }
        while let Ok(m) = self.backend.rx.try_recv() {
            match m {
                Msg::Reload => {
                    self.reload_pending = true;
                    ctx.request_repaint();
                }
                Msg::ScanStep(s) => self.scan_step = s,
                // a quick scan is routine: no notification, the library just updates
                Msg::QuickDone => {}
                Msg::DeepDone {
                    dirs,
                    found,
                    cancelled,
                    new_games,
                } => {
                    let text = if cancelled {
                        format!(
                            "Deep scan cancelled after {dirs} folders; {new_games} new games kept."
                        )
                    } else {
                        format!("Deep scan finished: {dirs} folders, {found} candidates, {new_games} new.")
                    };
                    self.toast(text, ToastKind::Success);
                    self.drives = stowaway_core::util::list_drives();
                }
                Msg::Run { game_id, state } => {
                    if state == RunState::NotRunning {
                        self.running.remove(&game_id);
                        self.launched_here.remove(&game_id);
                    } else {
                        self.running.insert(game_id, state);
                    }
                    if state == RunState::Running
                        && self.settings.read().minimize_on_launch
                        && self.launched_here.contains(&game_id)
                    {
                        // not at once: the process exists before its window does
                        let at = ctx.input(|i| i.time) + 4.0;
                        self.hide_after = Some((game_id, at));
                        ctx.request_repaint_after(std::time::Duration::from_secs(4));
                    }
                }
                Msg::LaunchTimedOut(id) => {
                    let name = self
                        .game(id)
                        .map(|g| g.display_title().to_string())
                        .unwrap_or_default();
                    self.running.remove(&id);
                    self.toast(
                        format!("{name} did not start within three minutes. Check its launcher."),
                        ToastKind::Error,
                    );
                }
                Msg::SessionRecorded { game_id, secs } => {
                    if let Some(g) = self.game(game_id) {
                        let t = format!(
                            "Played {} for {}.",
                            g.display_title(),
                            stowaway_core::util::human_duration(secs)
                        );
                        self.toast(t, ToastKind::Info);
                    }
                }
                Msg::Toast(t, k) => self.toast(t, k),
                Msg::Watch(sig) => match sig {
                    stowaway_core::watch::WatchSignal::LibraryChanged => {
                        self.backend.quick_scan(true)
                    }
                    stowaway_core::watch::WatchSignal::DrivesChanged => {
                        self.drives = stowaway_core::util::list_drives();
                        let _ = self.db.refresh_availability();
                        self.reload();
                        self.backend.quick_scan(true);
                    }
                },
                Msg::Tray(cmd) => match cmd {
                    TrayCmd::Show => {
                        crate::win::show_window();
                        self.window_hidden = false;
                    }
                    TrayCmd::Quit => {
                        self.quitting = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    TrayCmd::QuickScan => {
                        self.window_hidden = false;
                        self.backend.quick_scan(false);
                    }
                    TrayCmd::Launch(id) => self.actions.push(Action::Play(id)),
                },
                Msg::Pad(pad) => crate::pages::bigpicture::on_pad(self, ctx, pad),
                Msg::Update(r) => {
                    self.ui.update_checking = false;
                    self.ui.update_msg = Some(match r {
                        Ok(Some(release)) => {
                            // download in the background; it installs when Launched closes
                            let message = format!("Launched {} is downloading…", release.version);
                            if !self.ui.update_downloading && self.ui.update_ready.is_none() {
                                self.ui.update_downloading = true;
                                self.backend.download_update(release.clone());
                            }
                            self.ui.update_release = Some(release);
                            message
                        }
                        Ok(None) => {
                            self.ui.update_release = None;
                            format!("You are up to date (v{}).", env!("CARGO_PKG_VERSION"))
                        }
                        Err(e) => format!("Could not check for updates: {e}"),
                    });
                }
                Msg::UpdateProgress(received, total) => {
                    self.ui.update_progress = Some((received, total));
                }
                Msg::UpdateReady(result) => {
                    self.ui.update_downloading = false;
                    self.ui.update_progress = None;
                    match result {
                        Ok(staged) => {
                            self.ui.update_ready = Some(staged);
                            self.ui.update_msg = Some(
                                "Update downloaded and verified. It installs when you close Launched.".into(),
                            );
                        }
                        Err(e) => self.ui.update_msg = Some(format!("Update download failed: {e}")),
                    }
                }
                Msg::PlaytimeSynced(result) => {
                    self.ui.playtime_busy = false;
                    self.ui.playtime_message=Some(match result {
                        Ok(report)=>format!("Updated {} launcher totals. {} records did not match games in this library.",report.imported,report.unmatched),
                        Err(error)=>format!("Could not import playtime: {error}"),
                    });
                    self.reload();
                }
            }
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        let (ctrl, shift) = ctx.input(|i| (i.modifiers.command, i.modifiers.shift));
        let pressed = |k: Key| ctx.input(|i| i.key_pressed(k));
        if self.bigpicture || self.ui.setup.is_some() {
            return;
        }
        if self.ui.pal_open || !matches!(self.dialog, Dialog::None) {
            return;
        }
        if ctrl && (pressed(Key::K) || pressed(Key::F)) {
            self.open_palette();
            return;
        }
        if ctrl && shift && pressed(Key::S) {
            self.actions.push(Action::QuickScan);
        }
        if ctrl && !shift {
            for (k, pg) in [
                (Key::Num1, Page::Home),
                (Key::Num2, Page::Library),
                (Key::Num3, Page::Platforms),
                (Key::Num4, Page::Discovery),
                (Key::Num5, Page::Stats),
                (Key::Num6, Page::Settings),
            ] {
                if pressed(k) {
                    self.actions.push(Action::Goto(pg));
                }
            }
        }
        if pressed(Key::F10) {
            self.actions.push(Action::EnterBigPicture);
        }
        if pressed(Key::F11) {
            let fs = ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!fs));
        }
        if pressed(Key::Escape) && !ctx.wants_keyboard_input() {
            if !self.q.is_empty() {
                self.q.clear();
                self.view_dirty = true;
            } else if matches!(self.page, Page::Details(_)) {
                self.actions.push(Action::Back);
            }
        }
        if pressed(Key::Escape) && !matches!(self.dialog, Dialog::None) {
            self.dialog = Dialog::None;
        }
    }

    fn handle_close(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            let to_tray = self.settings.read().close_to_tray && self.tray.is_some();
            if to_tray {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                crate::win::hide_window();
                self.window_hidden = true;
            }
        }
    }

    // ------------------------------------------------------------ chrome

    fn resize_borders(&self, ctx: &egui::Context) {
        let (maximized, fullscreen) = ctx.input(|i| {
            (
                i.viewport().maximized.unwrap_or(false),
                i.viewport().fullscreen.unwrap_or(false),
            )
        });
        if maximized || fullscreen {
            return;
        }
        let screen = ctx.screen_rect();
        let Some(pos) = ctx.pointer_latest_pos() else {
            return;
        };
        let m = 5.0;
        let (l, r, t, b) = (
            pos.x < screen.left() + m,
            pos.x > screen.right() - m,
            pos.y < screen.top() + m,
            pos.y > screen.bottom() - m,
        );
        use egui::viewport::ResizeDirection as D;
        let dir = match (l, r, t, b) {
            (true, _, true, _) => Some(D::NorthWest),
            (_, true, true, _) => Some(D::NorthEast),
            (true, _, _, true) => Some(D::SouthWest),
            (_, true, _, true) => Some(D::SouthEast),
            (true, ..) => Some(D::West),
            (_, true, ..) => Some(D::East),
            (_, _, true, _) => Some(D::North),
            (_, _, _, true) => Some(D::South),
            _ => None,
        };
        if let Some(d) = dir {
            let icon = match d {
                D::North | D::South => egui::CursorIcon::ResizeVertical,
                D::East | D::West => egui::CursorIcon::ResizeHorizontal,
                D::NorthWest | D::SouthEast => egui::CursorIcon::ResizeNwSe,
                D::NorthEast | D::SouthWest => egui::CursorIcon::ResizeNeSw,
            };
            ctx.set_cursor_icon(icon);
            if ctx.input(|i| i.pointer.primary_pressed()) {
                ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(d));
            }
        }
    }

    fn title_bar(&mut self, ctx: &egui::Context) {
        self.top_bar(ctx);
    }

    pub fn deep_running(&self) -> bool {
        self.backend
            .deep
            .lock()
            .as_ref()
            .is_some_and(|h| !h.finished.load(std::sync::atomic::Ordering::Relaxed))
    }

    fn toasts_ui(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        for t in &mut self.toasts {
            if t.born == 0.0 {
                t.born = now;
            }
        }
        self.toasts.retain(|t| now - t.born < TOAST_SECS);
        if self.toasts.is_empty() {
            return;
        }
        let pal = p();
        // top-left, just under the logo pill, newest at the bottom of the stack
        let left = 22.0;
        let mut y = 74.0;
        let mut animating = false;
        for (i, t) in self.toasts.iter().enumerate() {
            let age = (now - t.born) as f32;
            let a = (age / 0.18)
                .min(1.0)
                .min(((TOAST_SECS as f32 - age) / 0.3).clamp(0.0, 1.0));
            animating |= age < 0.2 || age > TOAST_SECS as f32 - 0.35;
            let ease = 1.0 - (1.0 - (age / 0.18).min(1.0)).powi(3);
            let font = FontId::proportional(13.0);
            let galley = ctx.fonts(|f| f.layout(t.text.clone(), font.clone(), pal.text, 300.0));
            let size = vec2(galley.size().x + 44.0, galley.size().y + 20.0);
            let rect = Rect::from_min_size(pos2(left - (1.0 - ease) * 16.0, y), size);
            y += size.y + 8.0;
            let painter = ctx.layer_painter(egui::LayerId::new(
                egui::Order::Tooltip,
                egui::Id::new(("toast", i)),
            ));
            let c = match t.kind {
                ToastKind::Info => pal.accent,
                ToastKind::Success => pal.ok,
                ToastKind::Error => pal.danger,
            };
            let r = CornerRadius::same(12);
            painter.rect_filled(rect, r, theme::with_alpha(pal.bg2, (244.0 * a) as u8));
            painter.rect_stroke(
                rect,
                r,
                Stroke::new(1.0, theme::with_alpha(pal.line, (200.0 * a) as u8)),
                StrokeKind::Inside,
            );
            painter.circle_filled(
                pos2(rect.left() + 15.0, rect.center().y),
                3.5,
                theme::with_alpha(c, (255.0 * a) as u8),
            );
            painter.galley(
                pos2(rect.left() + 28.0, rect.top() + 10.0),
                galley,
                theme::with_alpha(pal.text, (255.0 * a) as u8),
            );
        }
        if animating {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        } else {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }

    fn dialogs(&mut self, ctx: &egui::Context) {
        if matches!(self.dialog, Dialog::None) {
            return;
        }
        if ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.dialog = Dialog::None;
            return;
        }
        let pal = p();
        // dim backdrop that also blocks clicks to the page below
        let screen = ctx.screen_rect();
        egui::Area::new(egui::Id::new("backdrop"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter()
                    .rect_filled(r, CornerRadius::ZERO, Color32::from_black_alpha(150));
                let _ = resp;
            });
        let mut close = false;
        let mut new_actions: Vec<Action> = Vec::new();
        let title = match &self.dialog {
            Dialog::AddGame { .. } => "Add a game manually",
            Dialog::ConfirmRemove(_) => "Remove from library?",
            Dialog::Rename(..) => "Rename game",
            Dialog::NewCollection(_) => "New collection",
            Dialog::AddEmulator(_) => "Add an emulator library",
            Dialog::ConfirmRestore(_) => "Restore this backup?",
            Dialog::None => "",
        };
        let games = self.games.clone();
        let win = egui::Window::new(title)
            .order(egui::Order::Foreground)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .frame(egui::Frame::new().fill(theme::solid(pal.bg2, 245)).stroke(Stroke::new(1.0, pal.line)).corner_radius(CornerRadius::same(12)).inner_margin(egui::Margin::same(22)))
            .fixed_size(vec2(440.0, 0.0))
            .show(ctx, |ui| {
                match &mut self.dialog {
                    Dialog::AddGame { title, exe, args } => {
                        ui.label(w::dim("Pick the game's executable. Launched only stores the path; files are never touched."));
                        ui.add_space(8.0);
                        ui.label("Title");
                        let full = ui.available_width();
                        w::text_field(ui, title, "", full, None, false, 0);
                        ui.add_space(6.0);
                        ui.label("Executable");
                        // Browse sits flush right; the field takes exactly what is left
                        ui.allocate_ui_with_layout(vec2(full, 36.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if w::big_button(ui, "Browse", Some(Icon::Folder), true, false, 36.0).clicked() {
                                if let Some(f) = rfd::FileDialog::new().add_filter("Programs", &["exe", "bat", "cmd", "lnk"]).pick_file() {
                                    if title.trim().is_empty() {
                                        *title = stowaway_core::classify::pretty_title(&f.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default());
                                    }
                                    *exe = f.display().to_string();
                                }
                            }
                            let rest = ui.available_width();
                            w::text_field(ui, exe, "", rest - 2.0, None, false, 0);
                        });
                        ui.add_space(6.0);
                        ui.label("Launch arguments (optional)");
                        w::text_field(ui, args, "", full, None, false, 0);
                        let path = PathBuf::from(exe.trim());
                        let valid = stowaway_core::util::validate_exe_path(&path);
                        if !exe.trim().is_empty() {
                            if let Err(e) = &valid {
                                ui.colored_label(pal.danger, e);
                            }
                        }
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            if w::accent_button(ui, "Add game", Some(Icon::Plus), valid.is_ok() && !title.trim().is_empty()).clicked() {
                                new_actions.push(Action::AddManualGame { title: title.trim().to_string(), exe: path, args: args.clone() });
                                close = true;
                            }
                            if w::ghost_button(ui, "Cancel", None).clicked() {
                                close = true;
                            }
                        });
                    }
                    Dialog::ConfirmRemove(id) => {
                        let name = games.iter().find(|g| g.id == *id).map(|g| g.display_title().to_string()).unwrap_or_default();
                        ui.label(format!("{name} will disappear from your library."));
                        ui.label(w::dim("Game files on disk are never deleted. Games managed by a launcher stay out of the library after a rescan; use Hide instead if you may want it back."));
                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            if w::accent_button(ui, "Remove", Some(Icon::Trash), true).clicked() {
                                new_actions.push(Action::Remove(*id));
                                close = true;
                            }
                            if w::ghost_button(ui, "Cancel", None).clicked() {
                                close = true;
                            }
                        });
                    }
                    Dialog::Rename(id, text) => {
                        ui.label(w::dim("Leave empty to restore the detected title."));
                        let r = ui.add(egui::TextEdit::singleline(text).desired_width(f32::INFINITY));
                        r.request_focus();
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                            if w::accent_button(ui, "Save", Some(Icon::Check), true).clicked() || enter {
                                new_actions.push(Action::Rename(*id, if text.trim().is_empty() { None } else { Some(text.trim().to_string()) }));
                                close = true;
                            }
                            if w::ghost_button(ui, "Cancel", None).clicked() {
                                close = true;
                            }
                        });
                    }
                    Dialog::NewCollection(name) => {
                        let r = ui.add(egui::TextEdit::singleline(name).hint_text("e.g. Co-op with friends").desired_width(f32::INFINITY));
                        r.request_focus();
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                            if (w::accent_button(ui, "Create", Some(Icon::Plus), !name.trim().is_empty()).clicked() || enter) && !name.trim().is_empty() {
                                new_actions.push(Action::CreateCollection(name.trim().to_string()));
                                close = true;
                            }
                            if w::ghost_button(ui, "Cancel", None).clicked() {
                                close = true;
                            }
                        });
                    }
                    Dialog::AddEmulator(cfg) => {
                        ui.label(w::dim("Every file with a matching extension in the ROM folder becomes a library entry launched through this emulator."));
                        ui.add_space(6.0);
                        ui.label("Name");
                        ui.add(egui::TextEdit::singleline(&mut cfg.name).desired_width(f32::INFINITY));
                        ui.label("Emulator executable");
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(&mut cfg.exe).desired_width(300.0));
                            if w::ghost_button(ui, "Browse", Some(Icon::Folder)).clicked() {
                                if let Some(f) = rfd::FileDialog::new().add_filter("Programs", &["exe"]).pick_file() {
                                    cfg.exe = f.display().to_string();
                                }
                            }
                        });
                        ui.label("ROM folder");
                        ui.horizontal(|ui| {
                            ui.add(egui::TextEdit::singleline(&mut cfg.rom_dir).desired_width(300.0));
                            if w::ghost_button(ui, "Browse", Some(Icon::Folder)).clicked() {
                                if let Some(f) = rfd::FileDialog::new().pick_folder() {
                                    cfg.rom_dir = f.display().to_string();
                                }
                            }
                        });
                        ui.label("ROM extensions (space separated)");
                        ui.add(egui::TextEdit::singleline(&mut cfg.extensions).hint_text("iso cue chd").desired_width(f32::INFINITY));
                        ui.label("Arguments ({rom} is replaced by the ROM path)");
                        ui.add(egui::TextEdit::singleline(&mut cfg.args).desired_width(f32::INFINITY));
                        let ok = !cfg.name.trim().is_empty() && stowaway_core::util::validate_exe_path(std::path::Path::new(cfg.exe.trim())).is_ok() && std::path::Path::new(cfg.rom_dir.trim()).is_dir() && !cfg.extensions.trim().is_empty();
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            if w::accent_button(ui, "Add", Some(Icon::Plus), ok).clicked() {
                                self.settings.write().emulators.push(cfg.clone());
                                new_actions.push(Action::SaveSettings);
                                new_actions.push(Action::QuickScan);
                                close = true;
                            }
                            if w::ghost_button(ui, "Cancel", None).clicked() {
                                close = true;
                            }
                        });
                    }
                    Dialog::ConfirmRestore(path) => {
                        ui.label("Your current library database will be replaced by the selected backup. A backup of the current state is saved first.");
                        ui.label(w::dim(path.display().to_string()));
                        ui.add_space(12.0);
                        ui.horizontal(|ui| {
                            if w::accent_button(ui, "Restore", Some(Icon::Refresh), true).clicked() {
                                new_actions.push(Action::RestoreBackup(path.clone()));
                                close = true;
                            }
                            if w::ghost_button(ui, "Cancel", None).clicked() {
                                close = true;
                            }
                        });
                    }
                    Dialog::None => {}
                }
            });
        if let (Some(wr), Dialog::AddGame { title, exe, args }) = (win, &self.dialog) {
            // clicking outside the card dismisses it, unless that would throw away typing
            let untouched =
                title.trim().is_empty() && exe.trim().is_empty() && args.trim().is_empty();
            let clicked = untouched && ctx.input(|i| i.pointer.any_pressed());
            let pos = ctx.input(|i| i.pointer.interact_pos());
            if clicked && pos.is_some_and(|p| !wr.response.rect.contains(p)) {
                close = true;
            }
        }
        self.actions.extend(new_actions);
        if close {
            self.dialog = Dialog::None;
        }
    }

    // ------------------------------------------------------------ actions

    /// Runs a read-only query at most once per few seconds, and again after any data change.
    pub fn cached<T: Clone + 'static>(
        &mut self,
        key: &str,
        now: f64,
        f: impl FnOnce(&stowaway_core::db::Db) -> T,
    ) -> T {
        if let Some((g, t, v)) = self.ui.qcache.get(key) {
            if *g == self.ui.qgen && now - *t < 3.0 {
                if let Some(v) = v.downcast_ref::<T>() {
                    return v.clone();
                }
            }
        }
        let v = f(&self.db);
        self.ui
            .qcache
            .insert(key.to_string(), (self.ui.qgen, now, Box::new(v.clone())));
        v
    }

    fn run_actions(&mut self, ctx: &egui::Context) {
        let actions = std::mem::take(&mut self.actions);
        if !actions.is_empty() {
            self.ui.qgen += 1;
            // an action changes what is on screen (page, toast, setting): draw the result now,
            // not on the next unrelated event
            ctx.request_repaint();
        }
        for a in actions {
            self.handle(ctx, a);
        }
    }

    fn handle(&mut self, ctx: &egui::Context, a: Action) {
        let db_err = |app: &mut App, r: stowaway_core::Result<()>| {
            if let Err(e) = r {
                app.toast(format!("Database error: {e}"), ToastKind::Error);
            }
        };
        match a {
            Action::Goto(pg) => {
                if self.bigpicture {
                    self.bigpicture = false;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
                }
                self.goto(pg, ctx)
            }
            Action::Back => {
                let prev = self.history.pop().unwrap_or(Page::Library);
                self.page = if matches!(prev, Page::Details(_)) {
                    Page::Library
                } else {
                    prev
                };
                self.page_t0 = ctx.input(|i| i.time);
            }
            Action::Play(id) | Action::PlayInstall(id, _)
                if matches!(
                    self.run_state(id),
                    RunState::Launching | RunState::Running | RunState::Closing
                ) =>
            {
                self.toast("That game is already running.", ToastKind::Info);
            }
            Action::Play(id) => self.play(id, None),
            Action::PlayInstall(id, inst) => self.play(id, Some(inst)),
            Action::CloseGame(id) => self
                .backend
                .tracker
                .send(stowaway_core::process::Command::RequestClose(id)),
            Action::ForceKill(id) => self
                .backend
                .tracker
                .send(stowaway_core::process::Command::ForceKill(id)),
            Action::ToggleFav(id) => {
                let v = self.game(id).is_some_and(|g| !g.favorite);
                let r = self.db.set_favorite(id, v);
                db_err(self, r);
                self.reload();
            }
            Action::SetHidden(id, v) => {
                let r = self.db.set_hidden(id, v);
                db_err(self, r);
                self.reload();
                self.toast(
                    if v {
                        "Game hidden from the library."
                    } else {
                        "Game is visible again."
                    },
                    ToastKind::Info,
                );
            }
            Action::Remove(id) => {
                let r = self.db.remove_game(id);
                db_err(self, r);
                if matches!(self.page, Page::Details(i) if i == id) {
                    self.page = Page::Library;
                }
                self.reload();
                self.toast(
                    "Removed from the library. No files were deleted.",
                    ToastKind::Success,
                );
            }
            Action::Rename(id, t) => {
                let r = self.db.rename(id, t.as_deref());
                db_err(self, r);
                self.reload();
            }
            Action::OpenFolder(p) => {
                if let Err(e) = stowaway_core::launch::open_folder(&p) {
                    self.toast(e, ToastKind::Error);
                }
            }
            Action::AddTag(id, t) => {
                let r = self.db.add_tag(id, &t);
                db_err(self, r);
                self.reload();
            }
            Action::RemoveTag(id, t) => {
                let r = self.db.remove_tag(id, &t);
                db_err(self, r);
                self.reload();
            }
            Action::SetCollection(g, c, m) => {
                let r = self.db.set_in_collection(c, g, m);
                db_err(self, r);
                self.reload();
            }
            Action::CreateCollection(n) => match self.db.create_collection(&n) {
                Ok(_) => self.reload(),
                Err(e) => self.toast(
                    format!("Could not create collection: {e}"),
                    ToastKind::Error,
                ),
            },
            Action::DeleteCollection(id) => {
                let r = self.db.delete_collection(id);
                db_err(self, r);
                if self.filters.collection == Some(id) {
                    self.filters.collection = None;
                }
                self.reload();
            }
            Action::SetDefaultInstall(g, i) => {
                let r = self.db.set_default_install(g, i);
                db_err(self, r);
                self.reload();
            }
            Action::SetLaunchOptions { install, args, wd } => {
                if let Some(w) = &wd {
                    if !w.is_dir() {
                        self.toast("That working directory does not exist.", ToastKind::Error);
                        return;
                    }
                }
                let r = self.db.set_launch_options(install, &args, wd.as_deref());
                db_err(self, r);
                self.reload();
                self.toast("Launch settings saved.", ToastKind::Success);
            }
            Action::PickArt(id, slot) => {
                let Some(f) = rfd::FileDialog::new()
                    .add_filter("Images", &["png", "jpg", "jpeg", "webp"])
                    .pick_file()
                else {
                    return;
                };
                let name = match slot {
                    ArtSlot::Cover => "cover",
                    ArtSlot::Background => "background",
                    ArtSlot::Logo => "logo",
                };
                let ext = f
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("png")
                    .to_lowercase();
                if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
                    self.toast("Please choose a PNG, JPG or WebP image.", ToastKind::Error);
                    return;
                }
                let dest_dir = self.paths.user_art.join(id.to_string());
                let dest = dest_dir.join(format!("{name}-{}.{ext}", now_ts()));
                let ok = std::fs::create_dir_all(&dest_dir)
                    .and_then(|_| std::fs::copy(&f, &dest))
                    .is_ok();
                if !ok {
                    self.toast("Could not copy that image.", ToastKind::Error);
                    return;
                }
                if image::open(&dest).is_err() {
                    let _ = std::fs::remove_file(&dest);
                    self.toast("That file is not a readable image.", ToastKind::Error);
                    return;
                }
                let r = self.db.set_user_art(id, slot, Some(&dest));
                db_err(self, r);
                self.reload();
                self.toast("Custom artwork applied.", ToastKind::Success);
            }
            Action::ResetArt(id, slot) => {
                let r = self.db.set_user_art(id, slot, None);
                db_err(self, r);
                self.reload();
            }
            Action::RefreshMeta(id) => {
                if let Some(g) = self.game(id) {
                    self.backend
                        .meta
                        .send(stowaway_core::metadata::MetaCmd::Refresh(
                            stowaway_core::metadata::MetaRequest {
                                game_id: id,
                                title: g.title.clone(),
                                steam_appid: g.installs.iter().find_map(|i| i.steam_appid),
                            },
                        ));
                    self.toast("Looking up artwork and details…", ToastKind::Info);
                }
            }
            Action::Shortcut(id) => {
                if let Some(g) = self.game(id) {
                    match stowaway_core::launch::create_desktop_shortcut(
                        g.display_title(),
                        id,
                        &self.exe_path,
                    ) {
                        Ok(p) => self.toast(
                            format!(
                                "Desktop shortcut created: {}",
                                p.file_name().unwrap_or_default().to_string_lossy()
                            ),
                            ToastKind::Success,
                        ),
                        Err(e) => self.toast(e, ToastKind::Error),
                    }
                }
            }
            Action::ConfirmInstall(i) => {
                let r = self.db.set_install_status(i, InstallStatus::Confirmed);
                db_err(self, r);
                self.reload();
            }
            Action::RejectInstall(i) => {
                let r = self.db.set_install_status(i, InstallStatus::Rejected);
                db_err(self, r);
                self.reload();
            }
            Action::QuickScan => {
                if self
                    .backend
                    .quick_running
                    .load(std::sync::atomic::Ordering::Relaxed)
                {
                    self.toast("A scan is already running.", ToastKind::Info);
                } else {
                    self.backend.quick_scan(false);
                }
            }
            Action::DeepScan(roots) => {
                if roots.is_empty() {
                    self.toast(
                        "Select at least one drive or folder to scan.",
                        ToastKind::Error,
                    );
                } else if self.deep_running() {
                    self.toast("A deep scan is already running.", ToastKind::Info);
                } else {
                    self.backend.deep_scan(roots);
                }
            }
            Action::AddExclusion(p) => {
                let r = self.db.add_exclusion(&p);
                db_err(self, r);
            }
            Action::RemoveExclusion(p) => {
                let r = self.db.remove_exclusion(&p);
                db_err(self, r);
            }
            Action::AddScanRoot(p) => {
                let r = self.db.add_scan_root(&p);
                db_err(self, r);
                self.backend.quick_scan(false);
            }
            Action::RemoveScanRoot(p) => {
                let r = self.db.remove_scan_root(&p);
                db_err(self, r);
            }
            Action::OpenLauncher(pl) => {
                if let Err(e) = stowaway_core::launch::open_launcher(pl) {
                    self.toast(e, ToastKind::Error);
                }
            }
            Action::ShowInLibrary(pl) => {
                self.filters = Filters {
                    platform: Some(pl),
                    ..Default::default()
                };
                self.q.clear();
                self.view_dirty = true;
                self.goto(Page::Library, ctx);
            }
            Action::AddManualGame { title, exe, args } => {
                match self.db.add_manual_game(&title, &exe, &args) {
                    Ok(id) => {
                        self.reload();
                        self.backend.request_metadata(&self.games.clone(), true);
                        self.toast(
                            format!("{title} added to your library."),
                            ToastKind::Success,
                        );
                        self.goto(Page::Details(id), ctx);
                    }
                    Err(e) => self.toast(format!("Could not add the game: {e}"), ToastKind::Error),
                }
            }
            Action::SaveLook => {
                let s = self.settings.read().clone();
                s.save(&self.db);
                theme::apply(ctx, theme::palette_for(&s), s.reduce_motion, s.ui_scale);
            }
            Action::SaveSettings => {
                let s = self.settings.read().clone();
                s.save(&self.db);
                theme::set_reduce_motion(s.reduce_motion);
                theme::apply(ctx, theme::palette_for(&s), s.reduce_motion, s.ui_scale);
                self.backend.start_watching();
            }
            Action::BackupNow => {
                let name = format!(
                    "library-{}.db",
                    chrono::Local::now().format("%Y%m%d-%H%M%S")
                );
                match self.db.backup_to(&self.paths.backups.join(&name)) {
                    Ok(()) => {
                        self.toast(format!("Backup saved: {name}"), ToastKind::Success);
                        let keep = self.settings.read().backups_to_keep.max(1);
                        prune_backups(&self.paths.backups, keep);
                        self.ui.backups.clear();
                    }
                    Err(e) => self.toast(format!("Backup failed: {e}"), ToastKind::Error),
                }
            }
            Action::RestoreBackup(path) => self.restore_backup(path),
            Action::ExportLibrary => crate::pages::settings::export_library(self),
            Action::ImportLibrary => crate::pages::settings::import_library(self),
            Action::ClearArtCache => {
                self.art.clear();
                let _ = std::fs::remove_dir_all(&self.paths.art);
                let _ = std::fs::create_dir_all(&self.paths.art);
                let _ = self.db.conn().execute("UPDATE games SET cover_path=NULL, background_path=NULL, logo_path=NULL, meta_checked_at=NULL", []);
                let _ = self.db.conn().execute("DELETE FROM meta_cache", []);
                self.ui.art_cache_bytes = None;
                self.reload();
                self.toast(
                    "Artwork cache cleared. Artwork will be fetched again.",
                    ToastKind::Success,
                );
                self.backend.request_metadata(&self.games.clone(), false);
            }
            Action::ClearScanCache => {
                let r = self.db.cache_clear();
                db_err(self, r);
                self.toast(
                    "Scan cache cleared. The next deep scan will re-inspect every folder.",
                    ToastKind::Success,
                );
            }
            Action::ApplyStartup => {
                let (on, min) = {
                    let s = self.settings.read();
                    (s.start_with_windows, s.start_minimized)
                };
                if let Err(e) = stowaway_core::launch::set_run_at_startup(on, &self.exe_path, min) {
                    self.toast(
                        format!("Could not change startup setting: {e}"),
                        ToastKind::Error,
                    );
                }
            }
            Action::CheckUpdates => {
                if !self.ui.update_checking
                    && !self.ui.update_downloading
                    && self.ui.update_ready.is_none()
                {
                    self.ui.update_checking = true;
                    self.ui.update_msg = Some("Checking…".into());
                    self.backend.check_updates();
                }
            }
            Action::SyncPlaytime => {
                if !self.ui.playtime_busy {
                    self.ui.playtime_busy = true;
                    self.ui.playtime_message = Some("Reading recorded launcher hours…".into());
                    self.backend.sync_playtime(None);
                }
            }
            Action::ImportPlaytime => {
                if !self.ui.playtime_busy {
                    if let Some(file) = rfd::FileDialog::new()
                        .add_filter("Playtime history", &["json", "csv"])
                        .pick_file()
                    {
                        self.ui.playtime_busy = true;
                        self.backend.sync_playtime(Some(file));
                    }
                }
            }
            Action::RepairCovers => {
                let _=self.db.conn().execute("DELETE FROM meta_cache WHERE key LIKE 'artwork:portrait-v2:%' OR key LIKE 'steam:assets:%'",[]);
                self.backend.request_metadata(&self.games.clone(), false);
                self.toast(
                    "Looking for original high-resolution game posters…",
                    ToastKind::Info,
                );
            }
            Action::DownloadUpdate => {
                if !self.ui.update_downloading && self.ui.update_ready.is_none() {
                    if let Some(release) = self.ui.update_release.clone() {
                        self.ui.update_downloading = true;
                        self.ui.update_msg =
                            Some("Downloading update… You can keep using Launched.".into());
                        self.backend.download_update(release);
                    }
                }
            }
            Action::ApplyUpdate => {
                let scanning =
                    self.backend
                        .quick_running
                        .load(std::sync::atomic::Ordering::Relaxed)
                        || self.backend.deep.lock().as_ref().is_some_and(|d| {
                            !d.finished.load(std::sync::atomic::Ordering::Relaxed)
                        });
                if self
                    .backend
                    .tracker
                    .any_running
                    .load(std::sync::atomic::Ordering::Relaxed)
                    || scanning
                {
                    self.toast("Close running games and finish or cancel scans before restarting to update.", ToastKind::Info);
                } else if let Some(staged) = &self.ui.update_ready {
                    match crate::updater::start(staged, true) {
                        Ok(()) => {
                            self.ui.update_launched = true;
                            self.quitting = true;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        Err(e) => self.toast(e, ToastKind::Error),
                    }
                }
            }
            Action::EnterBigPicture => {
                self.ui.pal_open = false;
                self.bigpicture = true;
                self.ui.bp_index = 0;
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true));
            }
            Action::ExitBigPicture => {
                self.bigpicture = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
            }
            Action::ClearHistory => {
                let _ = self.db.conn().execute("DELETE FROM scans", []);
            }
        }
    }

    fn play(&mut self, id: i64, install: Option<i64>) {
        let Some(g) = self.game(id).cloned() else {
            return;
        };
        let inst = match install {
            Some(i) => g.installs.iter().find(|x| x.id == i),
            None => g.default_install(),
        };
        let Some(inst) = inst else {
            self.toast("This game has no launchable install.", ToastKind::Error);
            return;
        };
        match self.backend.launch(&g, inst) {
            Ok(note) => {
                self.launched_here.insert(g.id);
                self.toast(
                    note.unwrap_or_else(|| format!("Launching {}…", g.display_title())),
                    ToastKind::Info,
                );
                self.reload();
            }
            Err(e) => {
                self.running.remove(&id);
                self.toast(e, ToastKind::Error);
            }
        }
    }

    fn restore_backup(&mut self, path: PathBuf) {
        if !self.running.is_empty() {
            self.toast(
                "Close your running games before restoring a backup.",
                ToastKind::Error,
            );
            return;
        }
        if let Err(e) = Db::validate_backup(&path) {
            self.toast(format!("That backup cannot be used: {e}"), ToastKind::Error);
            return;
        }
        // Save the current state first, then copy the backup over the live database.
        let safety = self.paths.backups.join(format!(
            "library-before-restore-{}.db",
            chrono::Local::now().format("%Y%m%d-%H%M%S")
        ));
        if let Err(e) = self.db.backup_to(&safety) {
            self.toast(
                format!("Could not save the current state first: {e}"),
                ToastKind::Error,
            );
            return;
        }
        let conn = self.db.conn();
        let ok = {
            let p = path.to_string_lossy().replace('\'', "''");
            conn.execute_batch(&format!(
                "ATTACH DATABASE '{p}' AS bk;
                 BEGIN;
                 DELETE FROM tags; DELETE FROM collection_games; DELETE FROM collections; DELETE FROM sessions; DELETE FROM installs; DELETE FROM games;
                 DELETE FROM exclusions; DELETE FROM scan_roots; DELETE FROM settings;
                 INSERT INTO games SELECT * FROM bk.games;
                 INSERT INTO installs SELECT * FROM bk.installs;
                 INSERT INTO tags SELECT * FROM bk.tags;
                 INSERT INTO collections SELECT * FROM bk.collections;
                 INSERT INTO collection_games SELECT * FROM bk.collection_games;
                 INSERT INTO sessions SELECT * FROM bk.sessions;
                 INSERT INTO exclusions SELECT * FROM bk.exclusions;
                 INSERT INTO scan_roots SELECT * FROM bk.scan_roots;
                 INSERT INTO settings SELECT * FROM bk.settings;
                 COMMIT;
                 DETACH DATABASE bk;"
            ))
            .map_err(|e| {
                let _ = conn.execute_batch("ROLLBACK; DETACH DATABASE bk;");
                e.to_string()
            })
        };
        match ok {
            Ok(()) => {
                let mut restored = Settings::load(&self.db);
                // a backup from before the setup page existed must not bring the wizard back
                restored.setup_done = true;
                *self.settings.write() = restored;
                self.art.clear();
                self.reload();
                self.toast("Library restored from backup.", ToastKind::Success);
            }
            Err(e) => self.toast(
                format!("Restore failed, nothing was changed: {e}"),
                ToastKind::Error,
            ),
        }
    }
}

fn build_blob(g: &Game) -> String {
    let mut s = String::new();
    s.push_str(&g.display_title().to_lowercase());
    s.push(' ');
    s.push_str(&g.title.to_lowercase());
    for t in &g.tags {
        s.push(' ');
        s.push_str(&t.to_lowercase());
    }
    for x in &g.genres {
        s.push(' ');
        s.push_str(&x.to_lowercase());
    }
    if let Some(d) = &g.developer {
        s.push(' ');
        s.push_str(&d.to_lowercase());
    }
    for pl in g.platforms() {
        s.push(' ');
        s.push_str(&pl.label().to_lowercase());
    }
    s
}

pub fn paint_logo(painter: &egui::Painter, r: Rect, color: Color32) {
    crate::brand::paint_logo(painter, r, color);
}

impl eframe::App for App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        if p().glass {
            return [0.0, 0.0, 0.0, 0.0];
        }
        let c = p().bg0;
        [
            c.r() as f32 / 255.0,
            c.g() as f32 / 255.0,
            c.b() as f32 / 255.0,
            1.0,
        ]
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let t0 = std::time::Instant::now();
        self.update_inner(ctx, frame);
        self.dev_bench(ctx, t0.elapsed());
        if let Ok(f) = std::env::var("STOWAWAY_SMOKE") {
            // developer aid: log frames that took long enough to be felt as lag
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            if ms > 10.0 {
                use std::io::Write;
                if let Ok(mut o) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(format!("{f}.slow"))
                {
                    let _ = writeln!(o, "{:.1}s {ms:.1}ms {:?}", ctx.input(|i| i.time), self.page);
                }
            }
        }
        pace_frames();
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // a downloaded update installs quietly as Launched closes; the next start is the new version
        if !self.ui.update_launched {
            if let Some(staged) = &self.ui.update_ready {
                let _ = crate::updater::start(staged, false);
            }
        }
        self.backend
            .tracker
            .send(stowaway_core::process::Command::Shutdown);
        self.backend
            .meta
            .send(stowaway_core::metadata::MetaCmd::Shutdown);
        {
            let mut st = self.settings.write();
            if let Some(r) = self.win_rect {
                st.win_rect = r;
            }
            st.win_maximized = self.win_maximized;
        }
        let s = self.settings.read().clone();
        s.save(&self.db);
    }
}

const TOAST_SECS: f64 = 4.5;

impl App {
    fn update_inner(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some((id, at)) = self.hide_after {
            let now = ctx.input(|i| i.time);
            if !matches!(self.run_state(id), RunState::Running) {
                self.hide_after = None; // the game already ended or is closing
            } else if now >= at {
                self.hide_after = None;
                if self.tray.is_some() {
                    crate::win::hide_window();
                    self.window_hidden = true;
                } else {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                }
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(500));
            }
        }
        // Raw wheel input: egui eases wheel movement over a fraction of a second, which feels like
        // the page chases the mouse. Hand the scroll areas the exact movement of this frame.
        ctx.input_mut(|i| i.smooth_scroll_delta = i.raw_scroll_delta);
        // remember where the window is so it reopens in the same place and size
        let z = ctx.zoom_factor();
        ctx.input(|i| {
            let v = i.viewport();
            let max = v.maximized.unwrap_or(false);
            self.win_maximized = max;
            if !max && !v.minimized.unwrap_or(false) && !v.fullscreen.unwrap_or(false) {
                if let (Some(o), Some(inn)) = (v.outer_rect, v.inner_rect) {
                    if o.min.x > -30000.0 && o.min.y > -30000.0 {
                        // egui points include the UI zoom; the OS window size does not
                        self.win_rect =
                            Some([o.min.x * z, o.min.y * z, inn.width() * z, inn.height() * z]);
                    }
                }
            }
        });
        if self.window_hidden && !self.started_hidden {
            // The window must exist to be shown later from the tray, so it is created normally
            // and hidden once eframe has finished its own first-frame show.
            if ctx.input(|i| i.time) > 0.6 {
                self.started_hidden = true;
                crate::win::hide_window();
            } else {
                ctx.request_repaint_after(std::time::Duration::from_millis(150));
            }
        }
        self.pump_backend(ctx);
        self.art.pump(ctx);
        self.handle_close(ctx);
        self.shortcuts(ctx);
        if self.view_dirty {
            self.rebuild_view();
        }
        if self.page_t0 == 0.0 {
            self.page_t0 = ctx.input(|i| i.time) - 1.0;
        }
        if self.bigpicture {
            crate::pages::bigpicture::ui(self, ctx);
        } else if self.ui.setup.is_some() {
            self.resize_borders(ctx);
            self.title_bar(ctx);
            let pal = p();
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(pal.bg0))
                .show(ctx, |ui| crate::pages::setup::ui(self, ui));
        } else {
            self.resize_borders(ctx);
            self.title_bar(ctx);
            let pal = p();
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(pal.bg0))
                .show(ctx, |ui| {
                    let t = ((ctx.input(|i| i.time) - self.page_t0)
                        / theme::dur(0.24).max(0.001) as f64)
                        .clamp(0.0, 1.0) as f32;
                    let t = if theme::reduced() {
                        1.0
                    } else {
                        1.0 - (1.0 - t).powi(3)
                    };
                    if t < 1.0 {
                        ctx.request_repaint();
                    }
                    ui.set_opacity(t.max(0.02));
                    ui.add_space((1.0 - t) * 14.0);
                    match self.page {
                        Page::Home => crate::pages::home::ui(self, ui),
                        Page::Library => crate::pages::library::ui(self, ui),
                        Page::Details(id) => crate::pages::details::ui(self, ui, id),
                        Page::Platforms => crate::pages::stats::ui(self, ui),
                        Page::Discovery => crate::pages::discovery::ui(self, ui),
                        Page::Stats => crate::pages::stats::ui(self, ui),
                        Page::Settings => crate::pages::settings::ui(self, ui),
                    }
                });
            // startup overlay: a short fade from the brand screen
            self.startup_overlay(ctx);
        }
        if !self.bigpicture {
            self.palette(ctx);
        }
        self.dialogs(ctx);
        self.toasts_ui(ctx);
        self.run_actions(ctx);
        // a notification added after this frame's toast pass needs a frame of its own
        if self.toasts.iter().any(|t| t.born == 0.0) {
            ctx.request_repaint();
        }
        self.dev_screenshots(ctx);
        self.dev_autoplay(ctx);
        self.dev_smoke(ctx);
        // periodic light work: drive list refresh only while Discovery is open
        let now = ctx.input(|i| i.time);
        if self.page == Page::Discovery && now - self.drives_checked > 3.0 {
            self.drives = stowaway_core::util::list_drives();
            self.drives_checked = now;
        }
    }
}

impl App {
    /// Developer aid: `STOWAWAY_AUTOPLAY=<game id>` presses Play after startup and quits 30 s later.
    fn dev_autoplay(&mut self, ctx: &egui::Context) {
        let Ok(id) = std::env::var("STOWAWAY_AUTOPLAY") else {
            return;
        };
        let now = ctx.input(|i| i.time);
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
        let started = ctx.data(|d| {
            d.get_temp::<bool>(egui::Id::new("autoplay"))
                .unwrap_or(false)
        });
        if !started && now > 3.0 {
            ctx.data_mut(|d| d.insert_temp(egui::Id::new("autoplay"), true));
            if let Ok(id) = id.parse::<i64>() {
                self.actions.push(Action::Play(id));
            }
        }
        if now > 30.0 {
            self.quitting = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    /// Developer aid: `STOWAWAY_SMOKE=<file>` tours every page and several settings, one step at a
    /// time, writing `index|name|scroll` to the file as each step begins so an outside script can
    /// scroll the window and sample CPU/GPU/RAM. Original settings are restored before it exits.
    fn dev_smoke(&mut self, ctx: &egui::Context) {
        use std::sync::Mutex;
        type Saved = (stowaway_core::config::Settings, Page);
        static STATE: Mutex<Option<(usize, f64, Option<Saved>)>> = Mutex::new(None);
        let Ok(out) = std::env::var("STOWAWAY_SMOKE") else {
            return;
        };
        const STEP: f64 = 7.0;
        // (name, scrolls)
        const STEPS: &[(&str, bool)] = &[
            ("home-idle", false),
            ("home-scroll", true),
            ("library-grid", true),
            ("library-grid-small", true),
            ("library-grid-large", true),
            ("library-list", true),
            ("library-compact", true),
            ("library-idle", false),
            ("details", true),
            ("stats", true),
            ("discovery", true),
            ("settings-tabs", true),
            ("library-light", true),
            ("library-glass", true),
            ("bigpicture", true),
        ];
        static FRAMES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        FRAMES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let now = ctx.input(|i| i.time);
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
        let mut guard = STATE.lock().unwrap();
        if now < 4.0 {
            return;
        }
        let st = guard.get_or_insert_with(|| {
            (
                usize::MAX,
                now,
                Some((self.settings.read().clone(), self.page)),
            )
        });
        let idx = if st.0 == usize::MAX {
            0
        } else {
            ((now - st.1) / STEP) as usize
        };
        if idx >= STEPS.len() {
            if let Some((orig, page)) = st.2.take() {
                *self.settings.write() = orig.clone();
                theme::set_reduce_motion(orig.reduce_motion);
                theme::apply(
                    ctx,
                    theme::palette_for(&orig),
                    orig.reduce_motion,
                    orig.ui_scale,
                );
                self.page = page;
                self.bigpicture = false;
                self.view_dirty = true;
                let _ = std::fs::write(&out, "done");
            }
            if now - st.1 > STEPS.len() as f64 * STEP + 1.0 {
                self.quitting = true;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            return;
        }
        let name = STEPS[idx].0;
        if st.0 != idx {
            if st.0 == usize::MAX {
                st.1 = now;
            }
            st.0 = idx;
            // frames drawn during the step that just ended, for the outside script
            let n = FRAMES.swap(0, std::sync::atomic::Ordering::Relaxed);
            if idx > 0 {
                use std::io::Write;
                if let Ok(mut f) = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(format!("{out}.frames"))
                {
                    let _ = writeln!(f, "{} {:.1}", STEPS[idx - 1].0, n as f64 / STEP);
                }
            }
            let _ = std::fs::write(&out, format!("{idx}|{name}|{}", STEPS[idx].1 as u8));
            let first = self.games.first().map(|g| g.id).unwrap_or(0);
            self.bigpicture = false;
            let look = |this: &mut Self, f: &dyn Fn(&mut stowaway_core::config::Settings)| {
                f(&mut this.settings.write());
                let s = this.settings.read().clone();
                theme::apply(ctx, theme::palette_for(&s), s.reduce_motion, s.ui_scale);
            };
            use stowaway_core::config::{Theme, ViewMode};
            match name {
                "home-idle" | "home-scroll" => self.page = Page::Home,
                "library-grid" => {
                    self.page = Page::Library;
                    look(self, &|s| s.view_mode = ViewMode::Grid);
                }
                "library-grid-small" => look(self, &|s| s.card_size = 0.7),
                "library-grid-large" => look(self, &|s| s.card_size = 1.5),
                "library-list" => look(self, &|s| {
                    s.card_size = 1.0;
                    s.view_mode = ViewMode::List
                }),
                "library-compact" => look(self, &|s| s.view_mode = ViewMode::Compact),
                "library-idle" => look(self, &|s| s.view_mode = ViewMode::Grid),
                "details" => self.page = Page::Details(first),
                "stats" => self.page = Page::Stats,
                "discovery" => self.page = Page::Discovery,
                "settings-tabs" => self.page = Page::Settings,
                "library-light" => {
                    self.page = Page::Library;
                    look(self, &|s| s.theme = Theme::Light);
                }
                "library-glass" => look(self, &|s| s.theme = Theme::Glass),
                "bigpicture" => {
                    look(self, &|s| s.theme = Theme::Dark);
                    self.bigpicture = true;
                }
                _ => {}
            }
            self.page_t0 = now;
            self.view_dirty = true;
        }
        if name == "settings-tabs" {
            self.ui.settings_tab = (((now - st.1) % STEP) / 1.4) as usize % 5;
        }
    }

    /// Developer aid: `STOWAWAY_BENCH=<file>` records per-frame UI cost on Library and Home, then exits.
    fn dev_bench(&mut self, ctx: &egui::Context, dt: std::time::Duration) {
        use std::sync::Mutex;
        static SAMPLES: Mutex<Vec<(u8, f64)>> = Mutex::new(Vec::new());
        let Ok(out) = std::env::var("STOWAWAY_BENCH") else {
            return;
        };
        let now = ctx.input(|i| i.time);
        if now < 4.0 {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
            return;
        }
        let phase: u8 = if now < 9.0 {
            1
        } else if now < 14.0 {
            2
        } else {
            3
        };
        match phase {
            1 => self.page = Page::Library,
            2 => self.page = Page::Home,
            _ => {}
        }
        if phase < 3 {
            SAMPLES
                .lock()
                .unwrap()
                .push((phase, dt.as_secs_f64() * 1000.0));
            ctx.request_repaint();
            return;
        }
        let v = SAMPLES.lock().unwrap().clone();
        let stat = |p: u8| {
            let mut x: Vec<f64> = v.iter().filter(|s| s.0 == p).map(|s| s.1).collect();
            x.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let n = x.len().max(1);
            let mean = x.iter().sum::<f64>() / n as f64;
            format!(
                "frames={} mean_ms={:.2} p95_ms={:.2} max_ms={:.2}",
                x.len(),
                mean,
                x.get(n * 95 / 100).copied().unwrap_or(0.0),
                x.last().copied().unwrap_or(0.0)
            )
        };
        let _ = std::fs::write(
            &out,
            format!(
                "library: {}\nhome: {}\ngames: {}\n",
                stat(1),
                stat(2),
                self.games.len()
            ),
        );
        self.quitting = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// Developer aid: `STOWAWAY_SHOT=<dir>[;page,page,...]` walks the pages, saving a PNG of each, then exits.
    fn dev_screenshots(&mut self, ctx: &egui::Context) {
        let Ok(spec) = std::env::var("STOWAWAY_SHOT") else {
            return;
        };
        let (dir, pages) = spec.split_once(';').unwrap_or((
            spec.as_str(),
            "home,library,details,platforms,discovery,stats,settings,bigpicture",
        ));
        let pages: Vec<&str> = pages.split(',').collect();
        ctx.request_repaint_after(std::time::Duration::from_millis(50)); // keep the stepper ticking
        let now = ctx.input(|i| i.time);
        let step = self.ui.bp_row; // reuse as a step counter
        let t_step = self.ui.last_art_size_check; // reuse as last-step timestamp
        let shots: Vec<_> = ctx.input(|i| {
            i.raw
                .events
                .iter()
                .filter_map(|e| {
                    if let egui::Event::Screenshot { image, .. } = e {
                        Some(image.clone())
                    } else {
                        None
                    }
                })
                .collect()
        });
        for img in shots {
            let name = pages.get(step.saturating_sub(1)).copied().unwrap_or("x");
            let _ = std::fs::create_dir_all(dir);
            let rgba: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
            if let Some(buf) =
                image::RgbaImage::from_raw(img.width() as u32, img.height() as u32, rgba)
            {
                let _ = buf.save(format!("{dir}/{name}.png"));
            }
        }
        if now < 3.0 {
            ctx.request_repaint();
            return;
        }
        if now - t_step > 1.6 {
            if step >= pages.len() {
                ctx.request_repaint_after(std::time::Duration::from_millis(200));
                if now - t_step > 2.5 {
                    self.quitting = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
                return;
            }
            let pg = pages[step];
            self.bigpicture = false;
            self.ui.pal_open = false;
            self.ui.setup = None;
            self.dialog = Dialog::None;
            let first = self
                .games
                .iter()
                .filter(|g| g.is_available() && g.last_played.is_some() && g.description.is_some())
                .max_by_key(|g| g.last_played)
                .or_else(|| self.games.first())
                .map(|g| g.id)
                .unwrap_or(0);
            match pg {
                "home" => self.page = Page::Home,
                "library" => self.page = Page::Library,
                "library-platforms" => {
                    self.page = Page::Library;
                    self.sort = SortKey::Platform;
                    self.sort_desc = false;
                    self.view_dirty = true;
                }
                "library-epic" => {
                    self.page = Page::Library;
                    self.filters.platform = Some(Platform::Epic);
                    self.view_dirty = true;
                }
                "details" => self.page = Page::Details(first),
                "platforms" => self.page = Page::Platforms,
                "discovery" => self.page = Page::Discovery,
                "stats" => self.page = Page::Stats,
                "settings" => self.page = Page::Settings,
                "launchers" => {
                    self.page = Page::Settings;
                    self.ui.settings_tab = 4;
                }
                "artwork" => {
                    self.page = Page::Settings;
                    self.ui.settings_tab = 3;
                }
                "bigpicture" => self.bigpicture = true,
                "toast" => {
                    self.page = Page::Library;
                    self.toast("Played Dead Air for 1h 12m.", ToastKind::Info);
                    self.toast("Library restored from backup.", ToastKind::Success);
                    self.toast("Could not read the file: access denied.", ToastKind::Error);
                }
                "setup" => self.ui.setup = Some(crate::pages::setup::Setup::default()),
                "setup2" => {
                    self.ui.setup = Some(crate::pages::setup::Setup {
                        step: 1,
                        t0: now,
                        ..Default::default()
                    })
                }
                "palette" => {
                    self.page = Page::Library;
                    self.open_palette();
                    self.ui.pal_q = "cri".into();
                }
                "dialog" => {
                    self.page = Page::Library;
                    self.dialog = Dialog::AddGame {
                        title: "My Game".into(),
                        exe: String::new(),
                        args: String::new(),
                    };
                }
                _ => {}
            }
            self.page_t0 = now - 1.0;
            self.ui.bp_row = step + 1;
            self.ui.last_art_size_check = now;
        } else if now - t_step > 1.0 && now - t_step < 1.1 {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(60));
    }

    fn startup_overlay(&mut self, ctx: &egui::Context) {
        let t = ctx.input(|i| i.time);
        let dur = if theme::reduced() { 0.0 } else { 0.9 };
        if t > dur + 0.1 || dur == 0.0 {
            return;
        }
        let k = (t / dur).clamp(0.0, 1.0) as f32;
        let out = ((k - 0.45) / 0.55).clamp(0.0, 1.0);
        let a = 1.0 - out * out;
        let pal = p();
        let screen = ctx.screen_rect();
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Tooltip,
            egui::Id::new("startup"),
        ));
        painter.rect_filled(
            screen,
            CornerRadius::ZERO,
            theme::with_alpha(pal.bg0, (255.0 * a) as u8),
        );
        let rise = (1.0 - (k * 2.2).min(1.0)).powi(2) * 18.0;
        let c = screen.center() + vec2(0.0, rise);
        paint_logo(
            &painter,
            Rect::from_center_size(c - vec2(0.0, 18.0), vec2(48.0, 48.0)),
            theme::with_alpha(pal.accent, (255.0 * a) as u8),
        );
        painter.text(
            c + vec2(0.0, 30.0),
            Align2::CENTER_CENTER,
            "Launched",
            theme::heading(26.0),
            theme::with_alpha(pal.text, (255.0 * a) as u8),
        );
        ctx.request_repaint();
    }
}

/// Caps the frame rate at the fastest connected monitor's refresh rate. Swap-interval vsync is not honoured on some
/// drivers/compositors, and without this an animation or scroll redraws hundreds of times a second.
fn pace_frames() {
    use std::sync::{Mutex, OnceLock};
    use std::time::{Duration, Instant};
    static MIN: OnceLock<Duration> = OnceLock::new();
    // when the next frame is due; advancing it by a fixed step keeps frame times even
    static DUE: Mutex<Option<Instant>> = Mutex::new(None);
    let min = *MIN.get_or_init(|| {
        let hz = crate::win::refresh_rate_hz().clamp(30, 360);
        Duration::from_micros(1_000_000 / u64::from(hz))
    });
    let mut due = DUE.lock().unwrap();
    let now = Instant::now();
    let target = match *due {
        // idle gap or running behind: restart the schedule instead of bursting to catch up
        Some(d) if d + min > now && d <= now + min => d,
        _ => now,
    };
    if target > now {
        let coarse = target - Duration::from_micros(350);
        if coarse > now {
            std::thread::sleep(coarse - now);
        }
        while Instant::now() < target {
            std::hint::spin_loop();
        }
    }
    *due = Some(target + min);
}
