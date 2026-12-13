//! Settings, backups, and library import/export.

use crate::app::{Action, App, Dialog};
use crate::backend::ToastKind;
use crate::icons::Icon;
use crate::theme::{self, p};
use crate::widgets as w;
use eframe::egui::{self, vec2, Ui};
use launched_core::config::{ScanSpeed, Theme};
use launched_core::model::*;
use launched_core::util::human_bytes;
use serde_json::json;

const TABS: [&str; 7] = [
    "Appearance",
    "General",
    "Scanning",
    "Artwork",
    "Launchers",
    "Data",
    "About",
];

pub fn ui(app: &mut App, ui: &mut Ui) {
    let pal = p();
    egui::Frame::new()
        .inner_margin(egui::Margin {
            left: 28,
            right: 28,
            top: crate::chrome::TOP_PAD as i8,
            bottom: 0,
        })
        .show(ui, |ui| {
            ui.add_space(8.0);
            ui.vertical_centered(|ui| {
                ui.label(
                    egui::RichText::new("Settings")
                        .font(theme::heading(30.0))
                        .color(pal.text),
                );
            });
            ui.add_space(12.0);
            // the tab row is centred using its own width from the previous frame
            let row_id = egui::Id::new("settings-tab-row-w");
            let row_w: f32 = ui.ctx().data(|d| d.get_temp(row_id)).unwrap_or(0.0);
            let lead = ((ui.available_width() - row_w) / 2.0).max(0.0);
            let r = ui.horizontal(|ui| {
                ui.add_space(lead);
                for (i, t) in TABS.iter().enumerate() {
                    if w::chip(ui, t, app.ui.settings_tab == i).clicked() {
                        app.ui.settings_tab = i;
                    }
                }
            });
            let measured = r.response.rect.width() - lead;
            if (measured - row_w).abs() > 0.5 {
                ui.ctx().data_mut(|d| d.insert_temp(row_id, measured));
                ui.ctx().request_repaint();
            }
            ui.add_space(10.0);
        });
    egui::ScrollArea::vertical()
        .id_salt(("scroll", app.page_t0.to_bits()))
        .drag_to_scroll(false)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let avail = ui.available_width();
            let col = 860.0_f32.min(avail - 56.0).max(300.0);
            let lead = ((avail - col) / 2.0).max(0.0);
            let gap = ui.spacing().item_spacing.x;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                ui.add_space(lead);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    ui.set_width(col);
                    egui::Frame::new()
                        .inner_margin(egui::Margin {
                            left: 0,
                            right: 0,
                            top: 0,
                            bottom: 112,
                        })
                        .show(ui, |ui| {
                            ui.set_width(col);
                            let before = app.settings.read().clone();
                            let tab = app.ui.settings_tab;
                            match tab {
                                0 => appearance(app, ui),
                                1 => general(app, ui),
                                2 => scanning(app, ui),
                                3 => artwork(app, ui),
                                4 => launchers(app, ui),
                                5 => data(app, ui),
                                _ => about(app, ui),
                            }
                            let after = app.settings.read().clone();
                            if serde_json::to_string(&before).ok()
                                != serde_json::to_string(&after).ok()
                            {
                                if before.start_with_windows != after.start_with_windows
                                    || before.start_minimized != after.start_minimized
                                {
                                    app.actions.push(Action::ApplyStartup);
                                }
                                let mut probe = before.clone();
                                probe.glass_clarity = after.glass_clarity;
                                probe.display_name = after.display_name.clone();
                                probe.accent_hex = after.accent_hex.clone();
                                if serde_json::to_string(&probe).ok()
                                    == serde_json::to_string(&after).ok()
                                {
                                    app.actions.push(Action::SaveLook);
                                } else {
                                    app.actions.push(Action::SaveSettings);
                                }
                            }
                            let _ = pal;
                        });
                });
            });
        });
}

