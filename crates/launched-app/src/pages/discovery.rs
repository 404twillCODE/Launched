//! Discovery: quick scan, deep scan with live progress, review queue, exclusions and history.

use super::common::*;
use crate::app::{Action, App, Dialog};
use crate::icons::Icon;
use crate::theme::{self, p};
use crate::widgets as w;
use eframe::egui::{self, vec2, Ui};
use launched_core::scan::ScanState;
use launched_core::util::{human_bytes, human_duration};
use std::path::PathBuf;
use std::sync::atomic::Ordering;

pub fn ui(app: &mut App, ui: &mut Ui) {
    let pal = p();
    egui::ScrollArea::vertical().id_salt(("scroll", app.page_t0.to_bits())).drag_to_scroll(false)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).auto_shrink([false, false]).show(ui, |ui| {
        egui::Frame::new().inner_margin(egui::Margin { left: 28, right: 28, top: crate::chrome::TOP_PAD as i8, bottom: 112 }).show(ui, |ui| {
            page_header(ui, "Discovery", "Find games across launchers, drives and folders. Scans only read; nothing is modified or deleted.");

            // ---- quick scan
            w::card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        w::section_title(ui, "Quick scan");
                        ui.label(w::dim("Reads launcher records, the registry, Start Menu shortcuts and your configured folders. Takes seconds."));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let running = app.backend.quick_running.load(Ordering::Relaxed);
                        if running {
                            ui.label(w::dim(if app.scan_step.is_empty() { "Scanning…".to_string() } else { format!("Scanning {}", app.scan_step) }));
                        } else if w::accent_button(ui, "Run quick scan", Some(Icon::Discovery), true).clicked() {
                            app.actions.push(Action::QuickScan);
                        }
                    });
                });
                if app.backend.quick_running.load(Ordering::Relaxed) {
                    ui.add_space(8.0);
                    w::progress_bar(ui, 0.0, 5.0, true);
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
                }
            });
            ui.add_space(14.0);

            // ---- review queue
            if !app.review.is_empty() {
                review_queue(app, ui);
                ui.add_space(14.0);
            }

            // ---- deep scan
            deep_card(app, ui);
            ui.add_space(14.0);

            // ---- folders & exclusions
            let now_f = ui.input(|i| i.time);
            let roots = app.cached("scan_roots", now_f, |db| db.scan_roots().unwrap_or_default());
            let excl = app.cached("exclusions", now_f, |db| db.exclusions().unwrap_or_default());
            ui.columns(2, |cols| {
                w::card_frame().show(&mut cols[0], |ui| {
                    ui.set_width(ui.available_width());
                    w::section_title(ui, "Watched folders");
                    ui.label(w::dim("Extra folders checked by every quick scan, for portable or standalone games."));
                    for r in &roots {
                        ui.horizontal(|ui| {
                            ui.label(r.display().to_string());
                            if w::icon_button(ui, Icon::Close, "Stop scanning this folder", false).clicked() {
                                app.actions.push(Action::RemoveScanRoot(r.clone()));
                            }
                        });
                    }
                    if w::ghost_button(ui, "Add folder", Some(Icon::Plus)).clicked() {
                        if let Some(f) = rfd::FileDialog::new().pick_folder() {
                            app.actions.push(Action::AddScanRoot(f));
                        }
                    }
                });
                w::card_frame().show(&mut cols[1], |ui| {
                    ui.set_width(ui.available_width());
                    w::section_title(ui, "Excluded folders");
                    ui.label(w::dim("Never scanned and never added to the library."));
                    for r in &excl {
                        ui.horizontal(|ui| {
                            ui.label(r.display().to_string());
                            if w::icon_button(ui, Icon::Close, "Remove exclusion", false).clicked() {
                                app.actions.push(Action::RemoveExclusion(r.clone()));
                            }
                        });
                    }
                    if w::ghost_button(ui, "Exclude folder", Some(Icon::Plus)).clicked() {
                        if let Some(f) = rfd::FileDialog::new().pick_folder() {
                            app.actions.push(Action::AddExclusion(f));
                        }
                    }
                });
            });
            ui.add_space(14.0);

            // ---- emulators
            w::card_frame().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        w::section_title(ui, "Emulator libraries");
                        ui.label(w::dim("Point Launched at a ROM folder and an emulator; each ROM becomes a launchable entry."));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if w::ghost_button(ui, "Add emulator", Some(Icon::Plus)).clicked() {
                            app.dialog = Dialog::AddEmulator(launched_core::config::EmulatorConfig { name: String::new(), exe: String::new(), rom_dir: String::new(), extensions: String::new(), args: "\"{rom}\"".into() });
                        }
                    });
                });
                let emus = app.settings.read().emulators.clone();
                for (i, e) in emus.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(&e.name).strong());
                        ui.label(w::dim(format!("{}  ·  {}", e.rom_dir, e.extensions)));
                        if w::icon_button(ui, Icon::Trash, "Remove this emulator", false).clicked() {
                            app.settings.write().emulators.remove(i);
                            app.actions.push(Action::SaveSettings);
                        }
                    });
                }
            });
            ui.add_space(14.0);

            // ---- history
            let hist = app.cached("scan_history", now_f, |db| db.scan_history(8).unwrap_or_default());
            if !hist.is_empty() {
                w::card_frame().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        w::section_title(ui, "Scan history");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if w::ghost_button(ui, "Clear", Some(Icon::Trash)).clicked() {
                                app.actions.push(Action::ClearHistory);
                            }
                        });
                    });
                    for h in hist {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(format!("{}  {}", fmt_date(h.started_at), if h.kind == "deep" { "Deep scan" } else { "Quick scan" })).size(13.0));
                            let dur = h.finished_at.map(|f| human_duration(f - h.started_at)).unwrap_or_else(|| "interrupted".into());
                            ui.label(egui::RichText::new(format!("{}  ·  {} found, {} new  ·  {}", h.status, h.found, h.new_found, dur)).size(12.5).color(pal.dim));
                        });
                    }
                });
            }
        });
    });
}

