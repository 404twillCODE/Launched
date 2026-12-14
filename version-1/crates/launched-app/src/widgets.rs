//! Shared custom widgets and painting helpers.

use crate::art::Art;
use crate::icons::{self, Icon};
use crate::theme::{self, p, with_alpha};
use eframe::egui::{
    self, epaint::Vertex, pos2, vec2, Align2, Color32, CornerRadius, FontId, Mesh, Painter, Rect,
    Response, Sense, Shape, Stroke, StrokeKind, Ui,
};
use launched_core::model::Platform;

pub fn platform_color(pl: Platform) -> Color32 {
    match pl {
        Platform::Steam => Color32::from_rgb(0x4C, 0x9B, 0xD6),
        Platform::Epic => Color32::from_rgb(0xD9, 0xDC, 0xE3),
        Platform::Xbox => Color32::from_rgb(0x52, 0xB0, 0x43),
        Platform::MsStore => Color32::from_rgb(0x3D, 0x8B, 0xF2),
        Platform::BattleNet => Color32::from_rgb(0x2E, 0x7B, 0xF6),
        Platform::Ubisoft => Color32::from_rgb(0x2B, 0xA4, 0xD8),
        Platform::Ea => Color32::from_rgb(0xF2, 0x5C, 0x54),
        Platform::Rockstar => Color32::from_rgb(0xF2, 0xB1, 0x2B),
        Platform::Gog => Color32::from_rgb(0xA6, 0x6B, 0xE8),
        Platform::Amazon => Color32::from_rgb(0xFF, 0x99, 0x00),
        Platform::Riot => Color32::from_rgb(0xE8, 0x40, 0x57),
        Platform::Itch => Color32::from_rgb(0xFA, 0x5C, 0x5C),
        Platform::Emulator => Color32::from_rgb(0x9A, 0xA5, 0xB8),
        Platform::Standalone => Color32::from_rgb(0x8D, 0x96, 0xA8),
        Platform::Manual => Color32::from_rgb(0x8D, 0x96, 0xA8),
    }
}

pub fn platform_short(pl: Platform) -> &'static str {
    match pl {
        Platform::Steam => "ST",
        Platform::Epic => "EG",
        Platform::Xbox => "XB",
        Platform::MsStore => "MS",
        Platform::BattleNet => "BN",
        Platform::Ubisoft => "UB",
        Platform::Ea => "EA",
        Platform::Rockstar => "R*",
        Platform::Gog => "GOG",
        Platform::Amazon => "AZ",
        Platform::Riot => "RG",
        Platform::Itch => "IT",
        Platform::Emulator => "EM",
        Platform::Standalone => "PC",
        Platform::Manual => "+",
    }
}

pub fn platform_badge(painter: &Painter, rect: Rect, pl: Platform) {
    let c = platform_color(pl);
    painter.rect_filled(rect, CornerRadius::same(4), with_alpha(Color32::BLACK, 170));
    painter.rect_stroke(
        rect,
        CornerRadius::same(4),
        Stroke::new(1.0, with_alpha(c, 200)),
        StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        platform_short(pl),
        FontId::proportional((rect.height() * 0.5).clamp(8.0, 12.0)),
        c,
    );
}

pub fn hash_str(s: &str) -> u64 {
    let mut h: u64 = 1469598103934665603;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    h
}

/// An explicit empty state, never synthetic artwork presented as a game cover.
pub fn placeholder_cover(painter: &Painter, rect: Rect, title: &str, round: u8) {
    let pal = p();
    painter.rect_filled(rect, CornerRadius::same(round), pal.bg2);
    let clip = painter.with_clip_rect(rect.shrink(10.0).intersect(painter.clip_rect()));
    if rect.width() >= 70.0 {
        let mut job = egui::text::LayoutJob::single_section(
            if title.trim().is_empty() {
                "Untitled game".into()
            } else {
                title.to_string()
            },
            egui::TextFormat {
                font_id: FontId::proportional((rect.width() * 0.08).clamp(11.0, 22.0)),
                color: pal.dim,
                ..Default::default()
            },
        );
        job.wrap = egui::text::TextWrapping {
            max_width: rect.width() - 24.0,
            max_rows: 4,
            break_anywhere: false,
            ..Default::default()
        };
        let galley = clip.layout_job(job);
        clip.galley(
            pos2(rect.left() + 12.0, rect.center().y - galley.size().y * 0.5),
            galley,
            pal.dim,
        );
        clip.text(
            pos2(rect.center().x, rect.bottom() - 24.0),
            Align2::CENTER_CENTER,
            "Artwork unavailable",
            FontId::proportional(10.0),
            pal.faint,
        );
    }
}

