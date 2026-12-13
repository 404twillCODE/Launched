//! First-run setup: pick a look, then watch Launched go through the machine and find your games.

use crate::app::{paint_logo, Action, App, Page};
use crate::theme::{self, p};
use crate::widgets as w;
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, FontId, Rect, Sense, Stroke, StrokeKind, Ui,
    UiBuilder,
};
use launched_core::config::Theme;
use launched_core::util::DriveKind;
use std::path::PathBuf;

#[derive(Default)]
pub struct Setup {
    /// 0 = choose a look, 1 = finding games.
    pub step: u8,
    pub t0: f64,
    pub quick_started: bool,
    pub deep_started: bool,
}

pub fn finish(app: &mut App, ctx: &egui::Context, scan_now: bool) {
    app.ui.setup = None;
    {
        let mut s = app.settings.write();
        s.setup_done = true;
        s.first_run_done = true;
        s.save(&app.db);
    }
    if scan_now && app.settings.read().auto_scan_on_start {
        app.backend.quick_scan(true);
    }
    app.goto(Page::Home, ctx);
}

fn apply_now(app: &App, ctx: &egui::Context) {
    let s = app.settings.read().clone();
    theme::apply(ctx, theme::palette_for(&s), s.reduce_motion, s.ui_scale);
}

fn theme_card(ui: &mut Ui, app: &mut App, which: Theme, name: &str, sub: &str) {
    let ctx = ui.ctx().clone();
    let (accent, clarity, current) = {
        let s = app.settings.read();
        (s.accent, s.glass_clarity, s.theme)
    };
    let (rect, resp) = ui.allocate_exact_size(vec2(196.0, 150.0), Sense::click());
    let t = theme::anim(&ctx, resp.id.with("h"), resp.hovered(), 0.12);
    let sel = current == which;
    let pal = p();
    let mock = theme::palette(which, accent, clarity);
    let painter = ui.painter();
    // preview
    let pv = Rect::from_min_max(
        rect.min + vec2(0.0, 0.0),
        pos2(rect.right(), rect.top() + 104.0),
    );
    let r = CornerRadius::same(10);
    if which == Theme::Glass {
        // a bright backdrop, so the see-through window reads as glass
        w::gradient(
            painter,
            pv,
            Color32::from_rgb(0x5B, 0x4B, 0xD6),
            Color32::from_rgb(0x0A, 0x9F, 0xC9),
            Color32::from_rgb(0x2F, 0xC4, 0xB2),
            Color32::from_rgb(0xB5, 0x7B, 0xF2),
        );
    }
    painter.rect_filled(
        pv.shrink(if which == Theme::Glass { 10.0 } else { 0.0 }),
        r,
        mock.bg0,
    );
    let inner = pv.shrink(if which == Theme::Glass { 10.0 } else { 0.0 });
    for i in 0..4 {
        let c = Rect::from_min_size(
            pos2(inner.left() + 12.0 + i as f32 * 42.0, inner.top() + 14.0),
            vec2(34.0, 44.0),
        );
        painter.rect_filled(
            c,
            CornerRadius::same(4),
            w::hsl(190.0 + i as f32 * 50.0, 0.45, 0.42),
        );
    }
    let dock = Rect::from_center_size(
        pos2(inner.center().x, inner.bottom() - 17.0),
        vec2(112.0, 20.0),
    );
    painter.rect_filled(dock, CornerRadius::same(10), theme::solid(mock.bg2, 230));
    painter.circle_filled(pos2(dock.left() + 22.0, dock.center().y), 5.0, mock.text);
    painter.rect_filled(
        Rect::from_center_size(dock.center() + vec2(12.0, 0.0), vec2(26.0, 12.0)),
        CornerRadius::same(6),
        mock.accent,
    );
    painter.rect_stroke(
        pv,
        r,
        Stroke::new(
            if sel { 2.0 } else { 1.0 },
            if sel {
                pal.accent
            } else {
                theme::mix(pal.line, pal.dim, t)
            },
        ),
        StrokeKind::Inside,
    );
    painter.text(
        pos2(rect.left() + 4.0, rect.top() + 118.0),
        Align2::LEFT_CENTER,
        name,
        theme::heading(15.0),
        pal.text,
    );
    painter.text(
        pos2(rect.left() + 4.0, rect.top() + 138.0),
        Align2::LEFT_CENTER,
        sub,
        FontId::proportional(12.0),
        pal.faint,
    );
    if resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
    {
        app.settings.write().theme = which;
        apply_now(app, &ctx);
    }
}

