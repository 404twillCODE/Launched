//! System tray icon with quick-launch of recent games.

use crate::backend::{Msg, TrayCmd};
use crossbeam_channel::Sender;
use eframe::egui;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

pub struct TrayHandle {
    tray: TrayIcon,
    ids: Arc<Mutex<HashMap<String, TrayCmd>>>,
}

pub fn icon_rgba() -> (Vec<u8>, u32, u32) {
    // The same artwork as the executable icon, decoded from the embedded PNG.
    let img = image::load_from_memory(include_bytes!("../../../assets/logo.png")).map(|i| {
        i.resize(64, 64, image::imageops::FilterType::Lanczos3)
            .to_rgba8()
    });
    match img {
        Ok(i) => {
            let (w, h) = i.dimensions();
            (i.into_raw(), w, h)
        }
        Err(_) => ([0xF2, 0xA9, 0x3B, 0xFF].repeat(16 * 16), 16, 16),
    }
}

pub fn create(ctx: egui::Context, tx: Sender<Msg>) -> Option<TrayHandle> {
    let (rgba, w, h) = icon_rgba();
    let icon = Icon::from_rgba(rgba, w, h).ok()?;
    let ids: Arc<Mutex<HashMap<String, TrayCmd>>> = Arc::new(Mutex::new(HashMap::new()));
    let menu = build_menu(&[], &ids)?;
    let tray = TrayIconBuilder::new()
        .with_tooltip("Launched")
        .with_icon(icon)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()
        .ok()?;
    {
        let (tx, ctx, ids) = (tx.clone(), ctx.clone(), ids.clone());
        MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
            let cmd = ids.lock().get(&e.id.0).cloned();
            if let Some(cmd) = cmd {
                // Showing the window must happen here: a hidden window never runs its update loop, so
                // Quit and Quick scan also need it visible to be handled at all.
                if matches!(
                    cmd,
                    TrayCmd::Show | TrayCmd::Launch(_) | TrayCmd::Quit | TrayCmd::QuickScan
                ) {
                    crate::win::show_window();
                }
                if let TrayCmd::Launch(id) = cmd {
                    let _ = tx.send(Msg::Tray(TrayCmd::Launch(id)));
                    // launching from the tray does not need the window; the backend thread handles it
                } else {
                    let _ = tx.send(Msg::Tray(cmd));
                }
                ctx.request_repaint();
            }
        })));
    }
    {
        let (tx, ctx) = (tx, ctx);
        TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = e
            {
                crate::win::show_window();
                let _ = tx.send(Msg::Tray(TrayCmd::Show));
                ctx.request_repaint();
            }
        }));
    }
    Some(TrayHandle { tray, ids })
}

fn build_menu(
    recent: &[(i64, String)],
    ids: &Arc<Mutex<HashMap<String, TrayCmd>>>,
) -> Option<Menu> {
    let menu = Menu::new();
    let mut map = HashMap::new();
    let open = MenuItem::new("Open Launched", true, None);
    map.insert(open.id().0.clone(), TrayCmd::Show);
    menu.append(&open).ok()?;
    if !recent.is_empty() {
        let sub = Submenu::new("Play", true);
        for (id, title) in recent {
            let it = MenuItem::new(title, true, None);
            map.insert(it.id().0.clone(), TrayCmd::Launch(*id));
            sub.append(&it).ok()?;
        }
        menu.append(&sub).ok()?;
    }
    let scan = MenuItem::new("Quick scan", true, None);
    map.insert(scan.id().0.clone(), TrayCmd::QuickScan);
    menu.append(&scan).ok()?;
    menu.append(&PredefinedMenuItem::separator()).ok()?;
    let quit = MenuItem::new("Quit", true, None);
    map.insert(quit.id().0.clone(), TrayCmd::Quit);
    menu.append(&quit).ok()?;
    *ids.lock() = map;
    Some(menu)
}

impl TrayHandle {
    pub fn set_recent(&self, recent: Vec<(i64, String)>) {
        if let Some(m) = build_menu(&recent, &self.ids) {
            self.tray.set_menu(Some(Box::new(m)));
        }
    }
}
