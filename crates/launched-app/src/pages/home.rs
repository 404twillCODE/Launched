//! Home: a time-aware greeting, the latest game as a borderless hero, a stats row,
//! three flat "continue playing" cards and every other game underneath.

use super::common::*;
use crate::app::{Action, App, Page};
use crate::art::Art;
use crate::chrome::TOP_PAD;
use crate::icons::Icon;
use crate::theme::{self, p, with_alpha};
use crate::widgets as w;
use chrono::Timelike;
use eframe::egui::{
    self, epaint::TextShape, pos2, vec2, Align2, Color32, CornerRadius, FontId, Rect, Sense, Ui,
};
use launched_core::model::*;
use launched_core::process::RunState;
use launched_core::util::{human_bytes, human_duration};
use std::sync::Arc;

const SIDE: f32 = 64.0;
const SECTION_LABEL_H: f32 = 16.0;
const CONTINUE_GAP: f32 = 24.0;
const CONTINUE_CAPTION_H: f32 = 50.0;

fn featured(app: &App) -> Option<i64> {
    let games = &app.games;
    if let Some((id, _)) = app
        .running
        .iter()
        .find(|(_, s)| matches!(s, RunState::Running | RunState::Launching))
    {
        return Some(*id);
    }
    games
        .iter()
        .filter(|g| g.is_available() && !g.hidden && g.last_played.is_some())
        .max_by_key(|g| g.last_played)
        .or_else(|| {
            games
                .iter()
                .find(|g| g.is_available() && !g.hidden && g.favorite)
        })
        .or_else(|| games.iter().find(|g| g.is_available() && !g.hidden))
        .map(|g| g.id)
}

/// (kicker, headline, sub-line) for the hour of the day.
fn greeting_for(hour: u32, name: &str) -> (&'static str, String, &'static str) {
    match hour {
        0..=4 => (
            "Late night",
            format!("Still up, {name}?"),
            "The house is quiet. Pick up where you left off.",
        ),
        5..=7 => (
            "First light",
            format!("Early start, {name}."),
            "The world is asleep. Your save file is not.",
        ),
        8..=11 => (
            "Morning",
            format!("Good morning, {name}."),
            "Coffee first, then back into it.",
        ),
        12..=16 => (
            "Afternoon",
            format!("Afternoon, {name}."),
            "A good window for a long session.",
        ),
        17..=20 => (
            "Evening",
            format!("Evening, {name}."),
            "Golden hour. Time to disappear into a world.",
        ),
        _ => (
            "Night shift",
            format!("Night shift, {name}."),
            "The day is done. The game is not.",
        ),
    }
}

fn user_name(app: &App) -> String {
    let set = app.settings.read().display_name.trim().to_string();
    if !set.is_empty() {
        return set;
    }
    std::env::var("USERNAME")
        .ok()
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .map(|n| {
            let mut c = n.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => n,
            }
        })
        .unwrap_or_else(|| "there".to_string())
}

/// Wide letter-spacing for small uppercase labels.
fn spaced(s: &str) -> String {
    s.to_uppercase()
        .chars()
        .map(|c| {
            if c == ' ' {
                "  ".to_string()
            } else {
                format!("{c}\u{200A}\u{200A}")
            }
        })
        .collect()
}

fn block(ui: &mut Ui, h: f32) -> Rect {
    ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover())
        .0
}

fn ambient(app: &App, ctx: &egui::Context) -> bool {
    !theme::reduced() && ctx.input(|i| i.focused) && app.running.is_empty()
}

/// One letter of the headline: drops in from above, overshoots, settles.
fn drop_in(u: f32) -> (f32, f32, f32) {
    if u <= 0.0 {
        return (-0.9, -14.0, 0.0);
    }
    if u < 0.6 {
        let k = u / 0.6;
        let e = 1.0 - (1.0 - k) * (1.0 - k);
        (-0.9 * (1.0 - e) + 0.09 * e, -14.0 * (1.0 - e) + 3.0 * e, e)
    } else {
        let k = ((u - 0.6) / 0.4).min(1.0);
        let e = k * k * (3.0 - 2.0 * k);
        (0.09 * (1.0 - e), 3.0 * (1.0 - e), 1.0)
    }
}