pub fn ui(app: &mut App, ui: &mut Ui) {
    let pal = p();
    let ctx = ui.ctx().clone();
    let now = ctx.input(|i| i.time);
    let step = app.ui.setup.as_ref().map_or(0, |s| s.step);
    let full = ui.max_rect();
    let width = 640.0_f32.min(full.width() - 40.0);
    let top = ((full.height() - 560.0) * 0.4).max(76.0);
    let rect = Rect::from_min_size(
        pos2(full.center().x - width / 2.0, full.top() + top),
        vec2(width, full.height() - top),
    );
    ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
        ui.set_width(width);
        egui::ScrollArea::vertical()
            .id_salt(("scroll", app.page_t0.to_bits()))
            .drag_to_scroll(false)
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    let (lr, _) = ui.allocate_exact_size(vec2(52.0, 52.0), Sense::hover());
                    paint_logo(ui.painter(), lr, pal.accent);
                    ui.add_space(10.0);
                });
                if step == 0 {
                    choose_look(app, ui, &ctx);
                } else {
                    find_games(app, ui, &ctx, now);
                }
            });
    });
}

fn choose_look(app: &mut App, ui: &mut Ui, ctx: &egui::Context) {
    let pal = p();
    ui.vertical_centered(|ui| {
        ui.label(egui::RichText::new("Welcome to Launched").font(theme::heading(32.0)));
        ui.label(w::dim(
            "Pick a look. You can change it any time in Settings.",
        ));
    });
    ui.add_space(22.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        theme_card(ui, app, Theme::Dark, "Dark", "Calm and easy on the eyes");
        theme_card(ui, app, Theme::Light, "Light", "Bright and clean");
        theme_card(
            ui,
            app,
            Theme::Glass,
            "Glass",
            "See-through, your desktop behind",
        );
    });
    ui.add_space(14.0);
    if app.settings.read().theme == Theme::Glass {
        let mut pct = (app.settings.read().glass_clarity * 100.0).round();
        ui.horizontal(|ui| {
            ui.label(w::dim("Clarity"));
            ui.spacing_mut().slider_width = 260.0;
            if ui
                .add(egui::Slider::new(&mut pct, 0.0..=100.0).suffix("%"))
                .changed()
            {
                app.settings.write().glass_clarity = pct / 100.0;
                apply_now(app, ctx);
            }
        });
        ui.add_space(6.0);
    }
    ui.horizontal(|ui| {
        ui.label(w::dim("Accent"));
        let cur = app.settings.read().accent;
        for (i, (name, c)) in theme::ACCENTS.iter().enumerate() {
            let (r, resp) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::click());
            ui.painter().circle_filled(r.center(), 11.0, *c);
            if cur == i {
                ui.painter()
                    .circle_stroke(r.center(), 14.0, Stroke::new(2.0, pal.text));
            }
            if resp.on_hover_text(*name).clicked() {
                {
                    let mut st = app.settings.write();
                    st.accent = i;
                    st.accent_hex.clear();
                }
                apply_now(app, ctx);
            }
        }
    });
    ui.add_space(26.0);
    ui.horizontal(|ui| {
        if w::accent_button(ui, "Find my games", Some(crate::icons::Icon::Search), true).clicked() {
            if let Some(s) = app.ui.setup.as_mut() {
                s.step = 1;
                s.t0 = ctx.input(|i| i.time);
            }
            app.settings.read().save(&app.db);
        }
        if w::ghost_button(ui, "Skip setup", None).clicked() {
            finish(app, ctx, true);
        }
    });
}

