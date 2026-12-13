//! Statistics: playtime charts from recorded sessions. Recorded and imported playtime are shown separately.

use crate::app::App;
use crate::theme::{self, p, with_alpha};
use crate::widgets as w;
use eframe::egui::{self, pos2, vec2, Align2, CornerRadius, FontId, Rect, Sense, Ui};
use launched_core::model::*;
use launched_core::util::human_duration;
use std::collections::HashMap;

const RANGES: [(&str, i64); 4] = [
    ("7 days", 7),
    ("30 days", 30),
    ("90 days", 90),
    ("Year", 365),
];

pub fn ui(app: &mut App, ui: &mut Ui) {
    let pal = p();
    let games = app.games.clone();
    egui::ScrollArea::vertical().id_salt(("scroll", app.page_t0.to_bits())).drag_to_scroll(false)
        .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).auto_shrink([false, false]).show(ui, |ui| {
        egui::Frame::new()
            .inner_margin(egui::Margin { left: 40, right: 40, top: crate::chrome::TOP_PAD as i8, bottom: 80 })
            .show(ui, |ui| {
                ui.label(egui::RichText::new("Statistics").font(theme::heading(34.0)).color(pal.text));
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    for (i, (l, _)) in RANGES.iter().enumerate() {
                        if w::chip(ui, l, app.ui.stats_range == i).clicked() {
                            app.ui.stats_range = i;
                        }
                    }
                });
                let days = RANGES[app.ui.stats_range.min(3)].1;
                let since = now_ts() - days * 86400;
                let now_f = ui.input(|i| i.time);
                let sessions = app.cached(&format!("sessions{}", app.ui.stats_range.min(3)), now_f, |db| {
                    db.sessions_since(since).unwrap_or_default()
                });
                let owned: Vec<&Game> = games
                    .iter()
                    .filter(|g| g.installs.iter().any(|i| i.status == InstallStatus::Confirmed))
                    .collect();

                // ---- platforms
                ui.add_space(26.0);
                section_head(ui, "Platforms");
                let have_sessions = !sessions.is_empty();
                let plat_of: HashMap<i64, Platform> =
                    games.iter().map(|g| (g.id, g.primary_platform())).collect();
                let mut by: HashMap<Platform, (usize, i64)> = HashMap::new();
                for g in &owned {
                    by.entry(g.primary_platform()).or_default().0 += 1;
                }
                if have_sessions {
                    for (_, secs, gid) in &sessions {
                        if let Some(pl) = plat_of.get(gid) {
                            if let Some(e) = by.get_mut(pl) {
                                e.1 += secs;
                            }
                        }
                    }
                } else {
                    for g in &owned {
                        by.entry(g.primary_platform()).or_default().1 += g.total_playtime();
                    }
                }
                let mut rows: Vec<(Platform, (usize, i64))> = by.into_iter().collect();
                rows.sort_by_key(|x| std::cmp::Reverse((x.1 .0, x.1 .1)));
                let max_h = rows.iter().map(|r| r.1 .1).max().unwrap_or(1).max(1);
                let now = ui.ctx().input(|i| i.time);
                let age = (now - app.page_t0).max(0.0) as f32;
                for (i, (pl, (n, secs))) in rows.iter().enumerate() {
                    platform_row(ui, *pl, *n, *secs, max_h, ((age - 0.06 * i as f32) / 0.6).clamp(0.0, 1.0));
                }
                if rows.is_empty() {
                    ui.label(w::dim("No games found yet. Run a scan from Discovery."));
                }
                if !have_sessions && !rows.is_empty() {
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new("Nothing recorded in this range yet, so hours show all-time totals.").size(12.0).color(pal.faint));
                }
                if age < 1.2 {
                    ui.ctx().request_repaint();
                }

                // ---- your games
                ui.add_space(34.0);
                section_head(ui, "Your games");
                ui.add_space(6.0);
                let total = owned.len();
                let mut counts: Vec<(Platform, usize)> = rows.iter().map(|r| (r.0, r.1 .0)).collect();
                counts.sort_by_key(|x| std::cmp::Reverse(x.1));
                let full = ui.available_width();
                let (area, _) = ui.allocate_exact_size(vec2(full, 330.0), Sense::hover());
                donut(ui, Rect::from_min_size(area.min, vec2(full * 0.4, 330.0)), &counts, total, age);
                // most played list
                let mut top: Vec<(i64, i64)> = if have_sessions {
                    let mut m: HashMap<i64, i64> = HashMap::new();
                    for s in &sessions {
                        *m.entry(s.2).or_default() += s.1;
                    }
                    m.into_iter().collect()
                } else {
                    owned.iter().filter(|g| g.total_playtime() > 0).map(|g| (g.id, g.total_playtime())).collect()
                };
                top.sort_by_key(|x| std::cmp::Reverse(x.1));
                top.truncate(6);
                let list = Rect::from_min_max(pos2(area.left() + full * 0.44, area.top()), area.max);
                ui.painter().text(list.left_top(), Align2::LEFT_TOP, "MOST PLAYED", FontId::proportional(11.5), pal.faint);
                let max = top.first().map(|t| t.1).unwrap_or(1).max(1);
                let ctx = ui.ctx().clone();
                if top.is_empty() {
                    ui.painter().text(list.left_top() + vec2(0.0, 40.0), Align2::LEFT_TOP, "No playtime recorded yet.", FontId::proportional(14.0), pal.dim);
                }
                for (i, (gid, secs)) in top.iter().enumerate() {
                    let Some(g) = games.iter().find(|g| g.id == *gid) else { continue };
                    let y = list.top() + 28.0 + 50.0 * i as f32;
                    let cover = Rect::from_min_size(pos2(list.left() + 28.0, y), vec2(30.0, 44.0));
                    match app.thumb(&ctx, g) {
                        Some(a) => w::image_poster(ui.painter(), cover, &a, 6),
                        None => w::placeholder_cover(ui.painter(), cover, g.display_title(), 6),
                    }
                    ui.painter().text(pos2(list.left(), y + 22.0), Align2::LEFT_CENTER, format!("{}", i + 1), theme::heading(15.0), pal.faint);
                    let tx = cover.right() + 14.0;
                    w::paint_text_fit(
                        ui.painter(),
                        Rect::from_min_size(pos2(tx, y + 2.0), vec2((list.right() - tx - 90.0).max(60.0), 20.0)),
                        g.display_title(),
                        theme::heading(14.5),
                        pal.text,
                        Align2::LEFT_CENTER,
                    );
                    let track = Rect::from_min_max(pos2(tx, y + 30.0), pos2(list.right() - 90.0, y + 36.0));
                    ui.painter().rect_filled(track, CornerRadius::same(3), theme::wash(0.071));
                    let f = (*secs as f32 / max as f32).clamp(0.0, 1.0);
                    let grow = ((age - 0.2 - 0.06 * i as f32) / 0.6).clamp(0.0, 1.0);
                    ui.painter().rect_filled(
                        Rect::from_min_size(track.min, vec2((track.width() * f * grow).max(4.0), track.height())),
                        CornerRadius::same(3),
                        pal.accent,
                    );
                    ui.painter().text(pos2(list.right(), y + 22.0), Align2::RIGHT_CENTER, human_duration(*secs), FontId::proportional(13.0), pal.dim);
                }

                // ---- daily chart
                ui.add_space(34.0);
                section_head(ui, "Recorded playtime per day");
                ui.add_space(8.0);
                if sessions.is_empty() {
                    ui.label(w::dim("No sessions recorded in this period yet. Play a game from Launched and it shows up here."));
                } else {
                    bar_chart(ui, &sessions, days);
                }
            });
    });
}