pub fn hsl(h: f32, s: f32, l: f32) -> Color32 {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = (h % 360.0) / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    Color32::from_rgb(
        ((r + m) * 255.0) as u8,
        ((g + m) * 255.0) as u8,
        ((b + m) * 255.0) as u8,
    )
}

/// Draws a texture so it fills `rect` (centre-cropped), with optional corner radius via mesh clipping.
pub fn image_cover(painter: &Painter, rect: Rect, art: &Art, alpha: f32, round: u8, focus_y: f32) {
    let tint = Color32::from_white_alpha((alpha * art.fade * 255.0) as u8);
    let (iw, ih) = (art.size.x, art.size.y);
    let rect_aspect = rect.width() / rect.height();
    let img_aspect = iw / ih;
    let uv = if img_aspect > rect_aspect {
        let w = rect_aspect / img_aspect;
        let x0 = (1.0 - w) / 2.0;
        Rect::from_min_max(pos2(x0, 0.0), pos2(x0 + w, 1.0))
    } else {
        let h = img_aspect / rect_aspect;
        let y0 = (1.0 - h) * focus_y;
        Rect::from_min_max(pos2(0.0, y0), pos2(1.0, y0 + h))
    };
    if round == 0 {
        painter.image(art.id, rect, uv, tint);
    } else {
        // rounded: build a mesh clipped by a rounded-rect fill using the image as texture
        let mut mesh = Mesh::with_texture(art.id);
        let r = round as f32;
        let steps = 5;
        let mut outline: Vec<egui::Pos2> = Vec::new();
        let corners = [
            (rect.right_top() + vec2(-r, r), -std::f32::consts::FRAC_PI_2),
            (rect.right_bottom() + vec2(-r, -r), 0.0),
            (
                rect.left_bottom() + vec2(r, -r),
                std::f32::consts::FRAC_PI_2,
            ),
            (rect.left_top() + vec2(r, r), std::f32::consts::PI),
        ];
        for (c, start) in corners {
            for i in 0..=steps {
                let a = start + (i as f32 / steps as f32) * std::f32::consts::FRAC_PI_2;
                outline.push(c + vec2(a.cos(), a.sin()) * r);
            }
        }
        let to_uv = |pt: egui::Pos2| {
            let tx = (pt.x - rect.left()) / rect.width();
            let ty = (pt.y - rect.top()) / rect.height();
            pos2(uv.left() + tx * uv.width(), uv.top() + ty * uv.height())
        };
        let center = rect.center();
        mesh.vertices.push(Vertex {
            pos: center,
            uv: to_uv(center),
            color: tint,
        });
        for pt in &outline {
            mesh.vertices.push(Vertex {
                pos: *pt,
                uv: to_uv(*pt),
                color: tint,
            });
        }
        for i in 0..outline.len() {
            let a = 1 + i as u32;
            let b = 1 + ((i + 1) % outline.len()) as u32;
            mesh.indices.extend_from_slice(&[0, a, b]);
        }
        painter.add(Shape::mesh(mesh));
    }
}