fn headline(ui: &Ui, rect: Rect, text: &str, age: f32, col: Color32) {
    let painter = ui.painter();
    let measure = |size: f32| -> (Vec<Arc<egui::Galley>>, f32) {
        let gs: Vec<_> = text
            .chars()
            .map(|c| painter.layout_no_wrap(c.to_string(), theme::heading(size), col))
            .collect();
        let tw = gs.iter().map(|g| g.size().x).sum::<f32>();
        (gs, tw)
    };
    let (mut gs, mut tw) = measure(48.0);
    for size in [42.0, 36.0, 30.0] {
        if tw <= rect.width() {
            break;
        }
        (gs, tw) = measure(size);
    }
    let mut x = rect.center().x - tw / 2.0;
    let h = gs.first().map_or(0.0, |g| g.size().y);
    let y = rect.center().y - h / 2.0;
    for (i, g) in gs.into_iter().enumerate() {
        let wd = g.size().x;
        let delay = (0.012 * i as f32).min(0.24);
        let u = if theme::reduced() {
            1.0
        } else {
            ((age - delay) / 0.28).clamp(0.0, 1.0)
        };
        if u > 0.0 {
            let (dy, rot, a) = drop_in(u);
            let mut shape =
                TextShape::new(pos2(x, y + dy * h), g, col).with_angle(rot.to_radians());
            shape.opacity_factor = a;
            painter.add(shape);
        }
        x += wd;
    }
}

/// The artwork as one textured mesh: darkened for readable text, fading out towards the bottom
/// and the sides so it melts into the page instead of ending in an edge.
fn backdrop_shape(area: Rect, art: &Art) -> egui::Shape {
    let (cols, rows) = (24usize, 16usize);
    let img_aspect = art.size.x / art.size.y.max(1.0);
    let width = area
        .width()
        .min(area.height() * (img_aspect * 1.5).clamp(1.2, 2.3));
    let rect = Rect::from_center_size(area.center(), vec2(width, area.height()));
    let rect_aspect = rect.width() / rect.height().max(1.0);
    let uv = if img_aspect > rect_aspect {
        let w = rect_aspect / img_aspect;
        let x0 = (art.focus_x - w / 2.0).clamp(0.0, 1.0 - w);
        Rect::from_min_max(pos2(x0, 0.0), pos2(x0 + w, 1.0))
    } else {
        let h = img_aspect / rect_aspect;
        let y0 = (1.0 - h) * 0.20;
        Rect::from_min_max(pos2(0.0, y0), pos2(1.0, y0 + h))
    };
    let (opacity, brightness) = if p().dark { (1.0, 0.62) } else { (0.35, 1.0) };
    let smooth = |e0: f32, e1: f32, x: f32| {
        let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
        t * t * (3.0 - 2.0 * t)
    };
    let mut mesh = egui::Mesh::with_texture(art.id);
    for j in 0..=rows {
        let ty = j as f32 / rows as f32;
        for i in 0..=cols {
            let tx = i as f32 / cols as f32;
            let down = 1.0 - smooth(0.32, 1.0, ty);
            let side = smooth(0.0, 0.18, tx) * (1.0 - smooth(0.82, 1.0, tx));
            let a = down * side * art.fade * opacity;
            let c = Color32::from_rgba_premultiplied(
                (255.0 * a * brightness) as u8,
                (255.0 * a * brightness) as u8,
                (255.0 * a * brightness) as u8,
                (255.0 * a) as u8,
            );
            mesh.vertices.push(egui::epaint::Vertex {
                pos: pos2(
                    rect.left() + tx * rect.width(),
                    rect.top() + ty * rect.height(),
                ),
                uv: pos2(uv.left() + tx * uv.width(), uv.top() + ty * uv.height()),
                color: c,
            });
        }
    }
    let stride = (cols + 1) as u32;
    for j in 0..rows as u32 {
        for i in 0..cols as u32 {
            let a = j * stride + i;
            mesh.indices.extend_from_slice(&[
                a,
                a + 1,
                a + stride + 1,
                a,
                a + stride + 1,
                a + stride,
            ]);
        }
    }
    egui::Shape::mesh(mesh)
}