fn group(ui: &mut Ui, title: &str, add: impl FnOnce(&mut Ui)) {
    w::card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        w::section_title(ui, title);
        add(ui);
    });
    ui.add_space(14.0);
}

fn appearance(app: &mut App, ui: &mut Ui) {
    let pal = p();
    let settings = app.settings.clone();
    group(ui, "Your name", |ui| {
        let mut s = settings.write();
        ui.label(w::dim(
            "Used in the Home greeting. Leave empty to use your Windows account name.",
        ));
        ui.add_space(4.0);
        w::text_field(ui, &mut s.display_name, "Your name", 260.0, None, false, 24);
    });
    group(ui, "Theme", |ui| {
        let mut s = settings.write();
        ui.horizontal(|ui| {
            if w::chip(ui, "Dark", s.theme == Theme::Dark).clicked() {
                s.theme = Theme::Dark;
            }
            if w::chip(ui, "Light", s.theme == Theme::Light).clicked() {
                s.theme = Theme::Light;
            }
            if w::chip(ui, "Glass", s.theme == Theme::Glass).clicked() {
                s.theme = Theme::Glass;
            }
        });
        if s.theme == Theme::Glass {
            ui.add_space(8.0);
            w::setting_row(
                ui,
                "Clarity",
                "How much of your desktop shows through. Text and cards keep enough tint to stay readable.",
                |ui| {
                    ui.spacing_mut().slider_width = 200.0;
                    let mut pct = (s.glass_clarity * 100.0).round();
                    if ui
                        .add(egui::Slider::new(&mut pct, 0.0..=100.0).suffix("%"))
                        .changed()
                    {
                        s.glass_clarity = pct / 100.0;
                    }
                },
            );
        }
        ui.add_space(8.0);
        ui.label(w::dim("Accent colour"));
        ui.horizontal(|ui| {
            for (i, (name, c)) in theme::ACCENTS.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(vec2(34.0, 34.0), egui::Sense::click());
                ui.painter().circle_filled(r.center(), 13.0, *c);
                if s.accent == i {
                    ui.painter()
                        .circle_stroke(r.center(), 16.5, egui::Stroke::new(2.0, pal.text));
                }
                if resp.on_hover_text(*name).clicked() {
                    s.accent = i;
                    s.accent_hex.clear();
                }
            }
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.label(w::dim("Custom colour"));
            let valid = s.accent_hex.is_empty() || theme::custom_accent(&s.accent_hex).is_some();
            let cur = theme::custom_accent(&s.accent_hex).unwrap_or(pal.accent);
            // full colour picker: hue bar, saturation / brightness square, hex entry
            let mut rgb = [cur.r(), cur.g(), cur.b()];
            if egui::color_picker::color_edit_button_srgb(ui, &mut rgb).changed() {
                s.accent_hex = format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]);
            }
            w::text_field(
                ui,
                &mut s.accent_hex,
                "#8754F5",
                120.0,
                Some(if valid { pal.text } else { pal.danger }),
                false,
                7,
            );
        });
    });
    group(ui, "Setup", |ui| {
        w::setting_row(
            ui,
            "Run setup again",
            "Re-open the welcome screen: choose a look and search your launchers and drives for games.",
            |ui| {
                if w::ghost_button(ui, "Run setup", None).clicked() {
                    app.ui.setup = Some(crate::pages::setup::Setup::default());
                }
            },
        );
    });
    group(ui, "Interface", |ui| {
        let mut s = settings.write();
        w::setting_row(ui, "Reduce motion", "Turns off page transitions, hover lifts, the startup animation and pulsing indicators.", |ui| {
            w::toggle(ui, &mut s.reduce_motion);
        });
        w::setting_row(
            ui,
            "Interface scale",
            "Makes everything larger or smaller. Useful on 4K and ultrawide displays.",
            |ui| {
                let mut v = s.ui_scale;
                if ui
                    .add(
                        egui::Slider::new(&mut v, 0.8..=1.6)
                            .step_by(0.05)
                            .fixed_decimals(2),
                    )
                    .drag_stopped()
                    || ui.input(|i| i.pointer.any_released()) && (v - s.ui_scale).abs() > 0.001
                {
                    s.ui_scale = v;
                }
            },
        );
        w::setting_row(ui, "Card size", "Poster size in the grid view.", |ui| {
            ui.add(
                egui::Slider::new(&mut s.card_size, 0.7..=1.5)
                    .step_by(0.05)
                    .fixed_decimals(2),
            );
        });
    });
}

