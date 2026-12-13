//! Cards, rows, banners and formatting shared across pages.

use crate::app::{Action, App, Page};
use crate::icons::Icon;
use crate::theme::{self, p, with_alpha};
use crate::widgets as w;
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, FontId, Rect, Response, Sense, Stroke,
    StrokeKind, Ui,
};
use launched_core::model::*;
use launched_core::process::RunState;
use launched_core::util::{human_bytes, human_duration};

pub fn rel_time(ts: i64) -> String {
    let d = now_ts() - ts;
    if d < 60 {
        "just now".into()
    } else if d < 3600 {
        format!("{} min ago", d / 60)
    } else if d < 86400 {
        format!("{} h ago", d / 3600)
    } else if d < 86400 * 2 {
        "yesterday".into()
    } else if d < 86400 * 30 {
        format!("{} days ago", d / 86400)
    } else if d < 86400 * 365 {
        let m = d / (86400 * 30);
        format!("{m} month{} ago", if m == 1 { "" } else { "s" })
    } else {
        let y = d / (86400 * 365);
        format!("{y} year{} ago", if y == 1 { "" } else { "s" })
    }
}

pub fn fmt_date(ts: i64) -> String {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_opt(ts, 0)
        .single()
        .map(|d| d.format("%b %e, %Y").to_string())
        .unwrap_or_default()
}

pub fn playtime_label(g: &Game) -> String {
    if g.total_playtime() == 0 {
        "Not played".into()
    } else {
        human_duration(g.total_playtime())
    }
}

pub fn page_header(ui: &mut Ui, title: &str, sub: &str) {
    ui.add_space(8.0);
    ui.label(
        egui::RichText::new(title)
            .font(theme::heading(30.0))
            .color(p().text),
    );
    if !sub.is_empty() {
        ui.label(egui::RichText::new(sub).size(14.0).color(p().dim));
    }
    ui.add_space(12.0);
}

pub fn status_pill(ui: &mut Ui, text: &str, color: Color32) {
    let font = FontId::proportional(12.0);
    let tw = ui
        .painter()
        .layout_no_wrap(text.to_string(), font.clone(), color)
        .size()
        .x;
    let (r, _) = ui.allocate_exact_size(vec2(tw + 28.0, 22.0), Sense::hover());
    ui.painter()
        .rect_filled(r, CornerRadius::same(11), with_alpha(color, 30));
    ui.painter()
        .circle_filled(pos2(r.left() + 11.0, r.center().y), 3.5, color);
    ui.painter().text(
        pos2(r.left() + 21.0, r.center().y),
        Align2::LEFT_CENTER,
        text,
        font,
        color,
    );
}

pub fn state_text(rs: RunState) -> Option<(&'static str, Color32)> {
    match rs {
        RunState::NotRunning => None,
        RunState::Launching => Some(("Launching", p().warn)),
        RunState::Running => Some(("Playing", p().ok)),
        RunState::Closing => Some(("Closing", p().warn)),
    }
}

pub fn game_card_height(width: f32) -> f32 {
    width * 1.5 + 50.0
}