fn review_queue(app: &mut App, ui: &mut Ui) {
    let pal = p();
    let items = app.review.clone();
    w::card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            w::section_title(ui, &format!("Needs review ({})", items.len()));
        });
        ui.label(w::dim("These look like games but Launched is not sure. Confirm the ones you want in the library."));
        ui.add_space(6.0);
        for (gid, inst) in items.iter().take(40) {
            let title = app.game(*gid).map(|g| g.display_title().to_string()).unwrap_or_default();
            egui::Frame::new().fill(pal.bg1).corner_radius(egui::CornerRadius::same(8)).inner_margin(10).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new(title).strong());
                        let loc = inst.install_dir.as_ref().or(inst.exe.as_ref()).map(|p| p.display().to_string()).unwrap_or_default();
                        ui.label(egui::RichText::new(format!("{}  ·  {:.0}% confident  ·  {}", loc, inst.confidence * 100.0, inst.source)).size(12.0).color(pal.dim));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if w::accent_button(ui, "Add", Some(Icon::Check), true).clicked() {
                            app.actions.push(Action::ConfirmInstall(inst.id));
                        }
                        if w::ghost_button(ui, "Dismiss", Some(Icon::Close)).clicked() {
                            app.actions.push(Action::RejectInstall(inst.id));
                        }
                    });
                });
            });
            ui.add_space(4.0);
        }
        if items.len() > 40 {
            ui.label(w::dim(format!("…and {} more", items.len() - 40)));
        }
    });
}