fn general(app: &mut App, ui: &mut Ui) {
    let settings = app.settings.clone();
    group(ui, "Startup and window", |ui| {
        let mut s = settings.write();
        w::setting_row(
            ui,
            "Start with Windows",
            "Adds Launched to your Windows startup apps (current user only).",
            |ui| {
                w::toggle(ui, &mut s.start_with_windows);
            },
        );
        w::setting_row(
            ui,
            "Start minimised to tray",
            "Only applies when closing to the tray is on.",
            |ui| {
                w::toggle(ui, &mut s.start_minimized);
            },
        );
        w::setting_row(
            ui,
            "Close button hides to tray",
            "Keeps the library, watcher and playtime tracking running in the background.",
            |ui| {
                w::toggle(ui, &mut s.close_to_tray);
            },
        );
        w::setting_row(
            ui,
            "Close when you launch a game",
            "Closes to the tray as soon as you press Play. Playtime is still tracked.",
            |ui| {
                w::toggle(ui, &mut s.minimize_on_launch);
            },
        );
    });
    group(ui, "Updates", |ui| {
        {
            let mut s = settings.write();
            w::setting_row(ui, "Check for updates on startup", "Looks for new releases on GitHub when Launched opens. You choose when to download and restart to install.", |ui| {
                w::toggle(ui, &mut s.check_updates_on_start);
            });
        }
        ui.label(w::dim(format!(
            "Installed version: {}",
            env!("CARGO_PKG_VERSION")
        )));
        let busy =
            app.ui.update_checking || app.ui.update_downloading || app.ui.update_ready.is_some();
        if ui
            .add_enabled_ui(!busy, |ui| {
                w::ghost_button(ui, "Check now", Some(Icon::Refresh))
            })
            .inner
            .clicked()
        {
            app.actions.push(Action::CheckUpdates);
        }
        if let Some(m) = &app.ui.update_msg {
            ui.label(w::dim(m.clone()));
        }
        if let Some((received, total)) = app.ui.update_progress {
            ui.add(egui::ProgressBar::new(received as f32 / total.max(1) as f32).show_percentage());
        }
        if app.ui.update_ready.is_some() {
            if w::accent_button(ui, "Restart and install update", Some(Icon::Refresh), true)
                .clicked()
            {
                app.actions.push(Action::ApplyUpdate);
            }
        } else if let Some(release) = &app.ui.update_release {
            let label = format!("Download version {}", release.version);
            let page = release.page.clone();
            if ui
                .add_enabled_ui(!app.ui.update_downloading, |ui| {
                    w::accent_button(ui, &label, Some(Icon::Refresh), true)
                })
                .inner
                .clicked()
            {
                app.actions.push(Action::DownloadUpdate);
            }
            ui.hyperlink_to("Release notes", page);
        }
    });
}

