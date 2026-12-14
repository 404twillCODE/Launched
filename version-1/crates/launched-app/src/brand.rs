//! Draws the Launched logo from the shared geometry in `launched_core::logo`. The mark is rasterised
//! at the exact pixel size it is shown at (so it is sharp at any DPI), cached per size and colour,
//! and its colour glides to a new accent over a quarter of a second.

use crate::theme;
use eframe::egui::{self, pos2, Color32, Rect, TextureHandle, TextureOptions};
use launched_core::logo::{render_rgba, Rgb};
use parking_lot::Mutex;
use std::collections::HashMap;

struct Entry {
    tex: TextureHandle,
    last: f64,
}

type Key = (u32, [u8; 3], bool);
static CACHE: Mutex<Option<HashMap<Key, Entry>>> = Mutex::new(None);

pub fn paint_logo(painter: &egui::Painter, r: Rect, color: Color32) {
    let ctx = painter.ctx().clone();
    let [cr, cg, cb, ca] = color.to_srgba_unmultiplied();
    // glide to a new accent; a fading (partly transparent) logo is drawn as given
    let ch = |name: &str, v: u8| {
        if ca < 255 {
            return v;
        }
        theme::anim_to(&ctx, egui::Id::new(("logo_accent", name)), v as f32, 0.25)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    let rgb = [ch("r", cr), ch("g", cg), ch("b", cb)];
    // the white stem disappears on a light page, so light themes sit the mark on its dark tile
    let tile = !theme::p().dark;
    let ppp = ctx.pixels_per_point();
    let side = r.width().min(r.height());
    let px = ((side * ppp).round() as u32).clamp(8, 1024);
    let now = ctx.input(|i| i.time);
    let id = {
        let mut guard = CACHE.lock();
        let map = guard.get_or_insert_with(HashMap::new);
        if map.len() > 48 {
            map.retain(|_, e| now - e.last < 2.0);
        }
        let entry = map.entry((px, rgb, tile)).or_insert_with(|| {
            let data = render_rgba(
                px,
                Rgb {
                    r: rgb[0],
                    g: rgb[1],
                    b: rgb[2],
                },
                tile,
            );
            let img = egui::ColorImage::from_rgba_unmultiplied([px as usize, px as usize], &data);
            Entry {
                tex: ctx.load_texture(
                    format!(
                        "logo-{px}-{:02x}{:02x}{:02x}-{tile}",
                        rgb[0], rgb[1], rgb[2]
                    ),
                    img,
                    TextureOptions::LINEAR,
                ),
                last: now,
            }
        });
        entry.last = now;
        entry.tex.id()
    };
    // snap to whole device pixels so the raster maps 1:1
    let size = px as f32 / ppp;
    let c = r.center();
    let snap = |v: f32| (v * ppp).round() / ppp;
    let dst = Rect::from_min_size(
        pos2(snap(c.x - size / 2.0), snap(c.y - size / 2.0)),
        egui::vec2(size, size),
    );
    painter.image(
        id,
        dst,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        Color32::from_white_alpha(ca),
    );
}
