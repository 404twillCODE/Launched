//! Game details: artwork banner, play controls, installs, metadata, tags, collections, launch options.

use super::common::*;
use crate::app::{Action, App, Dialog, Page};
use crate::icons::Icon;
use crate::theme::{self, p, with_alpha};
use crate::widgets as w;
use eframe::egui::{self, vec2, Color32, Ui};
use launched_core::db::ArtSlot;
use launched_core::model::*;
use launched_core::util::{human_bytes, human_duration};

pub fn ui(app: &mut App, ui: &mut Ui, id: i64) {
    let pal = p();
    let Some(g) = app.game(id).cloned() else {
        ui.add_space(40.0);
        ui.vertical_centered(|ui| {
            ui.label(
                egui::RichText::new("This game is no longer in the library")
                    .font(theme::heading(22.0)),
            );
            if w::accent_button(ui, "Back to library", Some(Icon::Back), true).clicked() {
                app.actions.push(Action::Goto(Page::Library));
            }
        });
        return;
    };
    let ctx = ui.ctx().clone();
    egui::ScrollArea::vertical()
        .id_salt(("details", id, app.page_t0.to_bits()))
        .drag_to_scroll(false)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Frame::new()
                .inner_margin(egui::Margin {
                    left: 28,
                    right: 28,
                    top: crate::chrome::TOP_PAD as i8,
                    bottom: 120,
                })
                .show(ui, |ui| {
                    if w::ghost_button(ui, "Back", Some(Icon::Back)).clicked() {
                        app.actions.push(Action::Back);
                    }
                    ui.add_space(8.0);
                    let rect = banner(app, ui, Some(&g), 300.0);
                    // overlay content on the banner
                    let inner = rect.shrink2(vec2(30.0, 26.0));
                    let mut c = ui.new_child(
                        egui::UiBuilder::new()
                            .max_rect(inner)
                            .layout(egui::Layout::top_down(egui::Align::Min)),
                    );
                    let cui = &mut c;
                    cui.add_space(inner.height() - 150.0);
                    match app.logo(&ctx, &g) {
                        Some(l) => {
                            let s = (320.0 / l.size.x).min(80.0 / l.size.y).min(1.3);
                            let (r, _) = cui.allocate_exact_size(l.size * s, egui::Sense::hover());
                            cui.painter().image(
                                l.id,
                                r,
                                egui::Rect::from_min_max(
                                    egui::pos2(0.0, 0.0),
                                    egui::pos2(1.0, 1.0),
                                ),
                                Color32::from_white_alpha((255.0 * l.fade) as u8),
                            );
                        }
                        None => {
                            cui.add(
                                egui::Label::new(
                                    egui::RichText::new(g.display_title())
                                        .font(theme::heading(36.0))
                                        .color(pal.text),
                                )
                                .truncate(),
                            );
                        }
                    }
                    cui.add_space(4.0);
                    cui.horizontal(|ui| {
                        let pl = g.primary_platform();
                        let (br, _) = ui.allocate_exact_size(
                            vec2(if pl == Platform::Gog { 32.0 } else { 26.0 }, 18.0),
                            egui::Sense::hover(),
                        );
                        w::platform_badge(ui.painter(), br, pl);
                        let mut meta: Vec<String> = Vec::new();
                        if let Some(d) = &g.developer {
                            meta.push(d.clone());
                        }
                        if let Some(r) = &g.release_date {
                            meta.push(r.clone());
                        }
                        if !g.genres.is_empty() {
                            meta.push(g.genres.join(", "));
                        }
                        if meta.is_empty() {
                            meta.push(pl.label().to_string());
                        }
                        ui.label(
                            egui::RichText::new(meta.join("   ·   "))
                                .size(13.5)
                                .color(pal.dim),
                        );
                        if let Some((label, c)) = state_text(app.run_state(g.id)) {
                            status_pill(ui, label, c);
                        }
                    });
                    cui.add_space(10.0);
                    cui.horizontal(|ui| {
                        play_controls(app, ui, &g, true);
                        if w::big_button(
                            ui,
                            if g.favorite { "Favorited" } else { "Favorite" },
                            Some(if g.favorite {
                                Icon::StarFilled
                            } else {
                                Icon::Star
                            }),
                            true,
                            false,
                            46.0,
                        )
                        .clicked()
                        {
                            app.actions.push(Action::ToggleFav(g.id));
                        }
                    });

                    ui.add_space(18.0);
                    let wide = ui.available_width() > 880.0;
                    let left_w = if wide {
                        ui.available_width() * 0.62
                    } else {
                        ui.available_width()
                    };
                    ui.horizontal_top(|ui| {
                        ui.vertical(|ui| {
                            ui.set_width(left_w - 12.0);
                            about_card(app, ui, &g);
                            ui.add_space(14.0);
                            installs_card(app, ui, &g);
                            if !wide {
                                ui.add_space(14.0);
                                side_cards(app, ui, &g);
                            }
                        });
                        if wide {
                            ui.add_space(14.0);
                            ui.vertical(|ui| {
                                ui.set_width(ui.available_width());
                                side_cards(app, ui, &g);
                            });
                        }
                    });
                });
        });
}