fn scanning(app: &mut App, ui: &mut Ui) {
    let settings = app.settings.clone();
    group(ui, "Detection", |ui| {
        let mut s = settings.write();
        w::setting_row(
            ui,
            "Scan when Launched starts",
            "A quick scan runs a moment after launch.",
            |ui| {
                w::toggle(ui, &mut s.auto_scan_on_start);
            },
        );
        w::setting_row(ui, "Watch for changes", "Detects new installs and drives being plugged in or removed, with a low-impact file watcher.", |ui| {
            w::toggle(ui, &mut s.watch_filesystem);
        });
        w::setting_row(
            ui,
            "Pause scans while a game runs",
            "Keeps disk activity away from your game.",
            |ui| {
                w::toggle(ui, &mut s.pause_scans_while_playing);
            },
        );
        w::setting_row(
            ui,
            "Deep scan speed",
            "Lower speeds are gentler on spinning disks.",
            |ui| {
                for (sp, l) in [
                    (ScanSpeed::Low, "Gentle"),
                    (ScanSpeed::Normal, "Normal"),
                    (ScanSpeed::High, "Fast"),
                ] {
                    if w::chip(ui, l, s.scan_speed == sp).clicked() {
                        s.scan_speed = sp;
                    }
                }
            },
        );
    });
    group(ui, "Platforms", |ui| {
        let mut s = settings.write();
        ui.label(w::dim(
            "Turn off the launchers you do not use so they are skipped.",
        ));
        ui.horizontal_wrapped(|ui| {
            for pl in Platform::ALL {
                if pl == Platform::Standalone || pl == Platform::Manual {
                    continue;
                }
                let on = !s.disabled_platforms.iter().any(|d| d == pl.as_str());
                if w::chip(ui, pl.label(), on).clicked() {
                    if on {
                        s.disabled_platforms.push(pl.as_str().to_string());
                    } else {
                        s.disabled_platforms.retain(|d| d != pl.as_str());
                    }
                }
            }
        });
    });
    let _ = app;
}

fn artwork(app: &mut App, ui: &mut Ui) {
    let settings = app.settings.clone();
    group(ui, "Online lookup", |ui| {
        let mut s = settings.write();
        w::setting_row(ui, "Fetch artwork and details", "Uses Steam's public store data for matching titles. Titles are sent to Steam only; no account, device or personal information is.", |ui| {
            w::toggle(ui, &mut s.online_metadata);
        });
        ui.label(w::dim("SteamGridDB API key (optional, your own)"));
        ui.horizontal(|ui| {
            w::text_field(
                ui,
                &mut s.steamgriddb_key,
                "API key",
                340.0,
                None,
                !app.ui.key_visible,
                0,
            );
            if w::icon_button(ui, Icon::Eye, "Show or hide the key", app.ui.key_visible).clicked() {
                app.ui.key_visible = !app.ui.key_visible;
            }
        });
        ui.label(egui::RichText::new("Get a free key at steamgriddb.com/profile/preferences/api. It is stored only in your local database.").size(11.5).color(p().faint));
    });
    group(ui, "Cache", |ui| {
        let now = ui.input(|i| i.time);
        if app.ui.art_cache_bytes.is_none() || now - app.ui.last_art_size_check > 30.0 {
            app.ui.art_cache_bytes = Some(
                launched_core::util::dir_size(&app.paths.art, std::time::Duration::from_secs(2))
                    .unwrap_or(0),
            );
            app.ui.last_art_size_check = now;
        }
        ui.label(w::dim(format!("Downloaded artwork uses {}. Your own uploaded images are kept separately and are never cleared.", human_bytes(app.ui.art_cache_bytes.unwrap_or(0)))));
        ui.add_space(6.0);
        if w::ghost_button(ui, "Clear artwork cache", Some(Icon::Trash)).clicked() {
            app.actions.push(Action::ClearArtCache);
        }
        ui.add_space(8.0);
        ui.label(w::dim("Find original portrait art from Steam, Epic and Xbox, including higher-resolution replacements for old banner thumbnails."));
        if ui
            .add_enabled_ui(app.settings.read().online_metadata, |ui| {
                w::accent_button(
                    ui,
                    "Refresh original game covers",
                    Some(Icon::Refresh),
                    true,
                )
            })
            .inner
            .clicked()
        {
            app.actions.push(Action::RepairCovers);
        }
    });
}

