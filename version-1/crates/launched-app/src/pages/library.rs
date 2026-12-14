//! Library: virtualised grid / list / compact views with search, filters and sorting.

use super::common::*;
use crate::app::{Action, App, Avail, Dialog, SortKey};
use crate::icons::Icon;
use crate::theme::{self, p};
use crate::widgets as w;
use eframe::egui::{self, vec2, Ui};
use launched_core::config::ViewMode;
use launched_core::model::*;

pub fn ui(app: &mut App, ui: &mut Ui) {
    let pal = p();
    let more_id = egui::Id::new("lib_more");
    egui::Frame::new()
        .inner_margin(egui::Margin {
            left: 28,
            right: 28,
            top: crate::chrome::TOP_PAD as i8,
            bottom: 0,
        })
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Library")
                        .font(theme::heading(28.0))
                        .color(pal.text),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if w::flat_accent_button(ui, "Add game", Some(Icon::Plus)).clicked() {
                        app.dialog = Dialog::AddGame {
                            title: String::new(),
                            exe: String::new(),
                            args: String::new(),
                        };
                    }
                });
            });
            ui.add_space(6.0);
            let mut more = ui
                .ctx()
                .data(|d| d.get_temp::<bool>(more_id))
                .unwrap_or(false);
            sort_row(app, ui, &mut more);
            ui.ctx().data_mut(|d| d.insert_temp(more_id, more));
            if more {
                ui.add_space(6.0);
                filter_bar(app, ui);
            }
            ui.add_space(6.0);
        });

    if app.view.is_empty() {
        egui::Frame::new().inner_margin(28).show(ui, |ui| {
            ui.add_space(40.0);
            ui.vertical_centered(|ui| {
                if app.games.is_empty() {
                    ui.label(egui::RichText::new("No games yet").font(theme::heading(22.0)));
                    ui.label(w::dim(
                        "Run a quick scan from Discovery to find what is installed.",
                    ));
                    ui.add_space(10.0);
                    if w::accent_button(ui, "Quick scan", Some(Icon::Discovery), true).clicked() {
                        app.actions.push(Action::QuickScan);
                    }
                } else {
                    ui.label(egui::RichText::new("Nothing matches").font(theme::heading(22.0)));
                    ui.label(w::dim("Try a different search or clear the filters."));
                    ui.add_space(10.0);
                    if w::ghost_button(ui, "Clear search and filters", Some(Icon::Close)).clicked()
                    {
                        app.q.clear();
                        app.filters = Default::default();
                        app.view_dirty = true;
                    }
                }
            });
        });
        return;
    }

    let mode = app.settings.read().view_mode;
    let games = app.games.clone();
    let view = app.view.clone();
    let pad = 40.0;
    match mode {
        ViewMode::Grid => {
            let gap = 20.0;
            let avail = ui.available_width() - pad * 2.0;
            let target = 150.0 * app.settings.read().card_size.clamp(0.7, 1.5);
            let cols = (((avail + gap) / (target + gap)).floor() as usize).max(2);
            let cw = (avail - gap * (cols as f32 - 1.0)) / cols as f32;
            let row_h = game_card_height(cw);
            let real_rows = view.len().div_ceil(cols);
            // one extra empty row so the last games can scroll clear of the floating dock
            let rows = real_rows + 1;
            // show_rows reads the row gap from this ui, so set it to the real gap first
            ui.spacing_mut().item_spacing.y = gap;
            egui::ScrollArea::vertical()
                .id_salt(("scroll", app.page_t0.to_bits()))
                .drag_to_scroll(false)
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .auto_shrink([false, false])
                .show_rows(ui, row_h, rows, |ui, range| {
                    ui.spacing_mut().item_spacing = vec2(gap, gap);
                    for r in range {
                        if r >= real_rows {
                            ui.add_space(crate::chrome::DOCK_H);
                            continue;
                        }
                        ui.horizontal(|ui| {
                            ui.add_space(pad);
                            ui.spacing_mut().item_spacing.x = gap;
                            for c in 0..cols {
                                if let Some(&gi) = view.get(r * cols + c) {
                                    game_card(app, ui, &games[gi], cw);
                                }
                            }
                        });
                        ui.add_space(0.0);
                    }
                });
        }
        ViewMode::List | ViewMode::Compact => {
            let compact = mode == ViewMode::Compact;
            let rh = if compact { 34.0 } else { 62.0 };
            ui.spacing_mut().item_spacing.y = 4.0;
            egui::ScrollArea::vertical()
                .id_salt(("scroll", app.page_t0.to_bits()))
                .drag_to_scroll(false)
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .auto_shrink([false, false])
                .show_rows(ui, rh, view.len() + 2, |ui, range| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    for i in range {
                        if i >= view.len() {
                            ui.add_space(rh);
                            continue;
                        }
                        ui.horizontal(|ui| {
                            ui.add_space(pad);
                            ui.vertical(|ui| {
                                ui.set_width(ui.available_width() - pad);
                                game_row(app, ui, &games[view[i]], compact, i % 2 == 1);
                            });
                        });
                    }
                });
        }
    }
}