/// Title, details and controls for the featured game, over the page's backdrop artwork.
fn game_hero(app: &mut App, ui: &mut Ui, g: &Game, t: f32, amb: bool, room: f32) {
    let pal = p();
    let max_width = (ui.available_width() - SIDE * 2.0 - 64.0).clamp(280.0, 900.0);
    let mut size = egui::lerp(42.0..=52.0, room);
    let title = loop {
        let mut job = egui::text::LayoutJob::simple(
            g.display_title().to_string(),
            theme::heading(size),
            pal.text,
            max_width,
        );
        job.halign = egui::Align::Center;
        let galley = ui.painter().layout_job(job);
        if galley.size().y <= 112.0 || size <= 24.0 {
            break galley;
        }
        size -= 4.0;
    };
    let title_row = block(ui, title.size().y);
    let title_rect = Rect::from_center_size(title_row.center(), title.size());
    ui.painter().galley(
        pos2(title_row.center().x, title_rect.top()),
        title,
        pal.text,
    );
    let title_response = ui.interact(title_rect, egui::Id::new("hero_title"), Sense::click());
    if title_response.clicked() {
        app.actions.push(Action::Goto(Page::Details(g.id)));
    }
    title_response.on_hover_cursor(egui::CursorIcon::PointingHand);

    let mut meta = vec![g.primary_platform().label().to_string()];
    if let Some(lp) = g.last_played {
        meta.push(format!("played {}", rel_time(lp)));
    }
    if g.total_playtime() > 0 {
        meta.push(format!("{} total", human_duration(g.total_playtime())));
    }
    ui.add_space(egui::lerp(8.0..=18.0, room));
    let meta_row = block(ui, 20.0);
    ui.painter().text(
        meta_row.center(),
        Align2::CENTER_CENTER,
        meta.join("  ·  "),
        FontId::proportional(14.0),
        pal.text,
    );
    ui.add_space(egui::lerp(10.0..=16.0, room));
    let buttons = block(ui, 54.0);
    hero_buttons(app, ui, buttons, g, t, amb);
}