fn launchers(app: &mut App, ui: &mut Ui) {
    group(ui, "Recorded launcher hours", |ui| {
        let settings = app.settings.clone();
        {
            let mut settings = settings.write();
            w::setting_row(
                ui,
                "Import hours when Launched opens",
                "Read historical playtime saved by supported launchers on this PC.",
                |ui| {
                    w::toggle(ui, &mut settings.import_launcher_playtime);
                },
            );
        }
        ui.label(w::dim("Sign in using the official launcher, open its library or game statistics, then sync here. Steam, Epic Preview, Xbox and GOG Galaxy history are read locally."));
        ui.add_space(10.0);
        for platform in [
            Platform::Steam,
            Platform::Epic,
            Platform::Xbox,
            Platform::Gog,
        ] {
            let count = app
                .games
                .iter()
                .filter(|g| g.launcher_playtime.iter().any(|p| p.platform == platform))
                .count();
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(platform.label())
                        .strong()
                        .color(p().text),
                );
                ui.label(w::dim(format!("{count} games with imported hours")));
                if w::ghost_button(ui, "Open launcher / sign in", Some(Icon::Play)).clicked() {
                    app.actions.push(Action::OpenLauncher(platform));
                }
            });
            ui.add_space(6.0);
        }
        ui.add_space(8.0);
        if ui
            .add_enabled_ui(!app.ui.playtime_busy, |ui| {
                w::accent_button(ui, "Sync recorded hours", Some(Icon::Refresh), true)
            })
            .inner
            .clicked()
        {
            app.actions.push(Action::SyncPlaytime);
        }
        if app.ui.playtime_busy {
            ui.spinner();
        }
        if let Some(message) = &app.ui.playtime_message {
            ui.label(w::dim(message));
        }
        ui.add_space(8.0);
        ui.label(w::dim("Missing or unsupported statistics remain unavailable, not zero. Each game's Details page lists its launcher totals separately."));
    });
    group(ui, "History from other launchers", |ui| {
        ui.label(w::dim("Import recorded totals from any supported launcher using JSON or CSV. Files need platform, title (or external_id), and seconds, minutes or hours. Re-importing updates totals instead of adding them again."));
        ui.label(
            egui::RichText::new("platform,title,hours\nepic,Example game,12.5")
                .monospace()
                .color(p().text),
        );
        if ui
            .add_enabled_ui(!app.ui.playtime_busy, |ui| {
                w::ghost_button(ui, "Import playtime file…", Some(Icon::Folder))
            })
            .inner
            .clicked()
        {
            app.actions.push(Action::ImportPlaytime);
        }
    });
}