fn deep_card(app: &mut App, ui: &mut Ui) {
    let pal = p();
    let handle = app.backend.deep.lock().clone();
    let running = handle
        .as_ref()
        .is_some_and(|h| !h.finished.load(Ordering::Relaxed));
    w::card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        w::section_title(ui, "Deep scan");
        ui.label(w::dim("Walks the drives and folders you choose looking for games that no launcher reports. It can take a while, runs in the background and can be paused or cancelled."));
        ui.add_space(8.0);
        if running {
            let h = handle.unwrap();
            let state = *h.progress.state.lock();
            let frac = h.progress.fraction();
            let dirs = h.progress.dirs_scanned.load(Ordering::Relaxed);
            let found = h.progress.found.load(Ordering::Relaxed);
            let hits = h.progress.cache_hits.load(Ordering::Relaxed);
            let el = h.progress.elapsed();
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(if state == ScanState::Paused { "Paused" } else { "Scanning" }).font(theme::heading(18.0)));
                ui.label(w::dim(h.progress.current_root.lock().clone()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if w::ghost_button(ui, "Cancel", Some(Icon::Stop)).clicked() {
                        h.ctl.cancel.store(true, Ordering::Relaxed);
                    }
                    if state == ScanState::Paused {
                        if w::accent_button(ui, "Resume", Some(Icon::Play), true).clicked() {
                            h.ctl.pause.store(false, Ordering::Relaxed);
                        }
                    } else if w::ghost_button(ui, "Pause", Some(Icon::Pause)).clicked() {
                        h.ctl.pause.store(true, Ordering::Relaxed);
                    }
                });
            });
            ui.add_space(6.0);
            w::progress_bar(ui, frac, 8.0, frac <= 0.0 && state == ScanState::Running);
            ui.add_space(6.0);
            let eta = h.progress.eta().map(|e| format!("about {} left", human_duration(e.as_secs() as i64))).unwrap_or_else(|| "estimating…".into());
            ui.label(egui::RichText::new(format!("{dirs} folders checked  ·  {found} candidates  ·  {hits} unchanged (cached)  ·  {} elapsed  ·  {eta}", human_duration(el.as_secs() as i64))).size(13.0).color(pal.dim));
            let cur = h.progress.current_dir.lock().clone();
            ui.label(egui::RichText::new(cur).size(11.5).color(pal.faint));
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        } else {
            ui.label(w::dim("Drives"));
            let drives = app.drives.clone();
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(10.0, 10.0);
                for d in &drives {
                    let sel = app.ui.selected_drives.contains(&d.letter);
                    let usable = matches!(d.kind, launched_core::util::DriveKind::Fixed | launched_core::util::DriveKind::Removable | launched_core::util::DriveKind::Network);
                    let label = format!("{}:  {}   {} free of {}", d.letter, if d.label.is_empty() { d.kind.label().to_string() } else { d.label.clone() }, human_bytes(d.free), human_bytes(d.total));
                    if ui.add_enabled(usable, egui::Button::new(egui::RichText::new(label).size(13.0)).selected(sel)).clicked() {
                        if sel {
                            app.ui.selected_drives.remove(&d.letter);
                        } else {
                            app.ui.selected_drives.insert(d.letter);
                        }
                    }
                }
            });
            if drives.is_empty() {
                ui.label(w::dim("No drives detected."));
            }
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let mut roots: Vec<PathBuf> = app.ui.selected_drives.iter().map(|c| PathBuf::from(format!("{c}:\\"))).collect();
                roots.sort();
                if w::accent_button(ui, "Scan selected drives", Some(Icon::Discovery), !roots.is_empty()).clicked() {
                    app.actions.push(Action::DeepScan(roots));
                }
                if w::ghost_button(ui, "Scan a folder…", Some(Icon::Folder)).clicked() {
                    if let Some(f) = rfd::FileDialog::new().pick_folder() {
                        app.actions.push(Action::DeepScan(vec![f]));
                    }
                }
                if w::ghost_button(ui, "Clear scan cache", Some(Icon::Trash)).on_hover_text("Forget which folders were already inspected").clicked() {
                    app.actions.push(Action::ClearScanCache);
                }
            });
        }
    });
}