pub fn ui(app: &mut App, ui: &mut Ui) {
    let pal = p();
    let ctx = ui.ctx().clone();
    let games: Arc<Vec<Game>> = app.games.clone();
    let visible: Vec<&Game> = games
        .iter()
        .filter(|g| {
            !g.hidden
                && g.installs
                    .iter()
                    .any(|i| i.status == InstallStatus::Confirmed)
        })
        .collect();
    let name = user_name(app);
    let now_t = ctx.input(|i| i.time);
    let age = (now_t - app.page_t0).max(0.0) as f32;
    let amb = ambient(app, &ctx);

    egui::ScrollArea::vertical()
        .id_salt(("scroll", app.page_t0.to_bits()))
        .drag_to_scroll(false)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .auto_shrink([false, false])
        .show_viewport(ui, |ui, viewport| {
            let origin = ui.next_widget_position();
            let full_w = ui.available_width();
            let (_, head, sub) = greeting_for(chrono::Local::now().hour(), &name);

            if visible.is_empty() {
                ui.add_space(TOP_PAD + 10.0);
                egui::Frame::new()
                    .inner_margin(egui::Margin::symmetric(SIDE as i8, 0))
                    .show(ui, |ui| empty_state(app, ui));
                return;
            }

            let height = viewport.height();
            let room = ((height - 600.0) / 460.0).clamp(0.0, 1.0);
            // The hero uses explicit spacing so its anchors follow the viewport on resize.
            let item_gap = ui.spacing().item_spacing.y;
            ui.spacing_mut().item_spacing.y = 0.0;

            // The featured game's artwork sits behind the whole top of the page and fades away;
            // its mesh is filled in once the hero's height is known
            let backdrop = ui.painter().add(egui::Shape::Noop);
            ui.add_space(TOP_PAD + egui::lerp(6.0..=44.0, room));
            // headline
            let r = block(ui, egui::lerp(48.0..=56.0, room));
            let inner = Rect::from_center_size(r.center(), vec2(full_w - SIDE * 2.0, r.height()));
            headline(ui, inner, &head, age, pal.text);
            // sub-line
            let r = block(ui, egui::lerp(20.0..=24.0, room));
            let a = (((age - 0.12) / 0.24).clamp(0.0, 1.0) * 255.0) as u8;
            ui.painter().text(
                r.center() + vec2(0.0, (1.0 - a as f32 / 255.0) * 10.0),
                Align2::CENTER_CENTER,
                sub,
                FontId::proportional(15.0),
                with_alpha(pal.dim, if theme::reduced() { 255 } else { a }),
            );

            // ---- hero: plain title over the same game's real artwork.
            let fid = featured(app);
            let hero = fid
                .and_then(|id| games.iter().find(|g| g.id == id))
                .or_else(|| visible.first().copied());
            let Some(g) = hero else { return };
            ui.add_space(egui::lerp(16.0..=34.0, room));
            game_hero(app, ui, g, now_t as f32, amb, room);
            // ---- stats
            let stats_h = egui::lerp(66.0..=74.0, room);
            let stats_top = origin.y + (height - stats_h) / 2.0;
            ui.add_space((stats_top - ui.next_widget_position().y).max(18.0));
            let stats_rect = block(ui, stats_h);
            stats_row(ui, &visible, stats_rect, age);

            // ---- continue playing: three flat cards, never the hero itself
            let mut recent: Vec<&Game> = visible
                .iter()
                .copied()
                .filter(|x| x.id != g.id && x.last_played.is_some() && x.is_available())
                .collect();
            recent.sort_by_key(|x| std::cmp::Reverse(x.last_played));
            let cont = &recent[..recent.len().min(3)];
            let mut backdrop_bottom = ui.next_widget_position().y + 24.0;
            if !cont.is_empty() {
                let cw = ((full_w - SIDE * 2.0 - CONTINUE_GAP * 2.0) / 3.0)
                    .min(egui::lerp(178.0..=352.0, room));
                let card_size = vec2(cw, cw * 9.0 / 16.0);
                let label_gap = egui::lerp(12.0..=24.0, room);
                let bottom_pad = egui::lerp(22.0..=38.0, room);
                let shelf_h = SECTION_LABEL_H + label_gap + card_size.y + CONTINUE_CAPTION_H;
                let shelf_top = origin.y + height - bottom_pad - shelf_h;
                ui.add_space((shelf_top - ui.next_widget_position().y).max(22.0));
                section_label(ui, "Continue playing");
                ui.add_space(label_gap);
                backdrop_bottom = ui.next_widget_position().y;
                continue_row(app, ui, cont, card_size);
            }
            let backdrop_rect =
                Rect::from_min_max(origin, pos2(origin.x + full_w, backdrop_bottom));
            if ui.is_rect_visible(backdrop_rect) {
                if let Some(art) = app.background(&ctx, g).or_else(|| app.cover(&ctx, g)) {
                    ui.painter()
                        .set(backdrop, backdrop_shape(backdrop_rect, &art));
                }
            }
            // ---- everything else, most recently played first
            let mut rest: Vec<&Game> = visible
                .iter()
                .copied()
                .filter(|x| x.id != g.id && !cont.iter().any(|card| x.id == card.id))
                .collect();
            rest.sort_by_key(|x| std::cmp::Reverse((x.last_played.unwrap_or(0), x.added_at)));
            if !rest.is_empty() {
                // The shelf fills the first screen; leave a normal section gap before the grid.
                let below_fold = origin.y + height + 12.0;
                ui.add_space((below_fold - ui.next_widget_position().y).max(32.0));
                section_label(ui, "Recently played");
                ui.add_space(22.0);
                ui.spacing_mut().item_spacing.y = item_gap;
                let gap = 20.0;
                let avail = full_w - SIDE * 2.0;
                let target = 150.0 * app.settings.read().card_size.clamp(0.7, 1.5);
                let cols = (((avail + gap) / (target + gap)).floor() as usize).max(2);
                let cw = ((avail - gap * (cols as f32 - 1.0)) / cols as f32).max(110.0);
                // Reserve the same height for clipped rows without creating card widgets.
                let row_h = game_card_height(cw);
                for row in rest.chunks(cols) {
                    let bounds =
                        Rect::from_min_size(ui.next_widget_position(), vec2(full_w, row_h));
                    if !ui.is_rect_visible(bounds) {
                        ui.allocate_space(bounds.size());
                        ui.add_space(26.0);
                        continue;
                    }
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = vec2(gap, 0.0);
                        ui.add_space(SIDE - ui.spacing().item_spacing.x + 0.0);
                        for gm in row {
                            game_card(app, ui, gm, cw);
                        }
                    });
                    ui.add_space(26.0);
                }
            }
            ui.add_space(crate::chrome::DOCK_H);
        });
    if !theme::reduced() && age < 0.55 {
        ctx.request_repaint();
    }
}

