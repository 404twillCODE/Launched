//! Tauri wiring for the tray icon and the window's place (feature `tauri`).
//!
//! The app's `tauri` dependency needs the `tray-icon` feature for this to link. Everything is
//! generic over the runtime, so the app uses it with its default `Wry`.

use crate::tray::{self, Entry, RecentGame, TrayCommand};
use crate::window::{Observed, Placement, Rect};
use std::sync::Arc;
use tauri::menu::{IsMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, PhysicalPosition, PhysicalSize, Runtime, WebviewWindow};

/// The id of Launched's tray icon.
pub const TRAY_ID: &str = "launched-tray";

enum Built<R: Runtime> {
    Item(MenuItem<R>),
    Sub(Submenu<R>),
    Sep(PredefinedMenuItem<R>),
}

impl<R: Runtime> Built<R> {
    fn as_item(&self) -> &dyn IsMenuItem<R> {
        match self {
            Built::Item(i) => i,
            Built::Sub(s) => s,
            Built::Sep(s) => s,
        }
    }
}

fn build_entry<R: Runtime, M: Manager<R>>(m: &M, e: &Entry) -> tauri::Result<Built<R>> {
    Ok(match e {
        Entry::Item { id, label } => Built::Item(MenuItem::with_id(
            m,
            id.as_str(),
            label,
            true,
            None::<&str>,
        )?),
        Entry::Separator => Built::Sep(PredefinedMenuItem::separator(m)?),
        Entry::Submenu { label, items } => {
            let built = items
                .iter()
                .map(|i| build_entry(m, i))
                .collect::<tauri::Result<Vec<_>>>()?;
            let refs: Vec<&dyn IsMenuItem<R>> = built.iter().map(Built::as_item).collect();
            Built::Sub(Submenu::with_items(m, label, true, &refs)?)
        }
    })
}

/// The tray menu for these recent games.
pub fn build_menu<R: Runtime, M: Manager<R>>(
    m: &M,
    recent: &[RecentGame],
) -> tauri::Result<Menu<R>> {
    let built = tray::menu(recent)
        .iter()
        .map(|e| build_entry(m, e))
        .collect::<tauri::Result<Vec<_>>>()?;
    let refs: Vec<&dyn IsMenuItem<R>> = built.iter().map(Built::as_item).collect();
    Menu::with_items(m, &refs)
}

/// Adds the tray icon (the app's own window icon) with its menu. `on_command` gets every
/// choice from the menu, and [`TrayCommand::Open`] for a left click on the icon. Call from
/// `setup`; calling again replaces nothing and returns `Ok`.
pub fn install<R, F>(app: &AppHandle<R>, recent: &[RecentGame], on_command: F) -> tauri::Result<()>
where
    R: Runtime,
    F: Fn(&AppHandle<R>, TrayCommand) + Send + Sync + 'static,
{
    if app.tray_by_id(TRAY_ID).is_some() {
        return Ok(());
    }
    let on_command = Arc::new(on_command);
    let (on_menu, on_icon) = (Arc::clone(&on_command), on_command);
    let menu = build_menu(app, recent)?;
    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip(tray::TOOLTIP)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, event| {
            if let Some(cmd) = TrayCommand::parse(event.id().as_ref()) {
                on_menu(app, cmd);
            }
        })
        .on_tray_icon_event(move |icon, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                on_icon(icon.app_handle(), TrayCommand::Open);
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

/// Whether the tray icon is there (for [`crate::tray::on_close`]).
pub fn present<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.tray_by_id(TRAY_ID).is_some()
}

/// Rebuilds the "Play" submenu after games were played, added or removed.
pub fn set_recent<R: Runtime>(app: &AppHandle<R>, recent: &[RecentGame]) -> tauri::Result<()> {
    if let Some(icon) = app.tray_by_id(TRAY_ID) {
        icon.set_menu(Some(build_menu(app, recent)?))?;
    }
    Ok(())
}

/// Takes the tray icon away (for example when the app turns the tray off).
pub fn remove<R: Runtime>(app: &AppHandle<R>) {
    let _ = app.remove_tray_by_id(TRAY_ID);
}

/// Brings a window back from the tray, the taskbar or behind other windows.
pub fn show<R: Runtime>(window: &WebviewWindow<R>) {
    let _ = window.show();
    if window.is_minimized().unwrap_or(false) {
        let _ = window.unminimize();
    }
    let _ = window.set_focus();
}

/// The monitors' work areas, for [`crate::window::restore`].
pub fn work_areas<R: Runtime>(window: &WebviewWindow<R>) -> Vec<Rect> {
    window
        .available_monitors()
        .unwrap_or_default()
        .iter()
        .map(|m| {
            let a = m.work_area();
            Rect {
                x: a.position.x,
                y: a.position.y,
                width: a.size.width,
                height: a.size.height,
            }
        })
        .collect()
}

/// The window as it is now, for [`crate::window::Tracker::observe`].
pub fn observe<R: Runtime>(window: &WebviewWindow<R>) -> Option<Observed> {
    let pos = window.outer_position().ok()?;
    let size = window.inner_size().ok()?;
    Some(Observed {
        x: pos.x,
        y: pos.y,
        width: size.width,
        height: size.height,
        minimized: window.is_minimized().unwrap_or(false),
        maximized: window.is_maximized().unwrap_or(false),
        hidden: !window.is_visible().unwrap_or(true),
    })
}

/// Puts a (still hidden) window where it was, if that is still on a monitor. Returns whether
/// anything was applied.
pub fn apply<R: Runtime>(window: &WebviewWindow<R>, saved: &Placement, min: (u32, u32)) -> bool {
    let Some(p) = crate::window::restore(saved, &work_areas(window), min) else {
        return false;
    };
    // move first: landing on a monitor with another scale can change the size again
    let _ = window.set_position(PhysicalPosition::new(p.x, p.y));
    let _ = window.set_size(PhysicalSize::new(p.width, p.height));
    if p.maximized {
        let _ = window.maximize();
    }
    true
}