/// A poster card. Returns the card response; pushes actions for play/favourite/menu items.
pub fn game_card(app: &mut App, ui: &mut Ui, g: &Game, width: f32) -> Response {
    let pal = p();
    let ctx = ui.ctx().clone();
    let cover_h = width * 1.5;
    let total = vec2(width, game_card_height(width));
    let (rect, resp) = ui.allocate_exact_size(total, Sense::click());
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let hover_t = theme::anim(
        &ctx,
        resp.id.with("h"),
        ui.rect_contains_pointer(rect),
        0.16,
    );
    // the whole card rises on hover (no tilt, no growth)
    let lift = hover_t * 10.0;
    let cover_rect =
        Rect::from_min_size(rect.min, vec2(width, cover_h)).translate(vec2(0.0, -lift));
    let rs = app.run_state(g.id);
    let available = g.is_available();
    let r = CornerRadius::same(8);
    let painter = ui.painter();
    if hover_t > 0.01 {
        painter.add(
            egui::epaint::Shadow {
                offset: [0, 10],
                blur: 22,
                spread: 0,
                color: Color32::from_black_alpha((120.0 * hover_t) as u8),
            }
            .as_shape(cover_rect, r),
        );
    }
    let art = app.thumb(&ctx, g);
    let painter = ui.painter();
    match &art {
        Some(a) => {
            w::image_poster(painter, cover_rect, a, 8);
        }
        None => {
            w::placeholder_cover(painter, cover_rect, g.display_title(), 8);
        }
    }
    let painter = ui.painter();
    painter.rect_stroke(
        cover_rect,
        r,
        Stroke::new(
            1.0,
            theme::mix(with_alpha(pal.line, 160), pal.accent, hover_t),
        ),
        StrokeKind::Inside,
    );
    if !available {
        painter.rect_filled(cover_rect, r, Color32::from_black_alpha(165));
        w::paint_text_fit(
            painter,
            Rect::from_center_size(
                cover_rect.center() + vec2(0.0, 12.0),
                vec2(width - 12.0, 18.0),
            ),
            "Unavailable",
            FontId::proportional(13.0),
            pal.dim,
            Align2::CENTER_CENTER,
        );
        crate::icons::paint(
            painter,
            Rect::from_center_size(cover_rect.center() - vec2(0.0, 10.0), vec2(22.0, 22.0)),
            Icon::Drive,
            pal.dim,
        );
    }
    // gradient for readability of overlays
    if hover_t > 0.01 && available {
        w::gradient(
            painter,
            Rect::from_min_max(
                pos2(cover_rect.left(), cover_rect.bottom() - 90.0),
                cover_rect.right_bottom(),
            ),
            Color32::TRANSPARENT,
            Color32::TRANSPARENT,
            Color32::from_black_alpha((190.0 * hover_t) as u8),
            Color32::from_black_alpha((190.0 * hover_t) as u8),
        );
    }
    // platform badge (top-left)
    let pl = g.primary_platform();
    let badge = Rect::from_min_size(
        cover_rect.min + vec2(7.0, 7.0),
        vec2(if pl == Platform::Gog { 30.0 } else { 24.0 }, 17.0),
    );
    w::platform_badge(painter, badge, pl);
    if g.installs
        .iter()
        .filter(|i| i.status == InstallStatus::Confirmed)
        .count()
        > 1
    {
        w::pill(
            painter,
            pos2(badge.right() + 4.0, badge.center().y),
            "+",
            with_alpha(Color32::BLACK, 170),
            pal.text,
        );
    }
    // running chip
    if let Some((label, c)) = state_text(rs) {
        let pulse = if theme::reduced() {
            1.0
        } else {
            0.6 + 0.4 * ((ctx.input(|i| i.time) * 3.0).sin() as f32 * 0.5 + 0.5)
        };
        let chip = Rect::from_min_size(
            pos2(cover_rect.left() + 7.0, cover_rect.bottom() - 27.0),
            vec2(74.0, 20.0),
        );
        painter.rect_filled(
            chip,
            CornerRadius::same(10),
            with_alpha(Color32::BLACK, 200),
        );
        painter.circle_filled(
            pos2(chip.left() + 10.0, chip.center().y),
            3.5,
            with_alpha(c, (255.0 * pulse) as u8),
        );
        painter.text(
            pos2(chip.left() + 19.0, chip.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(11.5),
            pal.text,
        );
        if ctx.input(|i| i.focused) {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
    }
    // title + meta under the cover
    let title_rect = Rect::from_min_size(
        pos2(rect.left() + 2.0, rect.top() + cover_h + 9.0 - lift),
        vec2(width - 4.0, 18.0),
    );
    w::paint_text_fit(
        painter,
        title_rect,
        g.display_title(),
        FontId::new(14.0, FontFamily::Name("display".into())),
        pal.text,
        Align2::LEFT_CENTER,
    );
    let sub = if g.total_playtime() > 0 {
        format!("{} · {}", pl.label(), human_duration(g.total_playtime()))
    } else {
        pl.label().to_string()
    };
    w::paint_text_fit(
        painter,
        Rect::from_min_size(
            pos2(rect.left() + 2.0, rect.top() + cover_h + 28.0 - lift),
            vec2(width - 4.0, 16.0),
        ),
        &sub,
        FontId::proportional(12.0),
        pal.faint,
        Align2::LEFT_CENTER,
    );

    // hover controls (created after the card so they win hit-testing)
    let mut play_clicked = false;
    let mut fav_clicked = false;
    if available || g.favorite {
        let fav_r = Rect::from_center_size(
            pos2(cover_rect.right() - 19.0, cover_rect.top() + 19.0),
            vec2(28.0, 28.0),
        );
        let show_fav = g.favorite || hover_t > 0.05;
        if show_fav {
            let fr = ui.interact(fav_r, resp.id.with("fav"), Sense::click());
            let c = if g.favorite { pal.accent } else { pal.text };
            let a = if g.favorite {
                255
            } else {
                (255.0 * hover_t) as u8
            };
            ui.painter().circle_filled(
                fav_r.center(),
                12.0,
                with_alpha(
                    Color32::BLACK,
                    (150.0 * hover_t.max(if g.favorite { 0.6 } else { 0.0 })) as u8,
                ),
            );
            crate::icons::paint(
                ui.painter(),
                fav_r.shrink(7.0),
                if g.favorite {
                    Icon::StarFilled
                } else {
                    Icon::Star
                },
                with_alpha(c, a),
            );
            fav_clicked = fr.clicked();
            fr.on_hover_text(if g.favorite {
                "Remove from favorites"
            } else {
                "Add to favorites"
            });
        }
    }
    if available && hover_t > 0.02 && rs == RunState::NotRunning {
        let pr = Rect::from_center_size(
            pos2(
                cover_rect.center().x,
                cover_rect.bottom() - 40.0 + (1.0 - hover_t) * 8.0,
            ),
            vec2(76.0, 36.0),
        );
        let presp = ui.interact(pr, resp.id.with("play"), Sense::click());
        let ph = theme::anim(&ctx, presp.id.with("h"), presp.hovered(), 0.1);
        let pr2 = pr.expand(2.5 * ph);
        ui.painter().rect_filled(
            pr2,
            CornerRadius::same(18),
            with_alpha(pal.accent, (255.0 * hover_t) as u8),
        );
        crate::icons::paint(
            ui.painter(),
            Rect::from_center_size(pr2.center() - vec2(15.0, 0.0), vec2(13.0, 13.0)),
            Icon::Play,
            with_alpha(pal.accent_text, (255.0 * hover_t) as u8),
        );
        ui.painter().text(
            pr2.center() + vec2(8.0, 0.0),
            Align2::CENTER_CENTER,
            "Play",
            theme::heading(13.5),
            with_alpha(pal.accent_text, (255.0 * hover_t) as u8),
        );
        play_clicked = presp.clicked();
        presp
            .on_hover_text(format!("Play {}", g.display_title()))
            .on_hover_cursor(egui::CursorIcon::PointingHand);
    }

    if fav_clicked {
        app.actions.push(Action::ToggleFav(g.id));
    } else if play_clicked {
        app.actions.push(Action::Play(g.id));
    } else if resp.clicked() {
        app.actions.push(Action::Goto(Page::Details(g.id)));
    }
    game_context_menu(app, &resp, g);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

use eframe::egui::FontFamily;

pub fn game_context_menu(app: &mut App, resp: &Response, g: &Game) {
    let rs = app.run_state(g.id);
    let colls = app.collections.clone();
    resp.context_menu(|ui| {
        ui.set_min_width(190.0);
        if g.is_available() && rs == RunState::NotRunning && ui.button("Play").clicked() {
            app.actions.push(Action::Play(g.id));
            ui.close_menu();
        }
        if ui.button("Open details").clicked() {
            app.actions.push(Action::Goto(Page::Details(g.id)));
            ui.close_menu();
        }
        if ui
            .button(if g.favorite {
                "Remove from favorites"
            } else {
                "Add to favorites"
            })
            .clicked()
        {
            app.actions.push(Action::ToggleFav(g.id));
            ui.close_menu();
        }
        if let Some(dir) = g.default_install().and_then(|i| i.install_dir.clone()) {
            if ui.button("Open install folder").clicked() {
                app.actions.push(Action::OpenFolder(dir));
                ui.close_menu();
            }
        }
        if !colls.is_empty() {
            ui.menu_button("Collections", |ui| {
                for (cid, name) in &colls {
                    let mut member = g.collections.contains(cid);
                    if ui.checkbox(&mut member, name).changed() {
                        app.actions.push(Action::SetCollection(g.id, *cid, member));
                    }
                }
            });
        }
        ui.separator();
        if ui
            .button(if g.hidden {
                "Unhide"
            } else {
                "Hide from library"
            })
            .clicked()
        {
            app.actions.push(Action::SetHidden(g.id, !g.hidden));
            ui.close_menu();
        }
        if ui.button("Remove from library…").clicked() {
            app.dialog = crate::app::Dialog::ConfirmRemove(g.id);
            ui.close_menu();
        }
    });
}

/// Horizontal list row used by the list and compact views.
pub fn game_row(app: &mut App, ui: &mut Ui, g: &Game, compact: bool, zebra: bool) -> Response {
    let pal = p();
    let ctx = ui.ctx().clone();
    let h = if compact { 34.0 } else { 62.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
    if !ui.is_rect_visible(rect) {
        return resp;
    }
    let t = theme::anim(&ctx, resp.id.with("h"), resp.hovered(), 0.12);
    let bg = theme::mix(
        if zebra {
            with_alpha(pal.bg2, 120)
        } else {
            Color32::TRANSPARENT
        },
        pal.bg3,
        t,
    );
    ui.painter().rect_filled(rect, CornerRadius::same(8), bg);
    let rs = app.run_state(g.id);
    let mut x = rect.left() + 12.0;
    if !compact {
        let th = Rect::from_min_size(pos2(x, rect.top() + 7.0), vec2(32.0, 48.0));
        match app.thumb(&ctx, g) {
            Some(a) => w::image_poster(ui.painter(), th, &a, 4),
            None => w::placeholder_cover(ui.painter(), th, g.display_title(), 4),
        }
        x += 46.0;
    }
    let pl = g.primary_platform();
    let badge = Rect::from_min_size(
        pos2(x, rect.center().y - 8.5),
        vec2(if pl == Platform::Gog { 30.0 } else { 24.0 }, 17.0),
    );
    w::platform_badge(ui.painter(), badge, pl);
    x += badge.width() + 12.0;
    let name_w = (rect.width() * 0.34).max(160.0);
    let col = if g.is_available() {
        pal.text
    } else {
        pal.faint
    };
    w::paint_text_fit(
        ui.painter(),
        Rect::from_min_size(pos2(x, rect.top()), vec2(name_w, h)),
        g.display_title(),
        theme::heading(if compact { 14.0 } else { 15.5 }),
        col,
        Align2::LEFT_CENTER,
    );
    if let Some((label, c)) = state_text(rs) {
        ui.painter()
            .circle_filled(pos2(x + name_w + 2.0, rect.center().y), 4.0, c);
        ui.painter().text(
            pos2(x + name_w + 12.0, rect.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(12.0),
            c,
        );
    } else if !g.is_available() {
        ui.painter().text(
            pos2(x + name_w + 2.0, rect.center().y),
            Align2::LEFT_CENTER,
            "Unavailable",
            FontId::proportional(12.0),
            pal.warn,
        );
    }
    // metric columns (right-aligned block)
    let cols: [(&str, f32); 3] = [("play", 100.0), ("last", 120.0), ("size", 90.0)];
    let mut rx = rect.right() - 12.0 - if g.is_available() { 40.0 } else { 0.0 };
    for (kind, wd) in cols {
        let text = match kind {
            "play" => playtime_label(g),
            "last" => g
                .last_played
                .map(rel_time)
                .unwrap_or_else(|| "Never".into()),
            _ => {
                if g.size_bytes() > 0 {
                    human_bytes(g.size_bytes())
                } else {
                    "—".into()
                }
            }
        };
        if rect.width() > 760.0 || kind == "play" {
            ui.painter().text(
                pos2(rx, rect.center().y),
                Align2::RIGHT_CENTER,
                text,
                FontId::proportional(13.0),
                pal.dim,
            );
            rx -= wd;
        }
    }
    let mut play = false;
    let mut fav = false;
    if g.is_available() && rs == RunState::NotRunning {
        let pr =
            Rect::from_center_size(pos2(rect.right() - 24.0, rect.center().y), vec2(28.0, 28.0));
        let presp = ui.interact(pr, resp.id.with("play"), Sense::click());
        let ph = theme::anim(&ctx, presp.id.with("h"), presp.hovered(), 0.1);
        ui.painter().circle_filled(
            pr.center(),
            13.0,
            theme::mix(with_alpha(pal.accent, 40), pal.accent, ph),
        );
        crate::icons::paint(
            ui.painter(),
            Rect::from_center_size(pr.center() + vec2(1.0, 0.0), vec2(13.0, 13.0)),
            Icon::Play,
            theme::mix(pal.accent, pal.accent_text, ph),
        );
        play = presp.clicked();
        presp.on_hover_text("Play");
    }
    if g.favorite || t > 0.3 {
        let fr = Rect::from_center_size(pos2(rect.left() + 3.0, rect.center().y), vec2(0.0, 0.0));
        let _ = fr;
    }
    let favr = Rect::from_center_size(pos2(rx - 4.0, rect.center().y), vec2(24.0, 24.0));
    if rect.width() > 520.0 {
        let fresp = ui.interact(favr, resp.id.with("fav"), Sense::click());
        crate::icons::paint(
            ui.painter(),
            favr.shrink(5.0),
            if g.favorite {
                Icon::StarFilled
            } else {
                Icon::Star
            },
            if g.favorite {
                pal.accent
            } else {
                with_alpha(pal.faint, (60.0 + 195.0 * t) as u8)
            },
        );
        fav = fresp.clicked();
    }
    if play {
        app.actions.push(Action::Play(g.id));
    } else if fav {
        app.actions.push(Action::ToggleFav(g.id));
    } else if resp.clicked() {
        app.actions.push(Action::Goto(Page::Details(g.id)));
    }
    game_context_menu(app, &resp, g);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Section row with a title and a horizontally scrolling strip of cards.
#[allow(dead_code)]
pub fn card_strip(
    app: &mut App,
    ui: &mut Ui,
    id: &str,
    title: &str,
    games: &[&Game],
    card_w: f32,
    action: Option<(&str, Action)>,
) {
    if games.is_empty() {
        return;
    }
    ui.horizontal(|ui| {
        w::section_title(ui, title);
        if let Some((label, act)) = action {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Label::new(egui::RichText::new(label).color(p().accent).size(13.5))
                            .sense(Sense::click()),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    app.actions.push(act);
                }
            });
        }
    });
    egui::ScrollArea::horizontal()
        .drag_to_scroll(false)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
        .id_salt(id)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                for g in games {
                    game_card(app, ui, g, card_w);
                }
            });
            ui.add_space(6.0);
        });
}