fn about_card(app: &mut App, ui: &mut Ui, g: &Game) {
    w::card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        w::section_title(ui, "About");
        match &g.description {
            Some(d) => {
                ui.label(egui::RichText::new(d).size(14.0).color(p().text));
                if let Some(src) = &g.metadata_source {
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new(format!("Details from {src}")).size(11.5).color(p().faint));
                }
            }
            None => {
                ui.label(w::dim("No description available. Launched never invents details; it only shows what a provider returned."));
                let online = app.settings.read().online_metadata;
                ui.add_space(6.0);
                if online {
                    if w::ghost_button(ui, "Look up details and artwork", Some(Icon::Refresh)).clicked() {
                        app.actions.push(Action::RefreshMeta(g.id));
                    }
                } else {
                    ui.label(w::dim("Online lookup is switched off in Settings."));
                }
            }
        }
        if let Some(pb) = &g.publisher {
            ui.add_space(6.0);
            ui.label(w::dim(format!("Publisher: {pb}")));
        }
    });
}

fn installs_card(app: &mut App, ui: &mut Ui, g: &Game) {
    let pal = p();
    w::card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        w::section_title(
            ui,
            if g.installs.len() > 1 {
                "Installs"
            } else {
                "Install"
            },
        );
        let many = g
            .installs
            .iter()
            .filter(|i| i.status == InstallStatus::Confirmed)
            .count()
            > 1;
        for inst in g
            .installs
            .iter()
            .filter(|i| i.status != InstallStatus::Rejected)
        {
            egui::Frame::new()
                .fill(pal.bg1)
                .corner_radius(egui::CornerRadius::same(8))
                .inner_margin(12)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let (br, _) = ui.allocate_exact_size(
                            vec2(
                                if inst.platform == Platform::Gog {
                                    32.0
                                } else {
                                    26.0
                                },
                                18.0,
                            ),
                            egui::Sense::hover(),
                        );
                        w::platform_badge(ui.painter(), br, inst.platform);
                        ui.label(egui::RichText::new(inst.platform.label()).strong());
                        if inst.is_default && many {
                            status_pill(ui, "Default", pal.accent);
                        }
                        if !inst.available {
                            let why = app
                                .db
                                .unavailable_reason(inst.id)
                                .ok()
                                .flatten()
                                .unwrap_or_else(|| "unavailable".into());
                            status_pill(ui, &format!("Unavailable ({why})"), pal.warn);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if many
                                && inst.available
                                && w::ghost_button(ui, "Play this one", Some(Icon::Play)).clicked()
                            {
                                app.actions.push(Action::PlayInstall(g.id, inst.id));
                            }
                            if many
                                && !inst.is_default
                                && w::ghost_button(ui, "Make default", Some(Icon::Check)).clicked()
                            {
                                app.actions.push(Action::SetDefaultInstall(g.id, inst.id));
                            }
                        });
                    });
                    if let Some(d) = &inst.install_dir {
                        ui.horizontal(|ui| {
                            ui.label(
                                egui::RichText::new(d.display().to_string())
                                    .size(12.5)
                                    .color(pal.dim),
                            );
                            if w::icon_button(ui, Icon::Folder, "Open install folder", false)
                                .clicked()
                            {
                                app.actions.push(Action::OpenFolder(d.clone()));
                            }
                        });
                    }
                    let mut facts = Vec::new();
                    if let Some(s) = inst.size_bytes {
                        facts.push(format!("{} on disk", human_bytes(s)));
                    }
                    if let Some(t) = inst.installed_at {
                        facts.push(format!("installed {}", fmt_date(t)));
                    }
                    facts.push(format!("found via {}", inst.source));
                    if inst.confidence < 1.0 {
                        facts.push(format!("{:.0}% confidence", inst.confidence * 100.0));
                    }
                    ui.label(
                        egui::RichText::new(facts.join("  ·  "))
                            .size(12.0)
                            .color(pal.faint),
                    );

                    // launch options
                    let mut entry = app.ui.args_edit.get(&inst.id).cloned().unwrap_or_else(|| {
                        (
                            inst.launch_args.clone(),
                            inst.working_dir
                                .as_ref()
                                .map(|p| p.display().to_string())
                                .unwrap_or_default(),
                        )
                    });
                    let orig = entry.clone();
                    let saved = std::cell::Cell::new(false);
                    ui.add_space(6.0);
                    ui.collapsing("Launch options", |ui| {
                        ui.label(w::dim(
                            "Arguments passed to the game, and an optional working directory.",
                        ));
                        ui.add(
                            egui::TextEdit::singleline(&mut entry.0)
                                .hint_text("e.g. -windowed -novid")
                                .desired_width(f32::INFINITY),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut entry.1)
                                .hint_text("Working directory (optional)")
                                .desired_width(f32::INFINITY),
                        );
                        let changed = entry.0 != inst.launch_args
                            || entry.1
                                != inst
                                    .working_dir
                                    .as_ref()
                                    .map(|p| p.display().to_string())
                                    .unwrap_or_default();
                        if w::accent_button(ui, "Save", Some(Icon::Check), changed).clicked() {
                            let wd = if entry.1.trim().is_empty() {
                                None
                            } else {
                                Some(std::path::PathBuf::from(entry.1.trim()))
                            };
                            app.actions.push(Action::SetLaunchOptions {
                                install: inst.id,
                                args: entry.0.clone(),
                                wd,
                            });
                            saved.set(true);
                            entry = (inst.launch_args.clone(), String::new());
                            app.ui.args_edit.remove(&inst.id);
                        }
                    });
                    if entry != orig && !saved.get() {
                        app.ui.args_edit.insert(inst.id, entry);
                    }
                    if inst.platform.has_launcher() {
                        ui.label(
                            egui::RichText::new(format!(
                                "Launched through {}. Its own sign-in and licensing apply.",
                                inst.platform.label()
                            ))
                            .size(11.5)
                            .color(pal.faint),
                        );
                    }
                });
            ui.add_space(8.0);
        }
    });
}