/// Posters keep the whole image visible. Landscape and square fallback photos
/// are fitted, rather than zoomed until they become blurry portrait crops.
pub fn image_poster(painter: &Painter, rect: Rect, art: &Art, round: u8) {
    painter.rect_filled(rect, CornerRadius::same(round), p().bg2);
    let aspect = art.size.x / art.size.y.max(1.0);
    if aspect < 0.85 {
        // a real poster: show all of it
        let scale = (rect.width() / art.size.x).min(rect.height() / art.size.y);
        let fitted = Rect::from_center_size(rect.center(), art.size * scale);
        image_cover(painter, fitted, art, 1.0, round, 0.5);
        return;
    }
    // Landscape art, a square logo or a program icon: fill the card with a dimmed, zoomed copy
    // of the image and show the whole picture on top, so no card ever looks half empty.
    image_cover(painter, rect, art, 0.38, round, 0.5);
    let small = art.size.x <= 300.0 && aspect < 1.3; // icons stay modest instead of blowing up
    let max_w = rect.width() * if small { 0.52 } else { 0.9 };
    let scale = (max_w / art.size.x).min(rect.height() * 0.6 / art.size.y);
    let fitted = Rect::from_center_size(rect.center(), art.size * scale);
    image_cover(painter, fitted, art, 1.0, if small { 12 } else { 6 }, 0.5);
}

/// Vertical or horizontal gradient overlay.
pub fn gradient(painter: &Painter, rect: Rect, tl: Color32, tr: Color32, br: Color32, bl: Color32) {
    let mut m = Mesh::default();
    let v = |pos, color| Vertex {
        pos,
        uv: egui::epaint::WHITE_UV,
        color,
    };
    m.vertices.push(v(rect.left_top(), tl));
    m.vertices.push(v(rect.right_top(), tr));
    m.vertices.push(v(rect.right_bottom(), br));
    m.vertices.push(v(rect.left_bottom(), bl));
    m.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    painter.add(Shape::mesh(m));
}

pub fn card_frame() -> egui::Frame {
    let pal = p();
    egui::Frame::new()
        .fill(pal.bg2)
        .stroke(Stroke::new(1.0, pal.line))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::same(16))
}

pub fn section_title(ui: &mut Ui, text: &str) {
    ui.add_space(6.0);
    ui.label(
        egui::RichText::new(text)
            .font(theme::heading(18.0))
            .color(p().text),
    );
    ui.add_space(2.0);
}

pub fn dim(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text.into()).color(p().dim)
}

fn text_width(ui: &Ui, text: &str, font: &FontId) -> f32 {
    ui.painter()
        .layout_no_wrap(text.to_string(), font.clone(), Color32::WHITE)
        .size()
        .x
}

pub fn accent_button(ui: &mut Ui, label: &str, icon: Option<Icon>, enabled: bool) -> Response {
    big_button(ui, label, icon, enabled, true, 40.0)
}

pub fn flat_accent_button(ui: &mut Ui, label: &str, icon: Option<Icon>) -> Response {
    painted_button(ui, label, icon, true, true, 40.0, false)
}

pub fn ghost_button(ui: &mut Ui, label: &str, icon: Option<Icon>) -> Response {
    big_button(ui, label, icon, true, false, 34.0)
}

pub fn big_button(
    ui: &mut Ui,
    label: &str,
    icon: Option<Icon>,
    enabled: bool,
    filled: bool,
    height: f32,
) -> Response {
    painted_button(ui, label, icon, enabled, filled, height, true)
}

