//! Big Picture: a full-screen, controller-friendly shelf.

use crate::app::{Action, App};
use crate::backend::Pad;
use crate::icons::Icon;
use crate::theme::{self, p};
use crate::widgets as w;
use eframe::egui::{self, pos2, vec2, Align2, Color32, CornerRadius, FontId, Key, Rect, Sense};
use launched_core::model::*;
use launched_core::process::RunState;

fn shelf(app: &App) -> Vec<usize> {
    let mut v: Vec<usize> = app
        .games
        .iter()
        .enumerate()
        .filter(|(_, g)| {
            !g.hidden
                && g.is_available()
                && g.installs
                    .iter()
                    .any(|i| i.status == InstallStatus::Confirmed)
        })
        .map(|(i, _)| i)
        .collect();
    v.sort_by_key(|&i| {
        (
            std::cmp::Reverse(app.games[i].last_played.unwrap_or(0)),
            app.games[i].display_title().to_lowercase(),
        )
    });
    v
}

pub fn on_pad(app: &mut App, ctx: &egui::Context, pad: Pad) {
    if !app.bigpicture {
        if pad == Pad::Start {
            app.actions.push(Action::EnterBigPicture);
        }
        return;
    }
    let n = shelf(app).len();
    match pad {
        Pad::Left => app.ui.bp_index = app.ui.bp_index.saturating_sub(1),
        Pad::Right => app.ui.bp_index = (app.ui.bp_index + 1).min(n.saturating_sub(1)),
        Pad::LB => app.ui.bp_index = app.ui.bp_index.saturating_sub(6),
        Pad::RB => app.ui.bp_index = (app.ui.bp_index + 6).min(n.saturating_sub(1)),
        Pad::A => bp_play(app),
        Pad::B | Pad::Start => app.actions.push(Action::ExitBigPicture),
        Pad::X => {
            let s = shelf(app);
            if let Some(&i) = s.get(app.ui.bp_index) {
                app.actions.push(Action::ToggleFav(app.games[i].id));
            }
        }
        _ => {}
    }
    ctx.request_repaint();
}

fn bp_play(app: &mut App) {
    let s = shelf(app);
    if let Some(&i) = s.get(app.ui.bp_index) {
        let id = app.games[i].id;
        app.actions.push(Action::Play(id));
    }
}