fn data(app: &mut App, ui: &mut Ui) {
    let settings = app.settings.clone();
    group(ui, "Backups", |ui| {
        {
            let mut s = settings.write();
            w::setting_row(
                ui,
                "Automatic backups",
                "A daily snapshot of your library database.",
                |ui| {
                    w::toggle(ui, &mut s.auto_backup);
                },
            );
            w::setting_row(ui, "Backups to keep", "Older ones are removed.", |ui| {
                ui.add(egui::Slider::new(&mut s.backups_to_keep, 1..=30));
            });
        }
        ui.horizontal(|ui| {
            if w::accent_button(ui, "Back up now", Some(Icon::Check), true).clicked() {
                app.actions.push(Action::BackupNow);
            }
            if w::ghost_button(ui, "Open backup folder", Some(Icon::Folder)).clicked() {
                app.actions
                    .push(Action::OpenFolder(app.paths.backups.clone()));
            }
        });
        if app.ui.backups.is_empty() {
            let mut v: Vec<(String, std::path::PathBuf, u64)> =
                std::fs::read_dir(&app.paths.backups)
                    .map(|rd| {
                        rd.flatten()
                            .filter(|e| e.path().extension().is_some_and(|x| x == "db"))
                            .map(|e| {
                                (
                                    e.file_name().to_string_lossy().to_string(),
                                    e.path(),
                                    e.metadata().map(|m| m.len()).unwrap_or(0),
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_default();
            v.sort_by(|a, b| b.0.cmp(&a.0));
            app.ui.backups = v;
        }
        ui.add_space(6.0);
        for (name, path, size) in app.ui.backups.clone().into_iter().take(8) {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(&name).size(13.0));
                ui.label(w::dim(human_bytes(size)));
                if w::ghost_button(ui, "Restore", Some(Icon::Refresh)).clicked() {
                    app.dialog = Dialog::ConfirmRestore(path.clone());
                }
            });
        }
    });
    group(ui, "Import and export", |ui| {
        ui.label(w::dim("Export your favorites, hidden games, custom titles, tags, collections and settings as a JSON file. Importing matches games by title and platform and never deletes anything. The file contains no API keys."));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if w::ghost_button(ui, "Export library data", Some(Icon::Folder)).clicked() {
                app.actions.push(Action::ExportLibrary);
            }
            if w::ghost_button(ui, "Import library data", Some(Icon::Folder)).clicked() {
                app.actions.push(Action::ImportLibrary);
            }
        });
    });
    group(ui, "Storage", |ui| {
        ui.label(w::dim(format!("Data folder: {}", app.paths.root.display())));
        if w::ghost_button(ui, "Open data folder", Some(Icon::Folder)).clicked() {
            app.actions.push(Action::OpenFolder(app.paths.root.clone()));
        }
        ui.label(egui::RichText::new("Portable mode: create a file named portable.flag next to launched.exe and the data folder moves beside it.").size(11.5).color(p().faint));
    });
}

fn about(app: &mut App, ui: &mut Ui) {
    group(ui, "Launched", |ui| {
        ui.label(
            egui::RichText::new(format!("Version {}", env!("CARGO_PKG_VERSION")))
                .font(theme::heading(18.0)),
        );
        ui.label(w::dim(
            "A universal game launcher for Windows. MIT licensed.",
        ));
        ui.add_space(6.0);
        ui.label(w::dim("Launched never deletes or modifies game files, bypasses DRM, or launches games any way other than their own launcher or executable."));
        ui.add_space(6.0);
        if w::ghost_button(ui, "Open project page", Some(Icon::Chevron)).clicked() {
            let _ = launched_core::launch::shell_open(
                "https://github.com/404twillCODE/Launched",
                None,
                None,
            );
        }
    });
    group(ui, "Keyboard shortcuts", |ui| {
        for (k, d) in [
            ("Ctrl+K / Ctrl+F", "Search"),
            (
                "Ctrl+1 … 6",
                "Home, Library, Platforms, Discovery, Statistics, Settings",
            ),
            ("Ctrl+Shift+S", "Quick scan"),
            ("F10", "Big Picture mode"),
            ("F11", "Fullscreen"),
            ("Esc", "Clear search / go back"),
        ] {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(k).monospace().color(p().accent));
                ui.label(w::dim(d));
            });
        }
    });
    let _ = app;
}

// ------------------------------------------------------------ import / export

pub fn export_library(app: &mut App) {
    let Some(path) = rfd::FileDialog::new()
        .set_file_name("launched-library.json")
        .add_filter("JSON", &["json"])
        .save_file()
    else {
        return;
    };
    let colls: std::collections::HashMap<i64, String> = app.collections.iter().cloned().collect();
    let games: Vec<_> = app
        .games
        .iter()
        .map(|g| {
            json!({
                "title": g.title,
                "key": normalize_title(&g.title),
                "platforms": g.platforms().iter().map(|p| p.as_str()).collect::<Vec<_>>(),
                "user_title": g.user_title,
                "favorite": g.favorite,
                "hidden": g.hidden,
                "tags": g.tags,
                "collections": g.collections.iter().filter_map(|c| colls.get(c)).collect::<Vec<_>>(),
                "launcher_playtime": g.launcher_playtime,
            })
        })
        .collect();
    let mut settings = serde_json::to_value(&*app.settings.read()).unwrap_or_default();
    if let Some(o) = settings.as_object_mut() {
        o.remove("steamgriddb_key");
    }
    let doc = json!({ "format": "launched-library", "version": 1, "exported": now_ts(), "settings": settings, "games": games });
    match std::fs::write(
        &path,
        serde_json::to_string_pretty(&doc).unwrap_or_default(),
    ) {
        Ok(()) => app.toast(
            format!("Exported {} games.", app.games.len()),
            ToastKind::Success,
        ),
        Err(e) => app.toast(format!("Could not write the file: {e}"), ToastKind::Error),
    }
}