fn find_games(app: &mut App, ui: &mut Ui, ctx: &egui::Context, now: f64) {
    let pal = p();
    // kick things off: launchers first, then a walk of every fixed drive
    let (quick_started, deep_started, t0) = app.ui.setup.as_ref().map_or((true, true, now), |s| {
        (s.quick_started, s.deep_started, s.t0)
    });
    if !quick_started {
        app.backend.quick_scan(true);
        if let Some(s) = app.ui.setup.as_mut() {
            s.quick_started = true;
        }
    }
    let quick_running = app
        .backend
        .quick_running
        .load(std::sync::atomic::Ordering::Relaxed);
    let launchers_done = quick_started && !quick_running && now - t0 > 1.2;
    if !deep_started && app.deep_running() {
        // a scan from Discovery is already walking the drives: adopt it rather than start another
        if let Some(s) = app.ui.setup.as_mut() {
            s.deep_started = true;
        }
    }
    if launchers_done && !deep_started && !app.deep_running() {
        let roots: Vec<PathBuf> = app
            .drives
            .iter()
            .filter(|d| d.kind == DriveKind::Fixed)
            .map(|d| d.root.clone())
            .collect();
        if !roots.is_empty() {
            app.actions.push(Action::DeepScan(roots));
        }
        if let Some(s) = app.ui.setup.as_mut() {
            s.deep_started = true;
        }
    }
    let deep = app.deep_running();
    let found = app.games.len();
    let shown =
        theme::anim_to(ctx, egui::Id::new("setup_count"), found as f32, 0.9).round() as usize;

    ui.vertical_centered(|ui| {
        let title = if launchers_done && !deep {
            "All done"
        } else {
            "Finding your games"
        };
        ui.label(egui::RichText::new(title).font(theme::heading(32.0)));
        ui.label(w::dim(if launchers_done && !deep {
            "Everything has been checked. Your library is ready."
        } else if launchers_done {
            "Launchers are checked. Launched is now walking your drives for anything else."
        } else {
            "Checking Steam, Epic, GOG, Xbox, Ubisoft and the rest."
        }));
    });
    ui.add_space(24.0);
    // big counter card
    w::card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.vertical_centered(|ui| {
            ui.add_space(8.0);
            ui.label(egui::RichText::new(shown.to_string()).font(theme::heading(64.0)));
            ui.label(w::dim(if found == 1 {
                "game found"
            } else {
                "games found"
            }));
            ui.add_space(12.0);
            let status = if deep {
                let d = app.backend.deep.lock();
                d.as_ref()
                    .map(|h| {
                        let dir = h.progress.current_dir.lock().clone();
                        let n = h
                            .progress
                            .dirs_scanned
                            .load(std::sync::atomic::Ordering::Relaxed);
                        let tail: String = dir
                            .chars()
                            .rev()
                            .take(56)
                            .collect::<String>()
                            .chars()
                            .rev()
                            .collect();
                        format!("Searching drives: {n} folders checked\n...{tail}")
                    })
                    .unwrap_or_default()
            } else if !app.scan_step.is_empty() {
                format!("Checking {}", app.scan_step)
            } else if launchers_done {
                "Finished".to_string()
            } else {
                "Starting".to_string()
            };
            // Always two fixed-height, single-line rows so long paths never reflow the card.
            let (l1, l2) = status.split_once('\n').unwrap_or((status.as_str(), ""));
            let wide = ui.available_width();
            for line in [l1, l2] {
                ui.add_sized(
                    [wide, 18.0],
                    egui::Label::new(egui::RichText::new(line).size(12.5).color(pal.faint))
                        .truncate(),
                );
            }
            ui.add_space(10.0);
            w::progress_bar(ui, 1.0, 6.0, !launchers_done || deep);
            ui.add_space(8.0);
        });
    });
    ui.add_space(14.0);
    // platforms as they turn up
    let mut counts: Vec<(&'static str, usize)> = Vec::new();
    for g in app.games.iter() {
        let l = g.primary_platform().label();
        match counts.iter_mut().find(|(n, _)| *n == l) {
            Some(c) => c.1 += 1,
            None => counts.push((l, 1)),
        }
    }
    counts.sort_by_key(|c| std::cmp::Reverse(c.1));
    ui.horizontal_wrapped(|ui| {
        for (name, n) in counts {
            super::common::status_pill(ui, &format!("{name}  {n}"), pal.dim);
        }
    });
    ui.add_space(20.0);
    ui.horizontal(|ui| {
        let label = if launchers_done && !deep {
            "Open my library"
        } else {
            "Continue now"
        };
        let ready = launchers_done || found > 0;
        if w::accent_button(ui, label, Some(crate::icons::Icon::Play), ready).clicked() {
            finish(app, ctx, false);
        }
        if deep {
            ui.label(w::dim("The drive search keeps going in the background."));
        }
    });
    ctx.request_repaint_after(std::time::Duration::from_millis(60));
}