/// Select a platform without changing the selected sort order.
fn platform_dropdown(app: &mut App, ui: &mut Ui) -> bool {
    let pal = p();
    let mut platforms: Vec<Platform> = app
        .games
        .iter()
        .flat_map(|g| {
            g.installs
                .iter()
                .filter(|i| i.status == InstallStatus::Confirmed)
                .map(|i| i.platform)
        })
        .collect();
    platforms.sort_by_key(|p| p.label());
    platforms.dedup();
    let previous = app.filters.platform;
    let mut selected = previous.filter(|p| platforms.contains(p));
    egui::ComboBox::from_id_salt("lib_platform")
        .selected_text(
            egui::RichText::new(selected.map_or("All platforms", Platform::label)).color(pal.text),
        )
        .width(130.0)
        .show_ui(ui, |ui| {
            ui.selectable_value(
                &mut selected,
                None,
                egui::RichText::new("All platforms").color(pal.text),
            );
            for platform in platforms {
                ui.selectable_value(
                    &mut selected,
                    Some(platform),
                    egui::RichText::new(platform.label()).color(pal.text),
                );
            }
        })
        .response
        .on_hover_text("Show games installed through one platform, or show all platforms.");
    app.filters.platform = selected;
    selected != previous
}

fn edit_platform_order(app: &mut App, ui: &mut Ui) -> bool {
    let mut order = app.settings.read().ordered_library_platforms();
    let mut move_to = None;
    let mut reset = false;
    ui.menu_button(
        egui::RichText::new("Platform order").color(p().text),
        |ui| {
            ui.set_min_width(278.0);
            egui::ScrollArea::vertical()
                .max_height(248.0)
                .show(ui, |ui| {
                    for (index, platform) in order.iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(w::dim(format!("{}.", index + 1)));
                            ui.add_sized(
                                [148.0, 20.0],
                                egui::Label::new(
                                    egui::RichText::new(platform.label()).color(p().text),
                                ),
                            );
                            if ui
                                .add_enabled(index > 0, egui::Button::new("↑"))
                                .on_hover_text(format!("Move {} up", platform.label()))
                                .clicked()
                            {
                                move_to = Some((index, index - 1));
                            }
                            if ui
                                .add_enabled(index + 1 < order.len(), egui::Button::new("↓"))
                                .on_hover_text(format!("Move {} down", platform.label()))
                                .clicked()
                            {
                                move_to = Some((index, index + 1));
                            }
                        });
                    }
                });
            ui.separator();
            reset = ui.button("Restore default order").clicked();
        },
    );
    if reset {
        order.clear();
    } else if let Some((from, to)) = move_to {
        order.swap(from, to);
    } else {
        return false;
    }
    let mut settings = app.settings.write();
    settings.library_platform_order = order;
    settings.save(&app.db);
    app.sort = SortKey::Platform;
    app.sort_desc = false;
    true
}

/// One look for every control in the toolbar: 28px tall, pill-shaped, same type size, so the
/// dropdowns and buttons match the chips beside them.
fn toolbar_style(ui: &mut Ui) {
    let pal = p();
    let st = ui.style_mut();
    st.spacing.interact_size.y = 28.0;
    st.spacing.button_padding = vec2(12.0, 4.0);
    st.override_font_id = Some(egui::FontId::proportional(13.0));
    let w = &mut st.visuals.widgets;
    for v in [&mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        v.corner_radius = egui::CornerRadius::same(14);
        v.expansion = 0.0;
    }
    w.inactive.weak_bg_fill = pal.bg2;
    w.inactive.bg_fill = pal.bg2;
}