pub fn ui(app: &mut App, ctx: &egui::Context) {
    let pal = p();
    let s = shelf(app);
    let n = s.len();
    if n > 0 {
        app.ui.bp_index = app.ui.bp_index.min(n - 1);
    }
    ctx.input(|i| {
        for (k, d) in [(Key::ArrowLeft, -1i32), (Key::ArrowRight, 1)] {
            if i.key_pressed(k) {
                app.ui.bp_index =
                    (app.ui.bp_index as i32 + d).clamp(0, n.max(1) as i32 - 1) as usize;
            }
        }
    });
    if ctx.input(|i| i.key_pressed(Key::Escape) || i.key_pressed(Key::F10)) {
        app.actions.push(Action::ExitBigPicture);
    }
    if ctx.input(|i| i.key_pressed(Key::Enter)) {
        bp_play(app);
    }
    egui::CentralPanel::default().frame(egui::Frame::new().fill(pal.bg0)).show(ctx, |ui| {
        let full = ui.max_rect();
        let games = app.games.clone();
        // backdrop from the selected game
        if let Some(&gi) = s.get(app.ui.bp_index) {
            let g = &games[gi];
            if let Some(a) = app.background(ctx, g).or_else(|| app.cover(ctx, g)) {
                w::image_cover(&ui.painter().with_clip_rect(full), full, &a, 1.0, 0, 0.25);
            }
        }
        let p2 = ui.painter();
        w::gradient(p2, full, crate::theme::veil(pal.bg0, 215), crate::theme::veil(pal.bg0, 140), crate::theme::veil(pal.bg0, 250), crate::theme::veil(pal.bg0, 250));
        if n == 0 {
            p2.text(full.center(), Align2::CENTER_CENTER, "No playable games found. Press Esc to go back.", theme::heading(26.0), pal.dim);
            return;
        }
        let g = &games[s[app.ui.bp_index]];
        let rs = app.run_state(g.id);
        // title block
        let title_font = theme::heading(54.0);
        let max_w = (full.width() - 160.0).max(200.0);
        let mut title: String = g.display_title().to_string();
        if ui.fonts(|f| f.layout_no_wrap(title.clone(), title_font.clone(), pal.text).size().x) > max_w {
            while title.chars().count() > 1 {
                title.pop();
                let t = format!("{}…", title.trim_end());
                if ui.fonts(|f| f.layout_no_wrap(t, title_font.clone(), pal.text).size().x) <= max_w {
                    break;
                }
            }
            title = format!("{}…", title.trim_end());
        }
        p2.text(pos2(full.left() + 80.0, full.top() + 90.0), Align2::LEFT_TOP, title, title_font, pal.text);
        let sub = format!("{}   ·   {}", g.primary_platform().label(), if g.total_playtime() > 0 { format!("{} played", launched_core::util::human_duration(g.total_playtime())) } else { "Not played yet".into() });
        p2.text(pos2(full.left() + 82.0, full.top() + 160.0), Align2::LEFT_TOP, sub, FontId::proportional(20.0), pal.dim);
        let label = match rs {
            RunState::NotRunning => "Play",
            RunState::Launching => "Launching…",
            RunState::Running => "Running",
            RunState::Closing => "Closing…",
        };
        let btn = Rect::from_min_size(pos2(full.left() + 82.0, full.top() + 210.0), vec2(190.0, 58.0));
        let r = ui.interact(btn, egui::Id::new("bp_play"), Sense::click());
        ui.painter().rect_filled(btn, CornerRadius::same(29), if rs == RunState::NotRunning { pal.accent } else { pal.bg3 });
        crate::icons::paint(ui.painter(), Rect::from_center_size(pos2(btn.left() + 34.0, btn.center().y), vec2(22.0, 22.0)), Icon::Play, if rs == RunState::NotRunning { pal.accent_text } else { pal.dim });
        ui.painter().text(pos2(btn.left() + 62.0, btn.center().y), Align2::LEFT_CENTER, label, theme::heading(21.0), if rs == RunState::NotRunning { pal.accent_text } else { pal.dim });
        if r.clicked() {
            bp_play(app);
        }
        // facts about the selected game (only what the library really knows)
        let facts = [
            ("PLAYTIME", if g.total_playtime() > 0 { launched_core::util::human_duration(g.total_playtime()) } else { "—".into() }),
            ("LAST PLAYED", g.last_played.map(super::common::rel_time).unwrap_or_else(|| "Never".into())),
            ("INSTALL SIZE", if g.size_bytes() > 0 { launched_core::util::human_bytes(g.size_bytes()) } else { "—".into() }),
            ("PLATFORM", g.primary_platform().label().to_string()),
        ];
        for (i, (k, v)) in facts.iter().enumerate() {
            let x = full.left() + 82.0 + i as f32 * 190.0;
            ui.painter().text(pos2(x, full.top() + 296.0), Align2::LEFT_TOP, *k, FontId::proportional(12.0), pal.faint);
            ui.painter().text(pos2(x, full.top() + 316.0), Align2::LEFT_TOP, v, theme::heading(24.0), pal.text);
        }
        // carousel
        let card_w = 190.0;
        let gap = 22.0;
        let y = full.bottom() - card_w * 1.5 - 90.0;
        let cx = full.center().x;
        let target = app.ui.bp_index as f32 * (card_w + gap);
        let scroll = theme::anim_to(ctx, egui::Id::new("bp_scroll"), target, 0.22);
        let first = ((scroll - cx) / (card_w + gap)).floor().max(0.0) as usize;
        for i in first..n {
            let x = cx - card_w / 2.0 + i as f32 * (card_w + gap) - scroll;
            if x > full.right() {
                break;
            }
            if x + card_w < full.left() {
                continue;
            }
            let sel = i == app.ui.bp_index;
            let grow = theme::anim(ctx, egui::Id::new(("bp_card", i)), sel, 0.16);
            let scale = 1.0 + 0.12 * grow;
            let h = card_w * 1.5 * scale;
            let rect = Rect::from_min_size(pos2(x - card_w * (scale - 1.0) / 2.0, y - (h - card_w * 1.5)), vec2(card_w * scale, h));
            let gm = &games[s[i]];
            let resp = ui.interact(rect, egui::Id::new(("bp_hit", i)), Sense::click());
            let art = app.cover(ctx, gm);
            let painter = ui.painter();
            if sel {
                painter.add(egui::epaint::Shadow { offset: [0, 14], blur: 34, spread: 0, color: Color32::from_black_alpha(170) }.as_shape(rect, CornerRadius::same(10)));
            }
            match art {
                Some(a) => w::image_poster(painter, rect, &a, 10),
                None => w::placeholder_cover(painter, rect, gm.display_title(), 10),
            }
            if sel {
                painter.rect_stroke(rect.expand(3.0), CornerRadius::same(12), egui::Stroke::new(3.0, pal.accent), egui::StrokeKind::Outside);
            }
            if resp.clicked() {
                if sel {
                    bp_play(app);
                } else {
                    app.ui.bp_index = i;
                }
            }
        }
        // hints
        let hint = "←/→ or D-pad: browse     A / Enter: play     X: favorite     LB/RB: jump     B / Esc: exit";
        ui.painter().text(pos2(full.center().x, full.bottom() - 34.0), Align2::CENTER_CENTER, hint, FontId::proportional(15.0), pal.faint);
    });
}