fn section_head(ui: &mut Ui, text: &str) {
    ui.label(
        egui::RichText::new(text)
            .font(theme::heading(22.0))
            .color(p().text),
    );
    ui.add_space(10.0);
}

fn platform_row(ui: &mut Ui, pl: Platform, n: usize, secs: i64, max: i64, grow: f32) {
    let pal = p();
    let col = w::platform_color(pl);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 74.0), Sense::hover());
    let rr = r.shrink2(vec2(0.0, 4.0));
    ui.painter()
        .rect_filled(rr, CornerRadius::same(18), theme::wash(0.039));
    let tile = Rect::from_min_size(rr.min + vec2(14.0, 11.0), vec2(48.0, 48.0));
    ui.painter()
        .rect_filled(tile, CornerRadius::same(14), with_alpha(col, 50));
    ui.painter().text(
        tile.center(),
        Align2::CENTER_CENTER,
        w::platform_short(pl),
        theme::heading(15.0),
        col,
    );
    ui.painter().text(
        pos2(tile.right() + 16.0, rr.center().y),
        Align2::LEFT_CENTER,
        pl.label(),
        theme::heading(18.0),
        pal.text,
    );
    let nx = rr.left() + 250.0;
    ui.painter().text(
        pos2(nx, rr.center().y),
        Align2::LEFT_CENTER,
        n.to_string(),
        theme::heading(30.0),
        pal.text,
    );
    ui.painter().text(
        pos2(nx + 46.0, rr.center().y + 2.0),
        Align2::LEFT_CENTER,
        "games",
        FontId::proportional(13.0),
        pal.dim,
    );
    let hours = if secs > 0 {
        human_duration(secs)
    } else {
        "—".into()
    };
    ui.painter().text(
        pos2(rr.right() - 18.0, rr.center().y),
        Align2::RIGHT_CENTER,
        hours,
        FontId::proportional(14.0),
        pal.dim,
    );
    let bx = nx + 130.0;
    let track = Rect::from_min_max(
        pos2(bx, rr.center().y - 4.0),
        pos2((rr.right() - 130.0).max(bx + 20.0), rr.center().y + 4.0),
    );
    ui.painter()
        .rect_filled(track, CornerRadius::same(4), theme::wash(0.063));
    let f = (secs as f32 / max as f32).clamp(0.0, 1.0) * grow;
    if f > 0.0 {
        ui.painter().rect_filled(
            Rect::from_min_size(
                track.min,
                vec2((track.width() * f).max(6.0), track.height()),
            ),
            CornerRadius::same(4),
            col,
        );
    }
}