fn sort_row(app: &mut App, ui: &mut Ui, more: &mut bool) {
    let mut dirty = false;
    ui.horizontal_wrapped(|ui| {
        toolbar_style(ui);
        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
        ui.label(w::dim("Sort by"));
        for (k, l) in [
            (SortKey::LastPlayed, "Recently played"),
            (SortKey::Playtime, "Most played"),
            (SortKey::Alpha, "A to Z"),
            (SortKey::Added, "Recently added"),
            (SortKey::Platform, "Platform"),
        ] {
            let response = w::chip(ui, l, app.sort == k);
            let response = if k == SortKey::Platform {
                response.on_hover_text(
                    "Use your platform order, then sort games A–Z within each platform.",
                )
            } else {
                response
            };
            if response.clicked() && app.sort != k {
                app.sort = k;
                app.sort_desc = false;
                dirty = true;
            }
        }
        ui.add_space(8.0);
        dirty |= platform_dropdown(app, ui);
        dirty |= edit_platform_order(app, ui);
        ui.add_space(8.0);
        ui.allocate_ui_with_layout(
            vec2(180.0, 24.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.label(w::dim("Card size"));
                let mut cs = app.settings.read().card_size;
                let r = ui.add_sized(
                    [90.0, 20.0],
                    egui::Slider::new(&mut cs, 0.7..=1.5).show_value(false),
                );
                if r.changed() {
                    app.settings.write().card_size = cs;
                }
                if r.drag_stopped() || (r.changed() && !r.dragged()) {
                    app.actions.push(Action::SaveLook);
                }
            },
        );
        ui.add_space(8.0);
        if w::chip(ui, if *more { "Less" } else { "More" }, *more).clicked() {
            *more = !*more;
        }
        if app.filters.active() && w::ghost_button(ui, "Reset", Some(Icon::Close)).clicked() {
            app.filters = Default::default();
            dirty = true;
        }
    });
    if dirty {
        app.view_dirty = true;
    }
}

fn filter_bar(app: &mut App, ui: &mut Ui) {
    let mut dirty = false;
    ui.horizontal_wrapped(|ui| {
        toolbar_style(ui);
        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
        let mut vm = app.settings.read().view_mode;
        for (m, ic, tip) in [
            (ViewMode::Grid, Icon::Grid, "Grid"),
            (ViewMode::List, Icon::List, "List"),
            (ViewMode::Compact, Icon::Compact, "Compact list"),
        ] {
            if w::icon_button(ui, ic, tip, vm == m).clicked() {
                vm = m;
                app.settings.write().view_mode = m;
                app.actions.push(Action::SaveLook);
            }
        }
        // genre
        let mut genres: Vec<String> = app.games.iter().flat_map(|g| g.genres.clone()).collect();
        genres.sort();
        genres.dedup();
        if !genres.is_empty() {
            egui::ComboBox::from_id_salt("genre")
                .selected_text(
                    app.filters
                        .genre
                        .clone()
                        .unwrap_or_else(|| "All genres".into()),
                )
                .width(130.0)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_label(app.filters.genre.is_none(), "All genres")
                        .clicked()
                    {
                        app.filters.genre = None;
                        dirty = true;
                    }
                    for ge in genres {
                        if ui
                            .selectable_label(app.filters.genre.as_deref() == Some(&ge), &ge)
                            .clicked()
                        {
                            app.filters.genre = Some(ge);
                            dirty = true;
                        }
                    }
                });
        }
        // availability
        egui::ComboBox::from_id_salt("avail")
            .selected_text(match app.filters.avail {
                Avail::All => "Any availability",
                Avail::Installed => "Installed",
                Avail::Unavailable => "Unavailable",
            })
            .width(130.0)
            .show_ui(ui, |ui| {
                for (a, l) in [
                    (Avail::All, "Any availability"),
                    (Avail::Installed, "Installed"),
                    (Avail::Unavailable, "Unavailable"),
                ] {
                    if ui.selectable_value(&mut app.filters.avail, a, l).changed() {
                        dirty = true;
                    }
                }
            });
        if w::chip(ui, "Favorites", app.filters.favorites).clicked() {
            app.filters.favorites = !app.filters.favorites;
            dirty = true;
        }
        if w::chip(ui, "Hidden", app.filters.show_hidden).clicked() {
            app.filters.show_hidden = !app.filters.show_hidden;
            dirty = true;
        }
        // collections
        let colls = app.collections.clone();
        for (cid, name) in &colls {
            let sel = app.filters.collection == Some(*cid);
            let r = w::chip(ui, name, sel);
            if r.clicked() {
                app.filters.collection = if sel { None } else { Some(*cid) };
                dirty = true;
            }
            r.context_menu(|ui| {
                if ui.button("Delete collection").clicked() {
                    app.actions.push(Action::DeleteCollection(*cid));
                    ui.close_menu();
                }
            });
        }
        if w::chip(ui, "+ Collection", false).clicked() {
            app.dialog = Dialog::NewCollection(String::new());
        }
        // tags
        let mut tags: Vec<String> = app.games.iter().flat_map(|g| g.tags.clone()).collect();
        tags.sort();
        tags.dedup();
        for t in tags.into_iter().take(12) {
            let sel = app.filters.tag.as_deref() == Some(&t);
            if w::chip(ui, &format!("#{t}"), sel).clicked() {
                app.filters.tag = if sel { None } else { Some(t) };
                dirty = true;
            }
        }
    });
    if dirty {
        app.view_dirty = true;
    }
}
