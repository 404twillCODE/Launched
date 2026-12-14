#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod art;
mod backend;
mod brand;
mod chrome;
mod icons;
mod pages;
mod theme;
mod tray;
mod updater;
mod widgets;
mod win;

use launched_core::db::Db;
use launched_core::paths::AppPaths;
use std::sync::Arc;

fn init_logging(paths: &AppPaths) -> Option<tracing_appender::non_blocking::WorkerGuard> {
    use tracing_subscriber::{fmt, prelude::*, EnvFilter};
    let _ = paths.ensure();
    let file_appender = tracing_appender::rolling::daily(&paths.logs, "launched.log");
    let (nb, guard) = tracing_appender::non_blocking(file_appender);
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,launched=debug"));
    let _ = tracing_subscriber::registry()
        .with(filter)
        .with(fmt::layer().with_writer(nb).with_ansi(false))
        .try_init();
    // prune logs older than 14 days
    if let Ok(rd) = std::fs::read_dir(&paths.logs) {
        for e in rd.flatten() {
            if let Ok(m) = e.metadata().and_then(|m| m.modified()) {
                if m.elapsed()
                    .map(|d| d.as_secs() > 14 * 86400)
                    .unwrap_or(false)
                {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    }
    Some(guard)
}

fn main() -> eframe::Result {
    // The updater is this same Rust executable, copied out of the way before
    // the app exits. It runs without opening the library database.
    let early_args: Vec<_> = std::env::args_os().collect();
    if early_args.get(1).is_some_and(|a| a == "--apply-update") {
        let result = early_args
            .get(2)
            .ok_or_else(|| "Missing update plan".to_string())
            .and_then(|p| {
                updater::apply_update(
                    std::path::Path::new(p),
                    !early_args.iter().any(|a| a == "--no-restart"),
                )
            });
        // a quiet install on close has nobody to show a dialog to
        if let (Err(e), false) = (result, early_args.iter().any(|a| a == "--no-restart")) {
            rfd::MessageDialog::new()
                .set_title("Launched update")
                .set_description(e)
                .set_level(rfd::MessageLevel::Error)
                .show();
        }
        return Ok(());
    }
    let paths = AppPaths::resolve();
    let _guard = init_logging(&paths);
    std::panic::set_hook(Box::new(|info| {
        tracing::error!("panic: {info}");
    }));
    let args: Vec<String> = std::env::args().skip(1).collect();

    let mut db = match Db::open(&paths.db) {
        Ok(d) => d,
        Err(e) => {
            tracing::error!("cannot open database: {e}");
            rfd::MessageDialog::new()
                .set_title("Launched")
                .set_description(format!("The library database could not be opened:\n{e}"))
                .set_level(rfd::MessageLevel::Error)
                .show();
            return Ok(());
        }
    };

    // one-time tidy-up of entries made by older, cruder drive-scan rules
    match db.repair_standalone() {
        Ok(0) => {}
        Ok(n) => tracing::info!("repaired {n} drive-scan entries"),
        Err(e) => tracing::warn!("library repair skipped: {e}"),
    }

    let _ = db.recheck_missing_art();

    // `--launch <id>`: used by desktop shortcuts. Launch and exit without opening a window.
    if let Some(pos) = args.iter().position(|a| a == "--launch") {
        if let Some(id) = args.get(pos + 1).and_then(|s| s.parse::<i64>().ok()) {
            let games = db.load_games().unwrap_or_default();
            let result = games
                .iter()
                .find(|g| g.id == id)
                .ok_or_else(|| "That game is no longer in the library.".to_string())
                .and_then(|g| {
                    let i = g
                        .default_install()
                        .ok_or("No launchable install for this game.")?;
                    launched_core::launch::launch(i).map(|_| ())
                });
            if let Err(e) = result {
                rfd::MessageDialog::new()
                    .set_title("Launched")
                    .set_description(e)
                    .set_level(rfd::MessageLevel::Error)
                    .show();
            } else if let Some(g) = games.iter().find(|g| g.id == id) {
                let _ = db.touch_last_played(g.id, launched_core::model::now_ts());
            }
            return Ok(());
        }
    }

    let minimized = args.iter().any(|a| a == "--minimized");
    let settings = launched_core::config::Settings::load(&db);
    let start_hidden = minimized && settings.close_to_tray;

    let icon = {
        let (rgba, w, h) = tray::icon_rgba();
        Arc::new(eframe::egui::IconData {
            rgba,
            width: w,
            height: h,
        })
    };
    let mut vp = eframe::egui::ViewportBuilder::default()
        .with_title(win::TITLE)
        .with_inner_size([1360.0, 860.0])
        .with_min_inner_size([940.0, 600.0])
        .with_decorations(false)
        .with_transparent(std::env::var_os("LAUNCHED_OPAQUE").is_none())
        .with_icon(icon)
        .with_visible(true);
    if let Some((x, y, w, h)) = saved_window(&settings) {
        vp = vp.with_position([x, y]).with_inner_size([w, h]);
    }
    if settings.win_maximized {
        vp = vp.with_maximized(true);
    }
    if let Ok(env) = std::env::var("LAUNCHED_WINDOW") {
        // dev/testing aid: "WxH"
        if let Some((w, h)) = env.split_once('x') {
            if let (Ok(w), Ok(h)) = (w.parse::<f32>(), h.parse::<f32>()) {
                vp = vp.with_inner_size([w, h]);
            }
        }
    }
    if let Ok(env) = std::env::var("LAUNCHED_WINDOW_POS") {
        // dev/testing aid: "X,Y" of the window's top-left on the virtual desktop
        if let Some((x, y)) = env.split_once(',') {
            if let (Ok(x), Ok(y)) = (x.trim().parse::<f32>(), y.trim().parse::<f32>()) {
                vp = vp.with_position([x, y]);
            }
        }
    }
    let options = eframe::NativeOptions {
        viewport: vp,
        renderer: eframe::Renderer::Glow,
        vsync: true,
        ..Default::default()
    };
    eframe::run_native(
        win::TITLE,
        options,
        Box::new(move |cc| Ok(Box::new(app::App::new(cc, paths, db, start_hidden)))),
    )
}

/// The window rect saved at last exit, if it still lands on a connected monitor.
fn saved_window(s: &launched_core::config::Settings) -> Option<(f32, f32, f32, f32)> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN,
        SM_YVIRTUALSCREEN,
    };
    let [x, y, w, h] = s.win_rect;
    if w < 940.0 || h < 600.0 {
        return None;
    }
    // The saved rect is in points; the desktop metrics are in pixels.
    let scale = unsafe { windows_sys::Win32::UI::HiDpi::GetDpiForSystem() } as f32 / 96.0;
    let scale = if scale >= 0.5 { scale } else { 1.0 };
    let (vx, vy, vw, vh) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN) as f32 / scale,
            GetSystemMetrics(SM_YVIRTUALSCREEN) as f32 / scale,
            GetSystemMetrics(SM_CXVIRTUALSCREEN) as f32 / scale,
            GetSystemMetrics(SM_CYVIRTUALSCREEN) as f32 / scale,
        )
    };
    let on_screen = x >= vx - 8.0 && y >= vy - 8.0 && x <= vx + vw - 200.0 && y <= vy + vh - 120.0;
    on_screen.then_some((x, y, w, h))
}