fn side_cards(app: &mut App, ui: &mut Ui, g: &Game) {
    let pal = p();
    w::card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        w::section_title(ui, "Playtime");
        ui.horizontal(|ui| {
            stat(
                ui,
                "Recorded by Launched",
                if g.local_playtime_secs > 0 {
                    human_duration(g.local_playtime_secs)
                } else {
                    "—".into()
                },
            );
        });
        ui.horizontal(|ui| {
            stat(
                ui,
                if g.launcher_playtime.len()>1 {"Highest launcher total"} else {"Imported from launcher"},
                if g.imported_playtime_secs > 0 {
                    human_duration(g.imported_playtime_secs)
                } else {
                    "—".into()
                },
            );
        });
        for source in &g.launcher_playtime {
            ui.horizontal(|ui| {
                ui.label(w::dim(source.platform.label()));
                ui.label(egui::RichText::new(human_duration(source.seconds)).strong().color(p().text));
            });
        }
        if g.launcher_playtime.len()>1 {
            ui.label(w::dim("Source totals may overlap across platforms; the overall imported figure uses the highest reported total."));
        }
        ui.label(
            egui::RichText::new(match g.last_played {
                Some(t) => format!("Last played {}", rel_time(t)),
                None => "Never played".into(),
            })
            .size(12.5)
            .color(pal.dim),
        );
    });
    ui.add_space(14.0);
    w::card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        w::section_title(ui, "Organise");
        ui.label(w::dim("Tags"));
        ui.horizontal_wrapped(|ui| {
            for t in &g.tags {
                let r = w::chip(ui, &format!("#{t}  ×"), false);
                if r.clicked() {
                    app.actions.push(Action::RemoveTag(g.id, t.clone()));
                }
            }
        });
        ui.horizontal(|ui| {
            let r = ui.add(
                egui::TextEdit::singleline(&mut app.ui.tag_input)
                    .hint_text("Add a tag")
                    .desired_width(150.0),
            );
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (w::ghost_button(ui, "Add", Some(Icon::Plus)).clicked() || enter)
                && !app.ui.tag_input.trim().is_empty()
            {
                app.actions
                    .push(Action::AddTag(g.id, app.ui.tag_input.trim().to_lowercase()));
                app.ui.tag_input.clear();
            }
        });
        ui.add_space(8.0);
        ui.label(w::dim("Collections"));
        let colls = app.collections.clone();
        if colls.is_empty() {
            ui.label(egui::RichText::new("None yet.").size(12.5).color(pal.faint));
        }
        ui.horizontal_wrapped(|ui| {
            for (cid, name) in &colls {
                let member = g.collections.contains(cid);
                if w::chip(ui, name, member).clicked() {
                    app.actions.push(Action::SetCollection(g.id, *cid, !member));
                }
            }
            if w::chip(ui, "+ New", false).clicked() {
                app.dialog = Dialog::NewCollection(String::new());
            }
        });
    });
    ui.add_space(14.0);
    w::card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        w::section_title(ui, "Customise");
        ui.horizontal_wrapped(|ui| {
            for (slot, label, has) in [
                (ArtSlot::Cover, "Cover", g.user_cover.is_some()),
                (
                    ArtSlot::Background,
                    "Background",
                    g.user_background.is_some(),
                ),
                (ArtSlot::Logo, "Logo", g.user_logo.is_some()),
            ] {
                if w::ghost_button(ui, &format!("Set {label}"), Some(Icon::Edit)).clicked() {
                    app.actions.push(Action::PickArt(g.id, slot));
                }
                if has
                    && w::icon_button(ui, Icon::Close, &format!("Remove custom {label}"), false)
                        .clicked()
                {
                    app.actions.push(Action::ResetArt(g.id, slot));
                }
            }
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if w::ghost_button(ui, "Rename", Some(Icon::Edit)).clicked() {
                app.dialog = Dialog::Rename(g.id, g.user_title.clone().unwrap_or_default());
            }
            if w::ghost_button(ui, "Desktop shortcut", Some(Icon::Plus)).clicked() {
                app.actions.push(Action::Shortcut(g.id));
            }
            if app.settings.read().online_metadata
                && w::ghost_button(ui, "Refresh details", Some(Icon::Refresh)).clicked()
            {
                app.actions.push(Action::RefreshMeta(g.id));
            }
        });
        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            if w::ghost_button(
                ui,
                if g.hidden { "Unhide" } else { "Hide" },
                Some(Icon::Eye),
            )
            .clicked()
            {
                app.actions.push(Action::SetHidden(g.id, !g.hidden));
            }
            if w::ghost_button(ui, "Remove from library", Some(Icon::Trash)).clicked() {
                app.dialog = Dialog::ConfirmRemove(g.id);
            }
        });
        ui.label(
            egui::RichText::new("Hiding and removing never touch game files.")
                .size(11.5)
                .color(with_alpha(pal.faint, 255)),
        );
    });
}

fn stat(ui: &mut Ui, label: &str, value: String) {
    ui.vertical(|ui| {
        ui.label(egui::RichText::new(label).size(11.5).color(p().faint));
        ui.label(
            egui::RichText::new(value)
                .font(theme::heading(20.0))
                .color(p().text),
        );
    });
    ui.add_space(20.0);
}