fn section_label(ui: &mut Ui, text: &str) {
    let pal = p();
    let r = block(ui, SECTION_LABEL_H);
    ui.painter().text(
        r.center(),
        Align2::CENTER_CENTER,
        spaced(text),
        FontId::new(12.0, egui::FontFamily::Name("display".into())),
        pal.dim,
    );
}

fn stats_row(ui: &mut Ui, visible: &[&Game], r: Rect, age: f32) {
    let pal = p();
    let total_play: i64 = visible.iter().map(|g| g.total_playtime()).sum();
    let storage: u64 = visible.iter().map(|g| g.size_bytes()).sum();
    let mut plats: Vec<Platform> = visible
        .iter()
        .flat_map(|g| g.installs.iter().map(|i| i.platform))
        .collect();
    plats.sort();
    plats.dedup();
    let items = [
        (visible.len().to_string(), "Games installed"),
        (
            if total_play > 0 {
                human_duration(total_play)
            } else {
                "—".into()
            },
            "Total playtime",
        ),
        (plats.len().to_string(), "Platforms"),
        (
            if storage > 0 {
                human_bytes(storage)
            } else {
                "—".into()
            },
            "Storage used",
        ),
    ];
    let width = (r.width() - SIDE * 2.0).min(900.0);
    let col_w = width / items.len() as f32;
    let left = r.center().x - width / 2.0;
    for (i, (v, l)) in items.into_iter().enumerate() {
        let delay = 0.18 + 0.04 * i as f32;
        let a = if theme::reduced() {
            1.0
        } else {
            ((age - delay) / 0.24).clamp(0.0, 1.0)
        };
        let c = pos2(
            left + col_w * (i as f32 + 0.5),
            r.center().y + (1.0 - a) * 24.0,
        );
        ui.painter().text(
            c - vec2(0.0, 12.0),
            Align2::CENTER_CENTER,
            v,
            theme::heading(38.0),
            with_alpha(pal.text, (255.0 * a) as u8),
        );
        ui.painter().text(
            c + vec2(0.0, 26.0),
            Align2::CENTER_CENTER,
            l,
            FontId::proportional(13.0),
            with_alpha(pal.dim, (255.0 * a) as u8),
        );
        if i > 0 {
            let x = left + col_w * i as f32;
            ui.painter().vline(
                x,
                (r.top() + 6.0)..=(r.bottom() - 6.0),
                egui::Stroke::new(1.0, with_alpha(pal.line, (255.0 * a) as u8)),
            );
        }
    }
}

