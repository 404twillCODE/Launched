//! Everything that happens off the UI thread: scans, ingestion, size calculation,
//! session recording, backups, metadata, launching helpers. The UI only sends
//! requests and receives `Msg`s.

use crossbeam_channel::{unbounded, Receiver, Sender};
use eframe::egui;
use launched_core::config::Settings;
use launched_core::db::Db;
use launched_core::detect::{self, DetectOptions};
use launched_core::metadata::{MetaCmd, MetaRequest, MetaSettings, MetadataService};
use launched_core::model::*;
use launched_core::paths::AppPaths;
use launched_core::process::{
    self, Command as TrackCmd, Event as TrackEvent, RunState, Tracker, WatchEntry,
};
use launched_core::scan::{self, DeepScanConfig, Progress, ScanControl};
use launched_core::watch::{self, WatchSignal};
use parking_lot::{Mutex, RwLock};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub type SharedSettings = Arc<RwLock<Settings>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    Info,
    Success,
    Error,
}

#[derive(Debug, Clone)]
pub enum TrayCmd {
    Show,
    Quit,
    QuickScan,
    Launch(i64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pad {
    Up,
    Down,
    Left,
    Right,
    A,
    B,
    X,
    Y,
    Start,
    LB,
    RB,
}

pub enum Msg {
    /// The database changed (scan results, art, sessions…): reload the library.
    Reload,
    ScanStep(String),
    QuickDone,
    DeepDone {
        dirs: u64,
        found: u64,
        cancelled: bool,
        new_games: usize,
    },
    Run {
        game_id: i64,
        state: RunState,
    },
    LaunchTimedOut(i64),
    SessionRecorded {
        game_id: i64,
        secs: i64,
    },
    Toast(String, ToastKind),
    Watch(WatchSignal),
    Tray(TrayCmd),
    Pad(Pad),
    Update(Result<Option<crate::updater::Release>, String>),
    UpdateProgress(u64, u64),
    UpdateReady(Result<crate::updater::StagedUpdate, String>),
    PlaytimeSynced(Result<launched_core::playtime::Report, String>),
}

pub struct Backend {
    pub tx: Sender<Msg>,
    pub rx: Receiver<Msg>,
    pub ctx: egui::Context,
    pub paths: AppPaths,
    pub settings: SharedSettings,
    pub tracker: Arc<Tracker>,
    pub meta: Arc<MetadataService>,
    pub quick_running: Arc<AtomicBool>,
    pub deep: Mutex<Option<DeepHandle>>,
    _watcher: Mutex<Option<watch::Watcher_>>,
}

#[derive(Clone)]
pub struct DeepHandle {
    pub ctl: Arc<ScanControl>,
    pub progress: Arc<Progress>,
    pub finished: Arc<AtomicBool>,
}

fn repaint_tx(ctx: &egui::Context, tx: &Sender<Msg>, m: Msg) {
    let _ = tx.send(m);
    ctx.request_repaint();
}

impl Backend {
    pub fn new(ctx: egui::Context, paths: AppPaths, settings: SharedSettings) -> Backend {
        let (tx, rx) = unbounded();
        let tracker = {
            let c = ctx.clone();
            Arc::new(Tracker::start(move || c.request_repaint()))
        };
        // Pump tracker events on a background thread so sessions are recorded even when the window is hidden.
        {
            let tracker = tracker.clone();
            let tx = tx.clone();
            let ctx = ctx.clone();
            let db_path = paths.db.clone();
            std::thread::Builder::new()
                .name("tracker-pump".into())
                .spawn(move || {
                    let Ok(db) = Db::open(&db_path) else { return };
                    while let Ok(ev) = tracker.events.recv() {
                        match ev {
                            TrackEvent::State { game_id, state } => {
                                repaint_tx(&ctx, &tx, Msg::Run { game_id, state })
                            }
                            TrackEvent::LaunchTimedOut { game_id } => {
                                repaint_tx(&ctx, &tx, Msg::LaunchTimedOut(game_id))
                            }
                            TrackEvent::SessionEnded {
                                game_id,
                                install_id,
                                started,
                                ended,
                            } => {
                                if let Err(e) =
                                    db.record_session(game_id, Some(install_id), started, ended)
                                {
                                    tracing::warn!("recording session failed: {e}");
                                }
                                repaint_tx(
                                    &ctx,
                                    &tx,
                                    Msg::SessionRecorded {
                                        game_id,
                                        secs: ended - started,
                                    },
                                );
                                repaint_tx(&ctx, &tx, Msg::Reload);
                            }
                        }
                    }
                })
                .ok();
        }
        let meta = {
            let s = settings.clone();
            let c = ctx.clone();
            let t = tx.clone();
            Arc::new(MetadataService::start(
                paths.db.clone(),
                paths.art.clone(),
                Arc::new(move || {
                    let s = s.read();
                    MetaSettings {
                        online: s.online_metadata,
                        steamgriddb_key: s.steamgriddb_key.clone(),
                    }
                }),
                Arc::new(move |_game| {
                    let _ = t.send(Msg::Reload);
                    c.request_repaint();
                }),
            ))
        };
        Backend {
            tx,
            rx,
            ctx,
            paths,
            settings,
            tracker,
            meta,
            quick_running: Arc::new(AtomicBool::new(false)),
            deep: Mutex::new(None),
            _watcher: Mutex::new(None),
        }
    }

    fn detect_options(&self, db: &Db) -> DetectOptions {
        let s = self.settings.read();
        DetectOptions {
            emulators: s.emulators.clone(),
            disabled: Platform::ALL
                .into_iter()
                .filter(|p| !s.platform_enabled(*p))
                .collect(),
            exclusions: db.exclusions().unwrap_or_default(),
            extra_roots: db.scan_roots().unwrap_or_default(),
            drives: Vec::new(),
        }
    }

    // ------------------------------------------------------------ scans

    pub fn quick_scan(&self, silent: bool) {
        if self.quick_running.swap(true, Ordering::SeqCst) {
            return;
        }
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let db_path = self.paths.db.clone();
        let flag = self.quick_running.clone();
        let meta = self.meta.clone();
        let opts_src = {
            let Ok(db) = Db::open(&db_path) else {
                flag.store(false, Ordering::SeqCst);
                return;
            };
            self.detect_options(&db)
        };
        std::thread::Builder::new()
            .name("quick-scan".into())
            .spawn(move || {
                let result = (|| -> Result<(usize, usize), String> {
                    let mut db = Db::open(&db_path).map_err(|e| e.to_string())?;
                    let scan_id = db
                        .begin_scan("quick", "known locations")
                        .map_err(|e| e.to_string())?;
                    let txs = tx.clone();
                    let cx = ctx.clone();
                    let found = detect::quick_scan(&opts_src, &move |s| {
                        let _ = txs.send(Msg::ScanStep(s.to_string()));
                        cx.request_repaint();
                    });
                    let n = found.len();
                    let new_games = ingest(&mut db, found, &meta);
                    if Settings::load(&db).import_launcher_playtime {
                        let report = launched_core::playtime::sync(&db);
                        repaint_tx(&ctx, &tx, Msg::PlaytimeSynced(report));
                    }
                    let _ = db.refresh_availability();
                    let _ = db.finish_scan(scan_id, "finished", n, new_games);
                    Ok((n, new_games))
                })();
                match result {
                    Ok(_) => {
                        repaint_tx(&ctx, &tx, Msg::Reload);
                        repaint_tx(&ctx, &tx, Msg::QuickDone);
                        let _ = silent;
                    }
                    Err(e) => repaint_tx(
                        &ctx,
                        &tx,
                        Msg::Toast(format!("Scan failed: {e}"), ToastKind::Error),
                    ),
                }
                flag.store(false, Ordering::SeqCst);
                repaint_tx(&ctx, &tx, Msg::ScanStep(String::new()));
                compute_sizes(&db_path, &tx, &ctx);
            })
            .ok();
    }

    pub fn deep_scan(&self, roots: Vec<PathBuf>) {
        {
            let g = self.deep.lock();
            if g.as_ref()
                .is_some_and(|h| !h.finished.load(Ordering::SeqCst))
            {
                return;
            }
        }
        let ctl = ScanControl::new();
        let progress = Progress::new();
        let finished = Arc::new(AtomicBool::new(false));
        *self.deep.lock() = Some(DeepHandle {
            ctl: ctl.clone(),
            progress: progress.clone(),
            finished: finished.clone(),
        });
        let (tx, ctx, db_path, meta) = (
            self.tx.clone(),
            self.ctx.clone(),
            self.paths.db.clone(),
            self.meta.clone(),
        );
        let settings = self.settings.clone();
        let tracker_flag = self.tracker.any_running.clone();
        let (exclusions, known) = match Db::open(&db_path) {
            Ok(db) => {
                let known: Vec<PathBuf> = db
                    .load_games()
                    .map(|g| {
                        g.iter()
                            .flat_map(|g| g.installs.iter())
                            .filter(|i| {
                                i.platform != Platform::Standalone && i.platform != Platform::Manual
                            })
                            .filter_map(|i| i.install_dir.clone())
                            .collect()
                    })
                    .unwrap_or_default();
                (db.exclusions().unwrap_or_default(), known)
            }
            Err(_) => (vec![], vec![]),
        };
        std::thread::Builder::new()
            .name("deep-scan".into())
            .spawn(move || {
                let Ok(mut db) = Db::open(&db_path) else {
                    finished.store(true, Ordering::SeqCst);
                    return;
                };
                let scope = roots
                    .iter()
                    .map(|r| r.display().to_string())
                    .collect::<Vec<_>>()
                    .join("; ");
                let scan_id = db.begin_scan("deep", &scope).unwrap_or(0);
                let cfg = DeepScanConfig {
                    roots,
                    exclusions,
                    speed: settings.read().scan_speed,
                    db_path: Some(db_path.clone()),
                    known_dirs: known,
                };
                let buffer: Mutex<Vec<Discovered>> = Mutex::new(Vec::new());
                let done = AtomicBool::new(false);
                let mut total_new = 0usize;
                let mut total_found = 0usize;
                let summary = std::thread::scope(|s| {
                    let h = s.spawn(|| {
                        let r = scan::deep_scan(&cfg, &ctl, &progress, &|d| buffer.lock().push(d));
                        done.store(true, Ordering::SeqCst);
                        r
                    });
                    let mut auto_paused = false;
                    loop {
                        std::thread::sleep(std::time::Duration::from_millis(400));
                        // pause expensive work while a game runs
                        if settings.read().pause_scans_while_playing {
                            let playing = tracker_flag.load(Ordering::Relaxed);
                            if playing && !ctl.pause.load(Ordering::Relaxed) {
                                ctl.pause.store(true, Ordering::Relaxed);
                                auto_paused = true;
                            } else if !playing && auto_paused {
                                ctl.pause.store(false, Ordering::Relaxed);
                                auto_paused = false;
                            }
                        }
                        let batch: Vec<Discovered> = std::mem::take(&mut *buffer.lock());
                        if !batch.is_empty() {
                            total_found += batch.len();
                            total_new += ingest(&mut db, batch, &meta);
                            repaint_tx(&ctx, &tx, Msg::Reload);
                        }
                        ctx.request_repaint();
                        if done.load(Ordering::SeqCst) {
                            break;
                        }
                    }
                    h.join().unwrap_or_default()
                });
                let rest: Vec<Discovered> = std::mem::take(&mut *buffer.lock());
                if !rest.is_empty() {
                    total_found += rest.len();
                    total_new += ingest(&mut db, rest, &meta);
                }
                let _ = db.refresh_availability();
                let status = if summary.cancelled {
                    "cancelled"
                } else {
                    "finished"
                };
                let _ = db.finish_scan(scan_id, status, total_found, total_new);
                finished.store(true, Ordering::SeqCst);
                repaint_tx(&ctx, &tx, Msg::Reload);
                repaint_tx(
                    &ctx,
                    &tx,
                    Msg::DeepDone {
                        dirs: summary.dirs_scanned,
                        found: summary.found,
                        cancelled: summary.cancelled,
                        new_games: total_new,
                    },
                );
                compute_sizes(&db_path, &tx, &ctx);
            })
            .ok();
    }

    // ------------------------------------------------------------ watching

    pub fn start_watching(&self) {
        let enabled = self.settings.read().watch_filesystem;
        let mut g = self._watcher.lock();
        if !enabled {
            *g = None;
            return;
        }
        let extra = Db::open(&self.paths.db)
            .and_then(|d| d.scan_roots())
            .unwrap_or_default();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        *g = Some(watch::start(extra, move |sig| {
            repaint_tx(&ctx, &tx, Msg::Watch(sig))
        }));
    }

    // ------------------------------------------------------------ process tracking

    pub fn sync_watch_entries(&self, games: &[Game]) {
        let mut v = Vec::new();
        for g in games {
            for i in g
                .installs
                .iter()
                .filter(|i| i.status == InstallStatus::Confirmed)
            {
                let dir_key = i.install_dir.as_deref().map(process::path_key);
                let exe_key = i.exe.as_deref().map(process::path_key);
                // Platforms that launch through a shared client must not claim the client's folder.
                let exe_key = if matches!(i.platform, Platform::Riot) {
                    None
                } else {
                    exe_key
                };
                if dir_key.is_some() || exe_key.is_some() {
                    v.push(WatchEntry {
                        game_id: g.id,
                        install_id: i.id,
                        dir_key,
                        exe_key,
                        steam_appid: i.steam_appid,
                    });
                }
            }
        }
        self.tracker.send(TrackCmd::SetEntries(v));
    }

    pub fn launch(&self, game: &Game, install: &Install) -> Result<Option<String>, String> {
        let out = launched_core::launch::launch(install)?;
        self.tracker.send(TrackCmd::Launched {
            game_id: game.id,
            install_id: install.id,
        });
        if let Ok(db) = Db::open(&self.paths.db) {
            let _ = db.touch_last_played(game.id, now_ts());
        }
        if let Some(n) = &out.note {
            tracing::info!("{n}");
        }
        Ok(out.note)
    }

    pub fn request_metadata(&self, games: &[Game], only_missing: bool) {
        let reqs: Vec<MetaRequest> = games
            .iter()
            .filter(|g| {
                g.installs
                    .iter()
                    .any(|i| i.status == InstallStatus::Confirmed)
            })
            .filter(|g| !only_missing || g.description.is_none() || g.cover().is_none())
            .map(|g| MetaRequest {
                game_id: g.id,
                title: g.title.clone(),
                steam_appid: g.installs.iter().find_map(|i| i.steam_appid),
            })
            .collect();
        self.meta.send(MetaCmd::Enqueue(reqs));
    }

    pub fn auto_backup(&self) {
        let (enabled, keep, last) = {
            let s = self.settings.read();
            (s.auto_backup, s.backups_to_keep.max(1), s.last_backup)
        };
        if !enabled || now_ts() - last < 20 * 3600 {
            return;
        }
        let paths = self.paths.clone();
        let settings = self.settings.clone();
        std::thread::spawn(move || {
            let Ok(db) = Db::open(&paths.db) else { return };
            let name = format!(
                "library-{}.db",
                chrono::Local::now().format("%Y%m%d-%H%M%S")
            );
            if db.backup_to(&paths.backups.join(&name)).is_ok() {
                let snapshot = {
                    let mut s = settings.write();
                    s.last_backup = now_ts();
                    s.clone()
                };
                snapshot.save(&db);
                prune_backups(&paths.backups, keep);
            }
        });
    }

    pub fn check_updates(&self) {
        let (tx, ctx) = (self.tx.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            repaint_tx(&ctx, &tx, Msg::Update(crate::updater::check()));
        });
    }

    pub fn sync_playtime(&self, file: Option<PathBuf>) {
        let (tx, ctx, path) = (self.tx.clone(), self.ctx.clone(), self.paths.db.clone());
        std::thread::spawn(move || {
            let result = (|| {
                let db = Db::open(&path).map_err(|e| e.to_string())?;
                if let Some(file) = file {
                    let rows = launched_core::playtime::read_file(&file)?;
                    launched_core::playtime::apply(&db, &rows)
                } else {
                    launched_core::playtime::sync(&db)
                }
            })();
            repaint_tx(&ctx, &tx, Msg::PlaytimeSynced(result));
            repaint_tx(&ctx, &tx, Msg::Reload);
        });
    }

    pub fn download_update(&self, release: crate::updater::Release) {
        let (tx, ctx, root) = (self.tx.clone(), self.ctx.clone(), self.paths.root.clone());
        std::thread::spawn(move || {
            let result = crate::updater::download(&release, &root, |received, total| {
                repaint_tx(&ctx, &tx, Msg::UpdateProgress(received, total));
            });
            repaint_tx(&ctx, &tx, Msg::UpdateReady(result));
        });
    }
}

pub fn prune_backups(dir: &std::path::Path, keep: usize) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<_> = rd
        .flatten()
        .filter(|e| {
            // Only timestamped backups count; "library-before-restore-*" safety copies are kept.
            let n = e.file_name().to_string_lossy().to_string();
            n.len() == 26
                && n.starts_with("library-2")
                && e.path().extension().is_some_and(|x| x == "db")
        })
        .collect();
    files.sort_by_key(|e| e.file_name());
    if files.len() > keep {
        for e in &files[..files.len() - keep] {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// Writes discoveries to the database (platform-specific first so titles come from the
/// authoritative source) and queues metadata for new games. Returns the number of new games.
fn ingest(db: &mut Db, mut found: Vec<Discovered>, meta: &MetadataService) -> usize {
    found.sort_by_key(|d| matches!(d.platform, Platform::Standalone | Platform::Manual) as u8);
    let mut new_games: Vec<MetaRequest> = Vec::new();
    for d in &found {
        match db.upsert_discovered(d) {
            Ok((game_id, _install, true)) => {
                if !new_games.iter().any(|m| m.game_id == game_id) {
                    new_games.push(MetaRequest {
                        game_id,
                        title: d.title.clone(),
                        steam_appid: d.steam_appid,
                    });
                }
            }
            Ok(_) => {}
            Err(e) => tracing::warn!("could not store '{}': {e}", d.title),
        }
    }
    // only games that are actually new (not merged into an existing game with this title)
    let n = new_games.len();
    // upsert reports a new *install*; a new install of an existing game still wants metadata refreshed lazily.
    meta.send(MetaCmd::Enqueue(new_games));
    n
}

fn compute_sizes(db_path: &std::path::Path, tx: &Sender<Msg>, ctx: &egui::Context) {
    let Ok(db) = Db::open(db_path) else { return };
    let Ok(list) = db.installs_missing_size() else {
        return;
    };
    if list.is_empty() {
        return;
    }
    let (tx, ctx, db_path) = (tx.clone(), ctx.clone(), db_path.to_path_buf());
    std::thread::Builder::new()
        .name("sizes".into())
        .spawn(move || {
            let Ok(db) = Db::open(&db_path) else { return };
            for (id, dir) in list {
                if let Some(sz) =
                    launched_core::util::dir_size(&dir, std::time::Duration::from_secs(25))
                {
                    let _ = db.set_install_size(id, sz);
                }
                std::thread::sleep(std::time::Duration::from_millis(30)); // stay gentle on the disk
            }
            repaint_tx(&ctx, &tx, Msg::Reload);
        })
        .ok();
}

/// Game controller input via gilrs; runs on its own thread.
pub fn start_gamepad(ctx: egui::Context, tx: Sender<Msg>) {
    std::thread::Builder::new()
        .name("gamepad".into())
        .spawn(move || {
            let Ok(mut gilrs) = gilrs::Gilrs::new() else {
                return;
            };
            use gilrs::{Axis, Button, EventType};
            let mut stick_dir: Option<Pad> = None;
            loop {
                while let Some(ev) =
                    gilrs.next_event_blocking(Some(std::time::Duration::from_millis(250)))
                {
                    let pad = match ev.event {
                        EventType::ButtonPressed(b, _) => match b {
                            Button::DPadUp => Some(Pad::Up),
                            Button::DPadDown => Some(Pad::Down),
                            Button::DPadLeft => Some(Pad::Left),
                            Button::DPadRight => Some(Pad::Right),
                            Button::South => Some(Pad::A),
                            Button::East => Some(Pad::B),
                            Button::West => Some(Pad::X),
                            Button::North => Some(Pad::Y),
                            Button::Start | Button::Mode => Some(Pad::Start),
                            Button::LeftTrigger => Some(Pad::LB),
                            Button::RightTrigger => Some(Pad::RB),
                            _ => None,
                        },
                        EventType::AxisChanged(axis, v, _) => {
                            let d = match axis {
                                Axis::LeftStickX if v > 0.6 => Some(Pad::Right),
                                Axis::LeftStickX if v < -0.6 => Some(Pad::Left),
                                Axis::LeftStickY if v > 0.6 => Some(Pad::Up),
                                Axis::LeftStickY if v < -0.6 => Some(Pad::Down),
                                Axis::LeftStickX | Axis::LeftStickY if v.abs() < 0.3 => {
                                    stick_dir = None;
                                    None
                                }
                                _ => None,
                            };
                            if d.is_some() && d != stick_dir {
                                stick_dir = d;
                                d
                            } else {
                                None
                            }
                        }
                        _ => None,
                    };
                    if let Some(p) = pad {
                        if tx.send(Msg::Pad(p)).is_err() {
                            return;
                        }
                        ctx.request_repaint();
                    }
                }
            }
        })
        .ok();
}