fn donut(ui: &mut Ui, area: Rect, counts: &[(Platform, usize)], total: usize, age: f32) {
    use std::f32::consts::TAU;
    let pal = p();
    let c = pos2(area.left() + 110.0, area.top() + 130.0);
    let r = 92.0;
    let sweep_all = ((age / 0.9).clamp(0.0, 1.0)).powf(0.6);
    let mut a0 = -TAU / 4.0;
    let sum = counts.iter().map(|x| x.1).sum::<usize>().max(1) as f32;
    for (pl, n) in counts {
        let span = TAU * *n as f32 / sum * sweep_all;
        let steps = ((span / TAU) * 90.0).ceil().max(2.0) as usize;
        let pts: Vec<egui::Pos2> = (0..=steps)
            .map(|i| {
                let a = a0 + span * i as f32 / steps as f32;
                c + vec2(a.cos(), a.sin()) * r
            })
            .collect();
        ui.painter().add(egui::Shape::line(
            pts,
            egui::Stroke::new(26.0, w::platform_color(*pl)),
        ));
        a0 += span;
    }
    ui.painter().text(
        c - vec2(0.0, 8.0),
        Align2::CENTER_CENTER,
        total.to_string(),
        theme::heading(40.0),
        pal.text,
    );
    ui.painter().text(
        c + vec2(0.0, 22.0),
        Align2::CENTER_CENTER,
        "games",
        FontId::proportional(13.0),
        pal.dim,
    );
    // legend
    let mut y = area.top() + 262.0;
    let mut x = area.left();
    for (pl, n) in counts {
        let label = format!("{} {}", pl.label(), n);
        let wd = ui
            .painter()
            .layout_no_wrap(label.clone(), FontId::proportional(13.0), pal.dim)
            .size()
            .x
            + 26.0;
        if x + wd > area.right() {
            x = area.left();
            y += 24.0;
        }
        ui.painter()
            .circle_filled(pos2(x + 5.0, y), 5.0, w::platform_color(*pl));
        ui.painter().text(
            pos2(x + 16.0, y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(13.0),
            pal.dim,
        );
        x += wd + 8.0;
    }
}

fn bar_chart(ui: &mut Ui, sessions: &[(i64, i64, i64)], days: i64) {
    use chrono::{Duration, Local, TimeZone};
    let pal = p();
    let today = Local::now().date_naive();
    let buckets = if days > 90 { 52 } else { days as usize };
    let per = if days > 90 { 7 } else { 1 };
    let mut vals = vec![0i64; buckets];
    for (ts, secs, _) in sessions {
        if let Some(d) = Local.timestamp_opt(*ts, 0).single() {
            let age = (today - d.date_naive()).num_days().max(0) as usize;
            let b = age / per;
            if b < buckets {
                vals[buckets - 1 - b] += secs;
            }
        }
    }
    let max = *vals.iter().max().unwrap_or(&1).max(&1);
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 190.0), Sense::hover());
    let plot = Rect::from_min_max(r.min + vec2(46.0, 8.0), r.max - vec2(4.0, 24.0));
    for i in 0..=3 {
        let y = plot.bottom() - plot.height() * i as f32 / 3.0;
        ui.painter().hline(
            plot.x_range(),
            y,
            egui::Stroke::new(1.0, with_alpha(pal.line, 140)),
        );
        ui.painter().text(
            pos2(plot.left() - 8.0, y),
            Align2::RIGHT_CENTER,
            human_duration(max * i / 3),
            FontId::proportional(10.5),
            pal.faint,
        );
    }
    let bw = plot.width() / buckets as f32;
    let hover = resp.hover_pos();
    let mut tip = None;
    for (i, v) in vals.iter().enumerate() {
        let x = plot.left() + bw * i as f32;
        let col = Rect::from_min_max(pos2(x, plot.top()), pos2(x + bw, plot.bottom()));
        let hov = hover.is_some_and(|h| col.contains(h));
        if *v > 0 {
            let h = plot.height() * *v as f32 / max as f32;
            let bar = Rect::from_min_max(
                pos2(x + bw * 0.15, plot.bottom() - h),
                pos2(x + bw * 0.85, plot.bottom()),
            );
            ui.painter().rect_filled(
                bar,
                CornerRadius::same(3),
                if hov {
                    pal.accent
                } else {
                    with_alpha(pal.accent, 190)
                },
            );
        }
        if hov {
            let d = today - Duration::days(((buckets - 1 - i) * per) as i64);
            tip = Some(format!(
                "{}: {}",
                d.format("%b %e"),
                if *v > 0 {
                    human_duration(*v)
                } else {
                    "no play".into()
                }
            ));
        }
        if buckets <= 31 && (i % 5 == 0 || i == buckets - 1) || buckets > 31 && i % 8 == 0 {
            let d = today - Duration::days(((buckets - 1 - i) * per) as i64);
            ui.painter().text(
                pos2(x + bw / 2.0, plot.bottom() + 6.0),
                Align2::CENTER_TOP,
                d.format("%b %e").to_string(),
                FontId::proportional(10.5),
                pal.faint,
            );
        }
    }
    if let Some(t) = tip {
        resp.on_hover_text(t);
    }
}