fn painted_button(
    ui: &mut Ui,
    label: &str,
    icon: Option<Icon>,
    enabled: bool,
    filled: bool,
    height: f32,
    shadow: bool,
) -> Response {
    let pal = p();
    let font = theme::heading(if height > 36.0 { 15.0 } else { 13.5 });
    let tw = text_width(ui, label, &font);
    let icon_w = if icon.is_some() { 22.0 } else { 0.0 };
    let w = tw + icon_w + 34.0;
    let (rect, resp) = ui.allocate_exact_size(
        vec2(w, height),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let t = theme::anim(ui.ctx(), resp.id.with("h"), resp.hovered() && enabled, 0.14);
    let press = if resp.is_pointer_button_down_on() && enabled {
        1.0
    } else {
        0.0
    };
    let rect = rect.shrink(press * 1.0);
    let r = CornerRadius::same(8);
    let painter = ui.painter();
    let (bg, fg, stroke) = if filled {
        let base = if enabled {
            pal.accent
        } else {
            theme::mix(pal.bg3, pal.dim, 0.2)
        };
        (
            theme::mix(base, Color32::WHITE, t * 0.14),
            if enabled { pal.accent_text } else { pal.faint },
            Stroke::NONE,
        )
    } else {
        (
            theme::mix(pal.bg2, pal.bg3, t),
            if enabled { pal.text } else { pal.faint },
            Stroke::new(1.0, theme::mix(pal.line, pal.accent, t * 0.8)),
        )
    };
    if filled && enabled && shadow {
        painter.rect_filled(
            rect.translate(vec2(0.0, 3.0)).expand(-2.0),
            r,
            with_alpha(pal.accent, (50.0 * (0.5 + t)) as u8),
        );
    }
    painter.rect_filled(rect, r, bg);
    if stroke != Stroke::NONE {
        painter.rect_stroke(rect, r, stroke, StrokeKind::Inside);
    }
    let mut x = rect.left() + 17.0;
    if let Some(ic) = icon {
        icons::paint(
            painter,
            Rect::from_center_size(pos2(x + 8.0, rect.center().y), vec2(16.0, 16.0)),
            ic,
            fg,
        );
        x += icon_w;
    }
    painter.text(
        pos2(x, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        font,
        fg,
    );
    if enabled {
        resp.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        resp
    }
}

pub fn icon_button(ui: &mut Ui, icon: Icon, tip: &str, active: bool) -> Response {
    let pal = p();
    let (rect, resp) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::click());
    let t = theme::anim(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.12);
    let a = theme::anim(ui.ctx(), resp.id.with("a"), active, 0.15);
    let bg = theme::mix(
        theme::mix(Color32::TRANSPARENT, pal.bg3, t),
        with_alpha(pal.accent, 46),
        a,
    );
    ui.painter().rect_filled(rect, CornerRadius::same(7), bg);
    let col = theme::mix(theme::mix(pal.dim, pal.text, t), pal.accent, a);
    icons::paint(ui.painter(), rect.shrink(8.0), icon, col);
    resp.on_hover_text(tip)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn chip(ui: &mut Ui, text: &str, selected: bool) -> Response {
    let pal = p();
    let font = FontId::proportional(13.0);
    let w = text_width(ui, text, &font) + 24.0;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, 28.0), Sense::click());
    let t = theme::anim(ui.ctx(), resp.id.with("h"), resp.hovered(), 0.12);
    let s = theme::anim(ui.ctx(), resp.id.with("s"), selected, 0.15);
    let bg = theme::mix(
        theme::mix(pal.bg2, pal.bg3, t),
        with_alpha(pal.accent, 60),
        s,
    );
    let r = CornerRadius::same(14);
    ui.painter().rect_filled(rect, r, bg);
    ui.painter().rect_stroke(
        rect,
        r,
        Stroke::new(1.0, theme::mix(pal.line, pal.accent, s)),
        StrokeKind::Inside,
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        font,
        theme::mix(pal.dim, pal.text, s.max(t)),
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn toggle(ui: &mut Ui, on: &mut bool) -> Response {
    let pal = p();
    let (rect, mut resp) = ui.allocate_exact_size(vec2(40.0, 22.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = theme::anim(ui.ctx(), resp.id.with("t"), *on, 0.16);
    let bg = theme::mix(pal.bg3, pal.accent, t);
    ui.painter().rect_filled(rect, CornerRadius::same(11), bg);
    ui.painter().rect_stroke(
        rect,
        CornerRadius::same(11),
        Stroke::new(1.0, theme::mix(pal.line, pal.accent, t)),
        StrokeKind::Inside,
    );
    let x = egui::lerp(rect.left() + 11.0..=rect.right() - 11.0, t);
    ui.painter().circle_filled(
        pos2(x, rect.center().y),
        8.0,
        theme::mix(pal.dim, pal.accent_text, t),
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A settings row: title + description on the left, control on the right.
pub fn setting_row(ui: &mut Ui, title: &str, desc: &str, add: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(40.0);
        ui.vertical(|ui| {
            ui.set_max_width((ui.available_width() - 260.0).max(180.0));
            ui.label(egui::RichText::new(title).size(14.5).color(p().text));
            if !desc.is_empty() {
                ui.label(egui::RichText::new(desc).size(12.5).color(p().faint));
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), add);
    });
    ui.add_space(2.0);
    let r = ui.available_rect_before_wrap();
    ui.painter()
        .hline(r.x_range(), r.top(), Stroke::new(1.0, p().line));
    ui.add_space(8.0);
}

pub fn progress_bar(ui: &mut Ui, frac: f32, height: f32, indeterminate: bool) {
    let pal = p();
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let r = CornerRadius::same((height / 2.0) as u8);
    ui.painter().rect_filled(rect, r, pal.bg3);
    if indeterminate {
        let t = ui.input(|i| i.time) as f32;
        let w = rect.width() * 0.3;
        let x = rect.left() + ((t * 0.9) % 1.3 - 0.15) * rect.width();
        let seg = Rect::from_min_max(
            pos2(x.max(rect.left()), rect.top()),
            pos2((x + w).min(rect.right()), rect.bottom()),
        );
        if seg.width() > 0.0 {
            ui.painter().rect_filled(seg, r, pal.accent);
        }
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(33));
    } else {
        let f = theme::anim_to(
            ui.ctx(),
            ui.id().with(rect.min.x as i32).with("pb"),
            frac.clamp(0.0, 1.0),
            0.25,
        );
        let fill = Rect::from_min_size(rect.min, vec2((rect.width() * f).max(height), height));
        if frac > 0.0 {
            ui.painter().rect_filled(fill, r, pal.accent);
        }
    }
}

/// Truncating single-line label painted inside `rect`.
pub fn paint_text_fit(
    painter: &Painter,
    rect: Rect,
    text: &str,
    font: FontId,
    color: Color32,
    anchor: Align2,
) {
    let mut job = egui::text::LayoutJob::single_section(
        text.to_string(),
        egui::TextFormat {
            font_id: font,
            color,
            ..Default::default()
        },
    );
    job.wrap = egui::text::TextWrapping {
        max_width: rect.width(),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    let galley = painter.layout_job(job);
    let pos = match anchor {
        Align2::CENTER_CENTER => rect.center() - galley.size() / 2.0,
        Align2::LEFT_CENTER => pos2(rect.left(), rect.center().y - galley.size().y / 2.0),
        _ => rect.min,
    };
    painter.galley(pos, galley, color);
}

pub fn pill(
    painter: &Painter,
    center_left: egui::Pos2,
    text: &str,
    bg: Color32,
    fg: Color32,
) -> f32 {
    let font = FontId::proportional(11.5);
    let w = painter
        .layout_no_wrap(text.to_string(), font.clone(), fg)
        .size()
        .x
        + 14.0;
    let r = Rect::from_min_size(pos2(center_left.x, center_left.y - 10.0), vec2(w, 20.0));
    painter.rect_filled(r, CornerRadius::same(10), bg);
    painter.text(r.center(), Align2::CENTER_CENTER, text, font, fg);
    w
}

/// A single-line text box with the app's own look: fixed height, rounded, inset fill and an
/// accent ring while focused. `text_color` lets callers flag invalid input.
pub fn text_field(
    ui: &mut Ui,
    text: &mut String,
    hint: &str,
    width: f32,
    text_color: Option<Color32>,
    password: bool,
    char_limit: usize,
) -> Response {
    let pal = p();
    let fr = egui::Frame::new()
        .fill(pal.bg3)
        .stroke(Stroke::new(1.0, pal.line))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(12, 0))
        .show(ui, |ui| {
            ui.set_height(36.0);
            let mut te = egui::TextEdit::singleline(text)
                .frame(false)
                .margin(vec2(0.0, 0.0))
                .vertical_align(egui::Align::Center)
                .font(FontId::proportional(14.0))
                .hint_text(egui::RichText::new(hint).color(pal.faint))
                .desired_width(width - 24.0)
                .password(password)
                .text_color(text_color.unwrap_or(pal.text));
            if char_limit > 0 {
                te = te.char_limit(char_limit);
            }
            ui.add_sized([width - 24.0, 36.0], te)
        });
    let resp = fr.inner;
    if resp.has_focus() {
        ui.painter().rect_stroke(
            fr.response.rect,
            CornerRadius::same(10),
            Stroke::new(1.5, pal.accent),
            egui::StrokeKind::Inside,
        );
    }
    resp
}
