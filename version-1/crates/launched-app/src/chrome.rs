//! The bottom dock and the Ctrl+K command palette.

use crate::app::{Action, App, Page};
use crate::icons::Icon;
use crate::theme::{self, p};
use crate::widgets as w;
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, FontId, Key, Modifiers, Rect, Sense, Stroke,
    StrokeKind,
};
use launched_core::model::InstallStatus;

/// Space kept clear at the bottom of scrolling pages.
pub const DOCK_H: f32 = 36.0;
/// Space reserved at the top of every page for the floating top bar.
pub const TOP_PAD: f32 = 72.0;

impl App {
    pub fn open_palette(&mut self) {
        if self.ui.setup.is_some()
            || self.bigpicture
            || !matches!(self.dialog, crate::app::Dialog::None)
        {
            return;
        }
        self.ui.pal_open = true;
        self.ui.pal_q.clear();
        self.ui.pal_sel = 0;
        self.ui.pal_focus = true;
    }

    /// The floating top bar: brand, the tab pill with the search bar in its middle, and the
    /// tools + window controls. It fades into the page instead of ending in a hard edge.
    pub fn top_bar(&mut self, ctx: &egui::Context) {
        let pal = p();
        let screen = ctx.screen_rect();
        let setup = self.ui.setup.is_some();
        let glass = theme::wash(if pal.dark { 0.05 } else { 0.04 });
        let glass2 = theme::wash(if pal.dark { 0.09 } else { 0.075 });
        let top = screen.top();
        let row_y = top + 14.0;
        let ph = 46.0;

        let fade_height = if self.page == Page::Library {
            TOP_PAD
        } else {
            TOP_PAD + 12.0
        };
        let fade_color = if self.page == Page::Home && !setup {
            theme::veil(pal.bg0, 145)
        } else {
            pal.bg0
        };
        // Keep the floating controls legible while allowing Home art behind them.
        egui::Area::new(egui::Id::new("bar_fade"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .interactable(false)
            .show(ctx, |ui| {
                let (r, _) =
                    ui.allocate_exact_size(vec2(screen.width(), fade_height), Sense::hover());
                let solid_to = r.top() + 48.0;
                ui.painter().rect_filled(
                    Rect::from_min_max(r.min, pos2(r.right(), solid_to)),
                    CornerRadius::ZERO,
                    fade_color,
                );
                w::gradient(
                    ui.painter(),
                    Rect::from_min_max(pos2(r.left(), solid_to), r.max),
                    fade_color,
                    fade_color,
                    Color32::TRANSPARENT,
                    Color32::TRANSPARENT,
                );
            });

        egui::Area::new(egui::Id::new("topbar"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let bar = Rect::from_min_size(screen.min, vec2(screen.width(), 70.0));
                ui.allocate_rect(bar, Sense::hover());
                let drag = ui.interact(bar, egui::Id::new("drag"), Sense::click_and_drag());
                if drag.drag_started_by(egui::PointerButton::Primary) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                if drag.double_clicked() {
                    let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!max));
                }
                let pill = |ui: &mut egui::Ui, r: Rect| {
                    ui.painter().rect_filled(r, CornerRadius::same(23), glass);
                    ui.painter().rect_stroke(
                        r,
                        CornerRadius::same(23),
                        Stroke::new(1.0, pal.line),
                        StrokeKind::Inside,
                    );
                };

                // ---- brand
                let tw = ui
                    .painter()
                    .layout_no_wrap("Launched".into(), theme::heading(16.0), pal.text)
                    .size()
                    .x;
                let compact = screen.width() < 900.0;
                let brand_w = if compact {
                    12.0 + 26.0 + 12.0
                } else {
                    12.0 + 26.0 + 10.0 + tw + 18.0
                };
                let brand =
                    Rect::from_min_size(pos2(screen.left() + 22.0, row_y), vec2(brand_w, ph));
                pill(ui, brand);
                let mark = Rect::from_min_size(
                    pos2(brand.left() + 12.0, brand.center().y - 13.0),
                    vec2(26.0, 26.0),
                );
                crate::app::paint_logo(ui.painter(), mark, pal.accent);
                if !compact {
                    ui.painter().text(
                        pos2(mark.right() + 10.0, brand.center().y),
                        Align2::LEFT_CENTER,
                        "Launched",
                        theme::heading(16.0),
                        pal.text,
                    );
                }

                // ---- tools + window controls (right)
                let n_btn = if setup { 3.0 } else { 5.0 };
                let tools_w = 12.0 + 38.0 * n_btn + if setup { 0.0 } else { 13.0 };
                let tools = Rect::from_min_size(
                    pos2(screen.right() - 22.0 - tools_w, row_y),
                    vec2(tools_w, ph),
                );
                pill(ui, tools);
                let mut x = tools.left() + 6.0;
                let cy = tools.center().y;
                let maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                let at_edge = maximized || ctx.input(|i| i.viewport().fullscreen.unwrap_or(false));
                let round_btn = |ui: &mut egui::Ui,
                                 x: &mut f32,
                                 id: &str,
                                 icon: Icon,
                                 tip: &str,
                                 danger: bool|
                 -> bool {
                    let r = Rect::from_center_size(pos2(*x + 19.0, cy), vec2(38.0, 38.0));
                    *x += 38.0;
                    // Close reaches the very corner of the screen when maximised, so a flick
                    // of the mouse into the corner always hits it.
                    let hit = if danger && at_edge {
                        Rect::from_min_max(
                            pos2(r.left(), screen.top()),
                            pos2(screen.right(), r.bottom()),
                        )
                    } else {
                        r
                    };
                    let resp = ui.interact(hit, egui::Id::new(("tb", id)), Sense::click());
                    let t = theme::anim(ctx, resp.id.with("h"), resp.hovered(), 0.12);
                    let rr = r.expand(2.0 * t);
                    ui.painter().circle_filled(
                        rr.center(),
                        rr.width() / 2.0,
                        if danger {
                            theme::with_alpha(pal.danger, (230.0 * t) as u8)
                        } else {
                            theme::with_alpha(glass2, (glass2.a() as f32 * t) as u8)
                        },
                    );
                    let col = if danger && t > 0.5 {
                        Color32::WHITE
                    } else {
                        theme::mix(pal.dim, pal.text, t)
                    };
                    crate::icons::paint(
                        ui.painter(),
                        Rect::from_center_size(r.center(), vec2(17.0, 17.0)),
                        icon,
                        col,
                    );
                    let clicked = resp.clicked();
                    resp.on_hover_text(tip.to_string())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    clicked
                };
                if !setup {
                    let dr = Rect::from_center_size(pos2(x + 19.0, cy), vec2(38.0, 38.0));
                    if round_btn(
                        ui,
                        &mut x,
                        "disc",
                        Icon::Discovery,
                        "Discovery: scan for games",
                        false,
                    ) {
                        self.actions.push(Action::Goto(Page::Discovery));
                    }
                    if !self.review.is_empty() {
                        let bc = pos2(dr.right() - 4.0, dr.top() + 6.0);
                        ui.painter().circle_filled(bc, 8.0, pal.accent);
                        ui.painter().text(
                            bc,
                            Align2::CENTER_CENTER,
                            self.review.len().min(99).to_string(),
                            FontId::proportional(10.0),
                            pal.accent_text,
                        );
                    }
                    if round_btn(ui, &mut x, "bp", Icon::Tv, "Big Picture mode (F10)", false) {
                        self.actions.push(Action::EnterBigPicture);
                    }
                    ui.painter().vline(
                        x + 6.0,
                        (cy - 10.0)..=(cy + 10.0),
                        Stroke::new(1.0, pal.line),
                    );
                    x += 13.0;
                }
                if round_btn(ui, &mut x, "min", Icon::Minimize, "Minimise", false) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                }
                if round_btn(
                    ui,
                    &mut x,
                    "max",
                    if maximized {
                        Icon::Restore
                    } else {
                        Icon::Maximize
                    },
                    if maximized { "Restore" } else { "Maximise" },
                    false,
                ) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!maximized));
                }
                if round_btn(ui, &mut x, "close", Icon::Close, "Close", true) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }

                // ---- scan chip, left of the tools
                let scanning = self
                    .backend
                    .quick_running
                    .load(std::sync::atomic::Ordering::Relaxed)
                    || self.deep_running();
                let mut left_edge = tools.left();
                if scanning && screen.width() > 1100.0 {
                    let label = if self.deep_running() {
                        "Deep scan running".to_string()
                    } else if self.scan_step.is_empty() {
                        "Scanning".to_string()
                    } else {
                        format!(
                            "Scanning: {}",
                            self.scan_step.chars().take(18).collect::<String>()
                        )
                    };
                    let font = FontId::proportional(12.5);
                    let lw = ui
                        .painter()
                        .layout_no_wrap(label.clone(), font.clone(), pal.dim)
                        .size()
                        .x;
                    let r = Rect::from_min_max(
                        pos2(tools.left() - 12.0 - lw - 38.0, cy - 14.0),
                        pos2(tools.left() - 12.0, cy + 14.0),
                    );
                    left_edge = r.left();
                    let resp = ui.interact(r, egui::Id::new("scan_chip"), Sense::click());
                    pill(ui, r);
                    let pulse = if theme::reduced() {
                        1.0
                    } else {
                        0.55 + 0.45 * ((ctx.input(|i| i.time) * 4.0).sin() as f32 * 0.5 + 0.5)
                    };
                    ui.painter().circle_filled(
                        pos2(r.left() + 15.0, r.center().y),
                        4.0,
                        theme::with_alpha(pal.accent, (255.0 * pulse) as u8),
                    );
                    ui.painter().text(
                        pos2(r.left() + 28.0, r.center().y),
                        Align2::LEFT_CENTER,
                        label,
                        font,
                        pal.dim,
                    );
                    ctx.request_repaint_after(std::time::Duration::from_millis(60));
                    if resp.clicked() {
                        self.actions.push(Action::Goto(Page::Discovery));
                    }
                }
                if setup {
                    return;
                }

                // ---- tab pill with the search bar in the middle
                let avail = (left_edge - brand.right() - 48.0).max(220.0);
                let search_w = if avail > 640.0 {
                    150.0
                } else if avail > 560.0 {
                    132.0
                } else if avail > 440.0 {
                    112.0
                } else {
                    84.0
                };
                let tab_w = ((avail - 16.0 - search_w - 8.0) / 4.0).clamp(40.0, 100.0);
                let total = tab_w * 4.0 + search_w + 8.0 + 8.0;
                let mut cx = screen.center().x - total / 2.0;
                // never run under the tools pill or the scan chip
                cx = cx.min(left_edge - 16.0 - total);
                cx = cx.max(brand.right() + 16.0);
                let tabs = Rect::from_min_size(pos2(cx, row_y), vec2(total, ph));
                pill(ui, tabs);
                // slot geometry: Home, Library, [search], Statistics, Settings
                let widths = [tab_w, tab_w, search_w + 8.0, tab_w, tab_w];
                let mut lefts = [0.0_f32; 5];
                let mut acc = tabs.left() + 4.0;
                for (i, wd) in widths.iter().enumerate() {
                    lefts[i] = acc;
                    acc += wd;
                }
                let cur: Option<usize> = match self.page {
                    Page::Home => Some(0),
                    Page::Library | Page::Details(_) => Some(1),
                    Page::Stats | Page::Platforms => Some(3),
                    Page::Settings => Some(4),
                    Page::Discovery => None,
                };
                let ind_on = theme::anim(ctx, egui::Id::new("tab_ind_on"), cur.is_some(), 0.2);
                let target = cur.map(|c| lefts[c]);
                let ind_x = match target {
                    Some(t) => theme::anim_to(ctx, egui::Id::new("tab_ind_x"), t, 0.32),
                    None => theme::anim_to(ctx, egui::Id::new("tab_ind_x"), lefts[0], 0.0),
                };
                let ind = Rect::from_min_size(
                    pos2(ind_x + 4.0, tabs.top() + 4.0),
                    vec2(tab_w - 8.0, ph - 8.0),
                );
                ui.painter().rect_filled(
                    ind,
                    CornerRadius::same(20),
                    theme::with_alpha(pal.text, (255.0 * ind_on) as u8),
                );
                let tab_items: [(usize, &str, Page); 4] = [
                    (0, "Home", Page::Home),
                    (1, "Library", Page::Library),
                    (3, "Statistics", Page::Stats),
                    (4, "Settings", Page::Settings),
                ];
                let on_ink = theme::solid(pal.bg0, 255);
                for (slot, label, pg) in tab_items {
                    let r = Rect::from_min_size(pos2(lefts[slot], tabs.top()), vec2(tab_w, ph));
                    let id = egui::Id::new(("tab", label));
                    let resp = ui.interact(r, id, Sense::click());
                    let hov = theme::anim(ctx, id.with("h"), resp.hovered(), 0.12);
                    let on = cur == Some(slot);
                    let act = theme::anim(ctx, id.with("a"), on, 0.2);
                    let col = theme::mix(theme::mix(pal.dim, pal.text, hov), on_ink, act);
                    ui.painter().text(
                        r.center() + vec2(0.0, -2.0 * hov * (1.0 - act)),
                        Align2::CENTER_CENTER,
                        label,
                        theme::heading(14.5),
                        col,
                    );
                    if resp.clicked() {
                        self.actions.push(Action::Goto(pg));
                    }
                    resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                }

                // search bar
                let sr = Rect::from_min_size(
                    pos2(lefts[2] + 4.0, tabs.top() + 5.0),
                    vec2(search_w, ph - 10.0),
                );
                self.ui.search_rect = Some(sr);
                let sid = egui::Id::new("global_search");
                let sresp = ui.interact(sr, sid, Sense::click());
                let st = theme::anim(ctx, sid.with("h"), sresp.hovered(), 0.14);
                let srr = sr.expand(3.0 * st);
                ui.painter()
                    .rect_filled(srr, CornerRadius::same(19), glass2);
                let active_q = !self.q.is_empty();
                // idle: icon and "Search" sit together in the middle of the pill
                let idle_font = FontId::proportional(13.5);
                let idle_w = ui
                    .painter()
                    .layout_no_wrap("Search".into(), idle_font.clone(), pal.text)
                    .size()
                    .x;
                let group_w = 15.0 + 8.0 + idle_w;
                let icon_x = if active_q {
                    srr.left() + 17.0
                } else {
                    srr.center().x - group_w / 2.0 + 7.5
                };
                crate::icons::paint(
                    ui.painter(),
                    Rect::from_center_size(pos2(icon_x, srr.center().y), vec2(15.0, 15.0)),
                    Icon::Search,
                    theme::mix(pal.faint, pal.text, st),
                );
                let mut cleared = false;
                if active_q {
                    let shown: String = self.q.chars().take(10).collect();
                    ui.painter().text(
                        pos2(srr.left() + 32.0, srr.center().y),
                        Align2::LEFT_CENTER,
                        shown,
                        FontId::proportional(13.0),
                        pal.text,
                    );
                    let cr = Rect::from_center_size(
                        pos2(srr.right() - 14.0, srr.center().y),
                        vec2(20.0, 20.0),
                    );
                    let c = ui.interact(cr, egui::Id::new("clear_search"), Sense::click());
                    crate::icons::paint(
                        ui.painter(),
                        cr.shrink(5.0),
                        Icon::Close,
                        if c.hovered() { pal.text } else { pal.dim },
                    );
                    if c.clicked() {
                        self.q.clear();
                        self.view_dirty = true;
                        cleared = true;
                    }
                } else {
                    ui.painter().text(
                        pos2(icon_x + 15.0 / 2.0 + 8.0, srr.center().y),
                        Align2::LEFT_CENTER,
                        "Search",
                        idle_font,
                        theme::mix(pal.dim, pal.text, st),
                    );
                }
                if sresp.clicked() && !cleared {
                    self.open_palette();
                }
                sresp.on_hover_cursor(egui::CursorIcon::PointingHand);
            });
    }

    /// Games matching the palette query (recent games when the query is empty).
    fn palette_hits(&self) -> Vec<usize> {
        let q = self.ui.pal_q.to_lowercase();
        let tokens: Vec<&str> = q.split_whitespace().collect();
        let mut hits: Vec<(usize, u8)> = Vec::new();
        for (i, g) in self.games.iter().enumerate() {
            if g.hidden
                || !g
                    .installs
                    .iter()
                    .any(|n| n.status == InstallStatus::Confirmed)
            {
                continue;
            }
            if tokens.is_empty() {
                hits.push((i, 0));
                continue;
            }
            let t = g.display_title().to_lowercase();
            if tokens.iter().all(|k| t.contains(k)) {
                let rank = if t.starts_with(tokens[0]) {
                    0
                } else if t.split_whitespace().any(|wd| wd.starts_with(tokens[0])) {
                    1
                } else {
                    2
                };
                hits.push((i, rank));
            }
        }
        if tokens.is_empty() {
            hits.sort_by_key(|(i, _)| std::cmp::Reverse(self.games[*i].last_played));
        } else {
            hits.sort_by(|a, b| {
                a.1.cmp(&b.1).then_with(|| {
                    self.games[a.0]
                        .display_title()
                        .to_lowercase()
                        .cmp(&self.games[b.0].display_title().to_lowercase())
                })
            });
        }
        hits.into_iter().take(6).map(|(i, _)| i).collect()
    }

    pub fn palette(&mut self, ctx: &egui::Context) {
        if !self.ui.pal_open {
            ctx.data_mut(|d| d.remove::<f64>(egui::Id::new("pal_t0")));
            return;
        }
        let pal = p();
        let screen = ctx.screen_rect();
        // 0..1 progress of the reveal out of the search bar, with a small overshoot
        let now = ctx.input(|i| i.time);
        let t0 = ctx.data_mut(|d| *d.get_temp_mut_or_insert_with(egui::Id::new("pal_t0"), || now));
        let lin = if theme::reduced() {
            1.0
        } else {
            (((now - t0) / 0.4) as f32).clamp(0.0, 1.0)
        };
        if lin < 1.0 {
            ctx.request_repaint();
        }
        let back = {
            let u = lin - 1.0;
            1.0 + 2.2 * u * u * u + 1.2 * u * u
        };
        let fade = (lin * 2.0).min(1.0);
        let hits = self.palette_hits();
        if self.ui.pal_sel >= hits.len() {
            self.ui.pal_sel = hits.len().saturating_sub(1);
        }
        // keys first, so egui's own focus handling never sees them
        let (esc, down, up, enter, ctrl_enter, tab) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::Escape),
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::Enter),
                i.consume_key(Modifiers::COMMAND, Key::Enter),
                i.consume_key(Modifiers::NONE, Key::Tab),
            )
        });
        if esc {
            self.ui.pal_open = false;
            return;
        }
        if down && !hits.is_empty() {
            self.ui.pal_sel = (self.ui.pal_sel + 1) % hits.len();
        }
        if up && !hits.is_empty() {
            self.ui.pal_sel = (self.ui.pal_sel + hits.len() - 1) % hits.len();
        }

        // scrim: swallows clicks outside the panel and closes on click
        let scrim = egui::Area::new(egui::Id::new("pal_scrim"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter().rect_filled(
                    r,
                    CornerRadius::ZERO,
                    Color32::from_black_alpha(((if pal.dark { 120.0 } else { 70.0 }) * fade) as u8),
                );
                resp
            })
            .inner;

        let width = 560.0_f32.min(screen.width() - 40.0);
        let top = 14.0;
        let mut play: Option<i64> = None;
        let mut open: Option<i64> = None;
        let mut inside = Rect::NOTHING;
        egui::Area::new(egui::Id::new("pal_panel"))
            .order(egui::Order::Foreground)
            .fixed_pos(pos2(screen.center().x - width / 2.0, top))
            .show(ctx, |ui| {
                // grow out of the search bar: the clip opens from its rect to the full card
                let pill = self.ui.search_rect.unwrap_or_else(|| {
                    Rect::from_center_size(pos2(screen.center().x, 37.0), vec2(120.0, 36.0))
                });
                let est_h = 46.0 + 12.0 + hits.len().max(1) as f32 * 54.0 + 40.0;
                let full = Rect::from_min_size(
                    pos2(screen.center().x - width / 2.0, top),
                    vec2(width, est_h + 20.0),
                );
                let clip = Rect::from_min_max(
                    pill.min + (full.min - pill.min) * back,
                    pill.max + (full.max - pill.max) * back,
                );
                ui.set_clip_rect(clip.intersect(ui.clip_rect()));
                ui.set_opacity(fade);
                egui::Frame::new()
                    .fill(theme::solid(pal.bg2, 244))
                    .stroke(Stroke::new(1.0, pal.line))
                    .corner_radius(CornerRadius::same(24))
                    .shadow(egui::epaint::Shadow {
                        offset: [0, 24],
                        blur: 60,
                        spread: 0,
                        color: Color32::from_black_alpha(if pal.dark { 150 } else { 60 }),
                    })
                    .show(ui, |ui| {
                        ui.set_width(width);
                        ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                        // input
                        let mut q = self.ui.pal_q.clone();
                        let te = egui::TextEdit::singleline(&mut q)
                            .id(egui::Id::new("pal_input"))
                            .hint_text(egui::RichText::new("Search your library").color(pal.faint))
                            .font(FontId::proportional(18.0))
                            .frame(false)
                            .desired_width(width - 44.0)
                            .vertical_align(egui::Align::Center)
                            .margin(vec2(22.0, 0.0));
                        // a fixed 54px row so the text sits centred above the divider
                        let (row, _) = ui.allocate_exact_size(vec2(width, 54.0), Sense::hover());
                        let mut row_ui = ui.new_child(egui::UiBuilder::new().max_rect(row));
                        let out = te.min_size(row.size()).show(&mut row_ui);
                        let resp = out.response.clone();
                        if self.ui.pal_focus || !resp.has_focus() {
                            resp.request_focus();
                            self.ui.pal_focus = false;
                        }
                        // muted completion of the best match, e.g. "cri" + "mson Citadel 1"
                        if !q.is_empty() {
                            if let Some(&gi) = hits.first() {
                                let title = self.games[gi].display_title();
                                if title.to_lowercase().starts_with(&q.to_lowercase()) {
                                    let rest: String =
                                        title.chars().skip(q.chars().count()).collect();
                                    let font = FontId::proportional(18.0);
                                    let gx = out.galley_pos.x + out.galley.size().x;
                                    ui.painter().text(
                                        pos2(gx, out.galley_pos.y + out.galley.size().y / 2.0),
                                        Align2::LEFT_CENTER,
                                        rest,
                                        font,
                                        pal.faint,
                                    );
                                }
                            }
                        }
                        if q != self.ui.pal_q {
                            self.ui.pal_q = q;
                            self.ui.pal_sel = 0;
                        }
                        ui.painter().hline(
                            ui.min_rect().x_range(),
                            row.bottom(),
                            Stroke::new(1.0, pal.line),
                        );
                        ui.add_space(6.0);
                        if hits.is_empty() {
                            ui.add_space(14.0);
                            ui.vertical_centered(|ui| {
                                ui.label(w::dim("No games match that."));
                            });
                            ui.add_space(14.0);
                        }
                        for (n, gi) in hits.iter().enumerate() {
                            let g = self.games[*gi].clone();
                            let (rect, rresp) =
                                ui.allocate_exact_size(vec2(width, 54.0), Sense::click());
                            let sel = n == self.ui.pal_sel;
                            if rresp.hovered() && ctx.input(|i| i.pointer.delta().length() > 0.0) {
                                self.ui.pal_sel = n;
                            }
                            let inner = rect.shrink2(vec2(8.0, 1.0));
                            if sel {
                                ui.painter().rect_filled(
                                    inner,
                                    CornerRadius::same(10),
                                    Color32::from_rgba_unmultiplied(127, 127, 160, 42),
                                );
                            }
                            let th = Rect::from_min_size(
                                pos2(inner.left() + 10.0, inner.top() + 6.0),
                                vec2(29.0, 42.0),
                            );
                            match self.thumb(ctx, &g) {
                                Some(a) => w::image_cover(ui.painter(), th, &a, 1.0, 4, 0.3),
                                None => {
                                    w::placeholder_cover(ui.painter(), th, g.display_title(), 4)
                                }
                            }
                            ui.painter().text(
                                pos2(th.right() + 14.0, inner.center().y - 9.0),
                                Align2::LEFT_CENTER,
                                g.display_title(),
                                theme::heading(15.0),
                                pal.text,
                            );
                            let sub = format!(
                                "{} · {}",
                                g.primary_platform().label(),
                                super::pages::common::playtime_label(&g)
                            );
                            ui.painter().text(
                                pos2(th.right() + 14.0, inner.center().y + 10.0),
                                Align2::LEFT_CENTER,
                                sub,
                                FontId::proportional(12.0),
                                pal.dim,
                            );
                            // muted "Play" on every row, as in the design
                            let chip = Rect::from_center_size(
                                pos2(inner.right() - 38.0, inner.center().y),
                                vec2(56.0, 28.0),
                            );
                            let cresp = ui.interact(
                                chip,
                                egui::Id::new(("pal_play", g.id)),
                                Sense::click(),
                            );
                            ui.painter().text(
                                pos2(inner.right() - 14.0, inner.center().y),
                                Align2::RIGHT_CENTER,
                                "Play",
                                FontId::proportional(12.0),
                                if cresp.hovered() { pal.text } else { pal.faint },
                            );
                            if cresp.clicked() && g.is_available() {
                                play = Some(g.id);
                            } else if rresp.clicked() {
                                open = Some(g.id);
                            }
                            if sel && enter {
                                if g.is_available() {
                                    play = Some(g.id);
                                } else {
                                    open = Some(g.id);
                                }
                            }
                            if sel && tab {
                                open = Some(g.id);
                            }
                        }
                        ui.add_space(6.0);
                        let foot = ui.allocate_exact_size(vec2(width, 34.0), Sense::hover()).0;
                        ui.painter()
                            .hline(foot.x_range(), foot.top(), Stroke::new(1.0, pal.line));
                        ui.painter().text(
                            pos2(foot.left() + 22.0, foot.center().y),
                            Align2::LEFT_CENTER,
                            "Enter to play      Tab for details      Esc to close",
                            FontId::proportional(11.5),
                            pal.faint,
                        );
                    });
                inside = ui.min_rect();
            });
        if ctrl_enter {
            self.q = self.ui.pal_q.clone();
            self.view_dirty = true;
            self.ui.pal_open = false;
            self.actions.push(Action::Goto(Page::Library));
            return;
        }
        if let Some(id) = play {
            self.ui.pal_open = false;
            self.actions.push(Action::Play(id));
        } else if let Some(id) = open {
            self.ui.pal_open = false;
            self.actions.push(Action::Goto(Page::Details(id)));
        } else if scrim.clicked()
            && ctx
                .pointer_interact_pos()
                .is_some_and(|pt| !inside.contains(pt))
        {
            self.ui.pal_open = false;
        }
    }
}
