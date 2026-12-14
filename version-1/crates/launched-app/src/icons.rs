//! Vector icons drawn with the painter (crisp at any DPI, no font or image assets).

use eframe::egui::{pos2, vec2, Color32, Painter, Pos2, Rect, Shape, Stroke};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[allow(dead_code)] // the glyph set is kept complete
pub enum Icon {
    Home,
    Library,
    Platforms,
    Discovery,
    Stats,
    Settings,
    Play,
    Star,
    StarFilled,
    Search,
    Folder,
    Close,
    Minimize,
    Maximize,
    Restore,
    Grid,
    List,
    Compact,
    Plus,
    Check,
    Gamepad,
    Pause,
    Stop,
    Back,
    Refresh,
    Eye,
    Trash,
    Edit,
    Clock,
    Drive,
    Chevron,
    Tv,
    Warn,
}

fn pts(r: Rect, v: &[(f32, f32)]) -> Vec<Pos2> {
    v.iter()
        .map(|(x, y)| pos2(r.left() + x * r.width(), r.top() + y * r.height()))
        .collect()
}

/// Draws `icon` inside `rect` (a square region) with the given colour.
pub fn paint(p: &Painter, rect: Rect, icon: Icon, color: Color32) {
    let r = Rect::from_center_size(
        rect.center(),
        vec2(
            rect.width().min(rect.height()),
            rect.width().min(rect.height()),
        ),
    );
    let w = (r.width() / 11.0).clamp(1.3, 2.2);
    let s = Stroke::new(w, color);
    let line = |a: (f32, f32), b: (f32, f32)| {
        let v = pts(r, &[a, b]);
        p.line_segment([v[0], v[1]], s);
    };
    let poly = |v: &[(f32, f32)], closed: bool| {
        let mut v = pts(r, v);
        if closed {
            v.push(v[0]);
        }
        p.add(Shape::line(v, s));
    };
    let fill_poly = |v: &[(f32, f32)]| {
        p.add(Shape::convex_polygon(pts(r, v), color, Stroke::NONE));
    };
    let circle = |c: (f32, f32), rad: f32, fill: bool| {
        let c = pts(r, &[c])[0];
        if fill {
            p.circle_filled(c, rad * r.width(), color);
        } else {
            p.circle_stroke(c, rad * r.width(), s);
        }
    };
    match icon {
        Icon::Home => {
            poly(&[(0.12, 0.5), (0.5, 0.14), (0.88, 0.5)], false);
            poly(
                &[(0.24, 0.44), (0.24, 0.86), (0.76, 0.86), (0.76, 0.44)],
                false,
            );
            poly(
                &[(0.42, 0.86), (0.42, 0.6), (0.58, 0.6), (0.58, 0.86)],
                false,
            );
        }
        Icon::Library => {
            for i in 0..3 {
                let x = 0.16 + i as f32 * 0.27;
                poly(
                    &[(x, 0.16), (x + 0.2, 0.16), (x + 0.2, 0.84), (x, 0.84)],
                    true,
                );
            }
        }
        Icon::Platforms => {
            for (x, y) in [(0.16, 0.16), (0.56, 0.16), (0.16, 0.56), (0.56, 0.56)] {
                poly(
                    &[(x, y), (x + 0.28, y), (x + 0.28, y + 0.28), (x, y + 0.28)],
                    true,
                );
            }
        }
        Icon::Discovery => {
            circle((0.44, 0.44), 0.26, false);
            line((0.64, 0.64), (0.86, 0.86));
            line((0.44, 0.32), (0.44, 0.56));
            line((0.32, 0.44), (0.56, 0.44));
        }
        Icon::Stats => {
            for (x, h) in [(0.16, 0.34), (0.42, 0.6), (0.68, 0.46)] {
                poly(
                    &[
                        (x, 0.84),
                        (x, 0.84 - h),
                        (x + 0.16, 0.84 - h),
                        (x + 0.16, 0.84),
                    ],
                    true,
                );
            }
        }
        Icon::Settings => {
            for (y, x) in [(0.25, 0.65), (0.5, 0.35), (0.75, 0.6)] {
                line((0.14, y), (0.86, y));
                circle((x, y), 0.09, true);
            }
        }
        Icon::Play => fill_poly(&[(0.28, 0.14), (0.28, 0.86), (0.84, 0.5)]),
        Icon::Star | Icon::StarFilled => {
            let mut v = Vec::new();
            for i in 0..10 {
                let a = std::f32::consts::PI * 2.0 * i as f32 / 10.0 - std::f32::consts::FRAC_PI_2;
                let rad = if i % 2 == 0 { 0.42 } else { 0.18 };
                v.push((0.5 + rad * a.cos(), 0.54 + rad * a.sin()));
            }
            if icon == Icon::StarFilled {
                p.add(Shape::convex_polygon(pts(r, &v), color, s));
            } else {
                poly(&v, true);
            }
        }
        Icon::Search => {
            circle((0.44, 0.44), 0.28, false);
            line((0.66, 0.66), (0.88, 0.88));
        }
        Icon::Folder => {
            poly(
                &[
                    (0.1, 0.26),
                    (0.4, 0.26),
                    (0.48, 0.36),
                    (0.9, 0.36),
                    (0.9, 0.8),
                    (0.1, 0.8),
                ],
                true,
            );
        }
        Icon::Close => {
            line((0.22, 0.22), (0.78, 0.78));
            line((0.78, 0.22), (0.22, 0.78));
        }
        Icon::Minimize => line((0.2, 0.55), (0.8, 0.55)),
        Icon::Maximize => poly(&[(0.2, 0.2), (0.8, 0.2), (0.8, 0.8), (0.2, 0.8)], true),
        Icon::Restore => {
            poly(&[(0.2, 0.34), (0.66, 0.34), (0.66, 0.8), (0.2, 0.8)], true);
            poly(
                &[
                    (0.34, 0.34),
                    (0.34, 0.2),
                    (0.8, 0.2),
                    (0.8, 0.66),
                    (0.66, 0.66),
                ],
                false,
            );
        }
        Icon::Grid => {
            for (x, y) in [(0.14, 0.14), (0.54, 0.14), (0.14, 0.54), (0.54, 0.54)] {
                poly(
                    &[(x, y), (x + 0.32, y), (x + 0.32, y + 0.32), (x, y + 0.32)],
                    true,
                );
            }
        }
        Icon::List => {
            for y in [0.24, 0.5, 0.76] {
                circle((0.16, y), 0.05, true);
                line((0.3, y), (0.88, y));
            }
        }
        Icon::Compact => {
            for y in [0.2, 0.4, 0.6, 0.8] {
                line((0.14, y), (0.86, y));
            }
        }
        Icon::Plus => {
            line((0.5, 0.18), (0.5, 0.82));
            line((0.18, 0.5), (0.82, 0.5));
        }
        Icon::Check => poly(&[(0.2, 0.54), (0.42, 0.74), (0.8, 0.28)], false),
        Icon::Gamepad => {
            poly(
                &[
                    (0.1, 0.4),
                    (0.24, 0.28),
                    (0.76, 0.28),
                    (0.9, 0.4),
                    (0.9, 0.72),
                    (0.76, 0.72),
                    (0.66, 0.58),
                    (0.34, 0.58),
                    (0.24, 0.72),
                    (0.1, 0.72),
                ],
                true,
            );
            line((0.3, 0.38), (0.3, 0.52));
            line((0.23, 0.45), (0.37, 0.45));
            circle((0.68, 0.42), 0.04, true);
            circle((0.78, 0.5), 0.04, true);
        }
        Icon::Pause => {
            fill_poly(&[(0.24, 0.16), (0.4, 0.16), (0.4, 0.84), (0.24, 0.84)]);
            fill_poly(&[(0.6, 0.16), (0.76, 0.16), (0.76, 0.84), (0.6, 0.84)]);
        }
        Icon::Stop => fill_poly(&[(0.2, 0.2), (0.8, 0.2), (0.8, 0.8), (0.2, 0.8)]),
        Icon::Back => {
            line((0.8, 0.5), (0.2, 0.5));
            poly(&[(0.44, 0.26), (0.2, 0.5), (0.44, 0.74)], false);
        }
        Icon::Refresh => {
            let c = pts(r, &[(0.5, 0.5)])[0];
            let rad = 0.32 * r.width();
            let mut v = Vec::new();
            for i in 0..=22 {
                let a = -0.4 + (i as f32 / 22.0) * 5.0;
                v.push(c + vec2(a.cos(), a.sin()) * rad);
            }
            p.add(Shape::line(v, s));
            fill_poly(&[(0.74, 0.12), (0.88, 0.4), (0.6, 0.36)]);
        }
        Icon::Eye => {
            poly(
                &[
                    (0.08, 0.5),
                    (0.3, 0.3),
                    (0.5, 0.24),
                    (0.7, 0.3),
                    (0.92, 0.5),
                    (0.7, 0.7),
                    (0.5, 0.76),
                    (0.3, 0.7),
                ],
                true,
            );
            circle((0.5, 0.5), 0.1, true);
        }
        Icon::Trash => {
            line((0.16, 0.26), (0.84, 0.26));
            poly(
                &[(0.36, 0.26), (0.36, 0.14), (0.64, 0.14), (0.64, 0.26)],
                false,
            );
            poly(
                &[(0.24, 0.26), (0.28, 0.88), (0.72, 0.88), (0.76, 0.26)],
                false,
            );
        }
        Icon::Edit => {
            poly(
                &[
                    (0.16, 0.84),
                    (0.2, 0.62),
                    (0.66, 0.16),
                    (0.84, 0.34),
                    (0.38, 0.8),
                ],
                true,
            );
            line((0.56, 0.26), (0.74, 0.44));
        }
        Icon::Clock => {
            circle((0.5, 0.5), 0.36, false);
            line((0.5, 0.5), (0.5, 0.26));
            line((0.5, 0.5), (0.66, 0.58));
        }
        Icon::Drive => {
            poly(
                &[
                    (0.1, 0.4),
                    (0.24, 0.2),
                    (0.76, 0.2),
                    (0.9, 0.4),
                    (0.9, 0.78),
                    (0.1, 0.78),
                ],
                true,
            );
            line((0.1, 0.52), (0.9, 0.52));
            circle((0.76, 0.66), 0.04, true);
        }
        Icon::Chevron => poly(&[(0.34, 0.2), (0.7, 0.5), (0.34, 0.8)], false),
        Icon::Tv => {
            poly(
                &[(0.08, 0.2), (0.92, 0.2), (0.92, 0.68), (0.08, 0.68)],
                true,
            );
            line((0.3, 0.84), (0.7, 0.84));
            line((0.5, 0.68), (0.5, 0.84));
        }
        Icon::Warn => {
            poly(&[(0.5, 0.12), (0.92, 0.84), (0.08, 0.84)], true);
            line((0.5, 0.4), (0.5, 0.6));
            circle((0.5, 0.72), 0.03, true);
        }
    }
}