fn hero_buttons(app: &mut App, ui: &mut Ui, r: Rect, g: &Game, t: f32, amb: bool) {
    let pal = p();
    let ctx = ui.ctx().clone();
    let rs = app.run_state(g.id);
    let (pw, dw, gap, h) = (150.0, 122.0, 12.0, 54.0);
    let left = r.center().x - (pw + gap + dw) / 2.0;
    let play_r = Rect::from_min_size(pos2(left, r.top()), vec2(pw, h));
    let det_r = Rect::from_min_size(pos2(left + pw + gap, r.top()), vec2(dw, h));
    if rs == RunState::NotRunning && g.is_available() {
        let id = egui::Id::new("hero_play");
        let resp = ui.interact(play_r, id, Sense::click());
        let hv = theme::anim(&ctx, id.with("h"), resp.hovered(), 0.14);
        let pr = play_r.expand(4.0 * hv);
        let rad = pr.height() / 2.0;
        let painter = ui.painter();
        // pulsing ring
        if amb && resp.hovered() {
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
            let k = (t % 1.9) / 1.9;
            let ring = pr.expand2(vec2(0.14 * pr.width() * k, 0.25 * pr.height() * k));
            painter.rect_stroke(
                ring,
                CornerRadius::same(((ring.height() / 2.0) as u8).min(250)),
                egui::Stroke::new(2.0, with_alpha(pal.accent, (200.0 * (1.0 - k)) as u8)),
                egui::StrokeKind::Outside,
            );
        }
        painter.circle_filled(pr.left_center() + vec2(rad, 0.0), rad, pal.accent);
        painter.circle_filled(pr.right_center() - vec2(rad, 0.0), rad, pal.accent2);
        w::gradient(
            painter,
            Rect::from_min_max(pr.min + vec2(rad, 0.0), pr.max - vec2(rad, 0.0)),
            pal.accent,
            pal.accent2,
            pal.accent2,
            pal.accent,
        );
        crate::icons::paint(
            painter,
            Rect::from_center_size(pr.center() - vec2(28.0, 0.0), vec2(17.0, 17.0)),
            Icon::Play,
            pal.accent_text,
        );
        painter.text(
            pr.center() + vec2(8.0, 0.0),
            Align2::CENTER_CENTER,
            "Play",
            theme::heading(16.0),
            pal.accent_text,
        );
        if resp.clicked() {
            app.actions.push(Action::Play(g.id));
        }
        resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    } else {
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(play_r.expand2(vec2(40.0, 0.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        play_controls(app, &mut child, g, true);
    }
    let id = egui::Id::new("hero_details");
    let resp = ui.interact(det_r, id, Sense::click());
    let hv = theme::anim(&ctx, id.with("h"), resp.hovered(), 0.14);
    let dr = det_r.expand(3.0 * hv);
    ui.painter()
        .rect_filled(dr, CornerRadius::same(27), Color32::from_black_alpha(150));
    ui.painter().text(
        dr.center(),
        Align2::CENTER_CENTER,
        "Details",
        theme::heading(15.0),
        Color32::WHITE,
    );
    if resp.clicked() {
        app.actions.push(Action::Goto(Page::Details(g.id)));
    }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand);
}

fn continue_row(app: &mut App, ui: &mut Ui, cont: &[&Game], card_size: egui::Vec2) {
    let pal = p();
    let ctx = ui.ctx().clone();
    let cw = card_size.x;
    let ch = card_size.y;
    let total = cw * cont.len() as f32 + CONTINUE_GAP * (cont.len() as f32 - 1.0);
    let r = block(ui, ch + CONTINUE_CAPTION_H);
    let left = r.center().x - total / 2.0;
    for (i, g) in cont.iter().enumerate() {
        let x = left + (cw + CONTINUE_GAP) * i as f32;
        let card = Rect::from_min_size(pos2(x, r.top()), vec2(cw, r.height()));
        if !ui.is_rect_visible(card) {
            continue;
        }
        let id = egui::Id::new(("cont", g.id));
        let resp = ui.interact(card, id, Sense::click());
        let hv = theme::anim(&ctx, id.with("h"), ui.rect_contains_pointer(card), 0.16);
        let lift = 12.0 * hv;
        let art_r = Rect::from_min_size(card.min, vec2(cw, ch)).translate(vec2(0.0, -lift));
        let rr = CornerRadius::same(18);
        if hv > 0.01 {
            ui.painter().add(
                egui::epaint::Shadow {
                    offset: [0, 16],
                    blur: 28,
                    spread: 0,
                    color: Color32::from_black_alpha((110.0 * hv) as u8),
                }
                .as_shape(art_r, rr),
            );
        }
        match app.background(&ctx, g).or_else(|| app.cover(&ctx, g)) {
            Some(a) => w::image_cover(
                &ui.painter().with_clip_rect(art_r),
                art_r,
                &a,
                1.0,
                18,
                0.22,
            ),
            None => w::placeholder_cover(ui.painter(), art_r, g.display_title(), 18),
        }
        w::paint_text_fit(
            ui.painter(),
            Rect::from_min_size(pos2(x, card.top() + ch + 10.0 - lift), vec2(cw, 22.0)),
            g.display_title(),
            theme::heading(16.0),
            pal.text,
            Align2::LEFT_CENTER,
        );
        let sub = format!(
            "{}  ·  {}",
            g.primary_platform().label(),
            g.last_played.map(rel_time).unwrap_or_default()
        );
        w::paint_text_fit(
            ui.painter(),
            Rect::from_min_size(pos2(x, card.top() + ch + 32.0 - lift), vec2(cw, 18.0)),
            &sub,
            FontId::proportional(13.0),
            pal.dim,
            Align2::LEFT_CENTER,
        );
        // Play pill pops in top-right on hover
        let mut play_clicked = false;
        if hv > 0.02 && app.run_state(g.id) == RunState::NotRunning {
            let pc = pos2(art_r.right() - 14.0 - 38.0, art_r.top() + 14.0 + 17.0);
            let pr = Rect::from_center_size(pc, vec2(76.0 * hv, 34.0 * hv));
            let presp = ui.interact(pr, id.with("play"), Sense::click());
            ui.painter()
                .rect_filled(pr, CornerRadius::same(17), pal.accent);
            if hv > 0.7 {
                crate::icons::paint(
                    ui.painter(),
                    Rect::from_center_size(pr.center() - vec2(15.0, 0.0), vec2(12.0, 12.0)),
                    Icon::Play,
                    pal.accent_text,
                );
                ui.painter().text(
                    pr.center() + vec2(8.0, 0.0),
                    Align2::CENTER_CENTER,
                    "Play",
                    theme::heading(13.0),
                    pal.accent_text,
                );
            }
            play_clicked = presp.clicked();
        }
        if play_clicked {
            app.actions.push(Action::Play(g.id));
        } else if resp.clicked() {
            app.actions.push(Action::Goto(Page::Details(g.id)));
        }
        game_context_menu(app, &resp, g);
        resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    }
}

fn empty_state(app: &mut App, ui: &mut Ui) {
    let scanning = app
        .backend
        .quick_running
        .load(std::sync::atomic::Ordering::Relaxed);
    let pal = p();
    w::card_frame().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add_space(30.0);
        ui.vertical_centered(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(64.0, 64.0), Sense::hover());
            crate::app::paint_logo(ui.painter(), r, pal.accent);
            ui.add_space(10.0);
            if scanning {
                ui.label(egui::RichText::new("Looking for your games…").font(theme::heading(24.0)));
                ui.label(w::dim(if app.scan_step.is_empty() {
                    "Checking launchers and drives".to_string()
                } else {
                    format!("Checking {}", app.scan_step)
                }));
                ui.add_space(14.0);
                ui.set_max_width(360.0);
                w::progress_bar(ui, 0.0, 6.0, true);
            } else {
                ui.label(egui::RichText::new("Your library is empty").font(theme::heading(24.0)));
                ui.label(w::dim(
                    "Run a scan to find the games installed across your launchers and drives, or add one yourself.",
                ));
                ui.add_space(16.0);
                ui.horizontal(|ui| {
                    ui.add_space((ui.available_width() / 2.0 - 250.0).max(0.0));
                    if w::accent_button(ui, "Quick scan", Some(Icon::Discovery), true).clicked() {
                        app.actions.push(Action::QuickScan);
                    }
                    if w::ghost_button(ui, "Open Discovery", Some(Icon::Drive)).clicked() {
                        app.actions.push(Action::Goto(Page::Discovery));
                    }
                    if w::ghost_button(ui, "Add a game", Some(Icon::Plus)).clicked() {
                        app.dialog = crate::app::Dialog::AddGame {
                            title: String::new(),
                            exe: String::new(),
                            args: String::new(),
                        };
                    }
                });
            }
        });
        ui.add_space(30.0);
    });
    if scanning {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(100));
    }
}