/// Full-bleed artwork banner with gradient scrims. Returns the banner rect.
pub fn banner(app: &mut App, ui: &mut Ui, g: Option<&Game>, height: f32) -> Rect {
    let pal = p();
    let ctx = ui.ctx().clone();
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let r = CornerRadius::same(14);
    ui.painter().rect_filled(rect, r, pal.bg2);
    if let Some(g) = g {
        let bg = app.background(&ctx, g).or_else(|| app.cover(&ctx, g));
        if let Some(a) = bg {
            let clipped = ui.painter().with_clip_rect(rect);
            w::image_cover(&clipped, rect, &a, 1.0, 0, 0.25);
        } else {
            let h = (w::hash_str(g.display_title()) % 360) as f32;
            w::gradient(
                ui.painter(),
                rect,
                w::hsl(h, 0.35, if pal.dark { 0.16 } else { 0.84 }),
                w::hsl(h + 40.0, 0.35, if pal.dark { 0.10 } else { 0.90 }),
                pal.bg1,
                w::hsl(h, 0.3, if pal.dark { 0.12 } else { 0.88 }),
            );
        }
    }
    // scrims: left-to-right and bottom-to-top into the page colour
    let p2 = ui.painter();
    let fade = if pal.dark { 235 } else { 225 };
    w::gradient(
        p2,
        rect,
        crate::theme::veil(pal.bg0, fade),
        crate::theme::veil(pal.bg0, 0),
        crate::theme::veil(pal.bg0, 0),
        crate::theme::veil(pal.bg0, fade),
    );
    w::gradient(
        p2,
        rect,
        crate::theme::veil(pal.bg0, 0),
        crate::theme::veil(pal.bg0, 0),
        crate::theme::veil(pal.bg0, 235),
        crate::theme::veil(pal.bg0, 235),
    );
    p2.rect_stroke(rect, r, Stroke::new(1.0, pal.line), StrokeKind::Inside);
    rect
}