pub fn import_library(app: &mut App) {
    let Some(path) = rfd::FileDialog::new()
        .add_filter("JSON", &["json"])
        .pick_file()
    else {
        return;
    };
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) => return app.toast(format!("Could not read the file: {e}"), ToastKind::Error),
    };
    let Ok(doc) = serde_json::from_str::<serde_json::Value>(&text) else {
        return app.toast("That file is not valid JSON.", ToastKind::Error);
    };
    if !matches!(
        doc.get("format").and_then(|v| v.as_str()),
        Some("launched-library" | "stowaway-library")
    ) {
        return app.toast("That is not a Launched export.", ToastKind::Error);
    }
    let mut coll_ids: std::collections::HashMap<String, i64> = app
        .collections
        .iter()
        .map(|(i, n)| (n.clone(), *i))
        .collect();
    let by_key: std::collections::HashMap<String, i64> = app
        .games
        .iter()
        .map(|g| (normalize_title(&g.title), g.id))
        .collect();
    let mut matched = 0;
    for g in doc
        .get("games")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default()
    {
        let key = g.get("key").and_then(|v| v.as_str()).unwrap_or_default();
        let Some(&id) = by_key.get(key) else { continue };
        matched += 1;
        if let Some(sources) = g.get("launcher_playtime") {
            if let Ok(sources) = serde_json::from_value::<Vec<launched_core::model::LauncherPlaytime>>(
                sources.clone(),
            ) {
                for source in sources {
                    let _ = app.db.import_playtime(
                        id,
                        source.platform,
                        source.seconds,
                        source.observed_at,
                    );
                }
            }
        }
        if g.get("favorite").and_then(|v| v.as_bool()) == Some(true) {
            let _ = app.db.set_favorite(id, true);
        }
        if g.get("hidden").and_then(|v| v.as_bool()) == Some(true) {
            let _ = app.db.set_hidden(id, true);
        }
        if let Some(t) = g.get("user_title").and_then(|v| v.as_str()) {
            let _ = app.db.rename(id, Some(t));
        }
        for t in g
            .get("tags")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str())
        {
            let _ = app.db.add_tag(id, t);
        }
        for c in g
            .get("collections")
            .and_then(|v| v.as_array())
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str())
        {
            let cid = match coll_ids.get(c) {
                Some(i) => *i,
                None => match app.db.create_collection(c) {
                    Ok(i) => {
                        coll_ids.insert(c.to_string(), i);
                        i
                    }
                    Err(_) => continue,
                },
            };
            let _ = app.db.set_in_collection(cid, id, true);
        }
    }
    if let Some(s) = doc.get("settings") {
        if let Ok(mut imported) =
            serde_json::from_value::<launched_core::config::Settings>(s.clone())
        {
            let cur = app.settings.read().clone();
            imported.steamgriddb_key = cur.steamgriddb_key;
            // Emulator entries name programs to run; they are never taken from a file.
            imported.emulators = cur.emulators;
            imported.first_run_done = true;
            imported.setup_done = true;
            *app.settings.write() = imported;
            app.actions.push(Action::SaveSettings);
        }
    }
    app.reload();
    app.toast(
        format!("Imported data for {matched} games."),
        ToastKind::Success,
    );
}