/// State-aware primary action button for a game; returns nothing, pushes actions.
pub fn play_controls(app: &mut App, ui: &mut Ui, g: &Game, big: bool) {
    let rs = app.run_state(g.id);
    let h = if big { 46.0 } else { 38.0 };
    match rs {
        RunState::NotRunning => {
            let can = g.is_available();
            let label = if can { "Play" } else { "Unavailable" };
            if w::big_button(
                ui,
                label,
                if can {
                    Some(Icon::Play)
                } else {
                    Some(Icon::Drive)
                },
                can,
                true,
                h,
            )
            .clicked()
                && can
            {
                app.actions.push(Action::Play(g.id));
            }
        }
        RunState::Launching => {
            w::big_button(ui, "Launching…", Some(Icon::Refresh), false, true, h);
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        RunState::Running => {
            if w::big_button(ui, "Close game", Some(Icon::Stop), true, false, h).clicked() {
                app.actions.push(Action::CloseGame(g.id));
            }
        }
        RunState::Closing => {
            w::big_button(ui, "Closing…", Some(Icon::Refresh), false, true, h);
            if w::ghost_button(ui, "Force quit", Some(Icon::Close))
                .on_hover_text("Ends the game process immediately; unsaved progress is lost")
                .clicked()
            {
                app.actions.push(Action::ForceKill(g.id));
            }
        }
    }
}
