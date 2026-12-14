//! The Launched logo: one fixed piece of geometry (a white diagonal "L" stem over a split-gradient
//! base) whose colours follow the accent. Gradients are generated here as explicit colours, so no
//! renderer needs CSS `color-mix` or `var()`. The same code produces the SVG text, the in-app
//! raster (drawn at the exact pixel size, so it is sharp at any DPI) and the application icon.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub fn mix(self, other: Self, amount: f32) -> Self {
        let t = amount.clamp(0.0, 1.0);
        let blend = |a: u8, b: u8| (a as f32 * (1.0 - t) + b as f32 * t).round() as u8;
        Self {
            r: blend(self.r, other.r),
            g: blend(self.g, other.g),
            b: blend(self.b, other.b),
        }
    }

    pub fn hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    /// Parses `#RRGGBB`, `RRGGBB`, `#RGB` or `RGB`.
    pub fn parse_hex(s: &str) -> Option<Rgb> {
        let h = s.trim().trim_start_matches('#');
        if !h.is_ascii() {
            return None;
        }
        let v = |i: usize, n: usize| u8::from_str_radix(&h[i..i + n], 16).ok();
        match h.len() {
            6 => Some(Rgb {
                r: v(0, 2)?,
                g: v(2, 2)?,
                b: v(4, 2)?,
            }),
            3 => Some(Rgb {
                r: v(0, 1)? * 17,
                g: v(1, 1)? * 17,
                b: v(2, 1)? * 17,
            }),
            _ => None,
        }
    }
}

pub struct LogoPalette {
    pub accent: String,
    pub dark: String,
    pub light: String,
}

pub fn logo_palette(accent: Rgb) -> LogoPalette {
    let black = Rgb { r: 0, g: 0, b: 0 };
    let white = Rgb {
        r: 255,
        g: 255,
        b: 255,
    };
    LogoPalette {
        accent: accent.hex(),
        dark: accent.mix(black, 0.45).hex(),
        light: accent.mix(white, 0.25).hex(),
    }
}

const WHITE_A: Rgb = Rgb {
    r: 0xFF,
    g: 0xFF,
    b: 0xFF,
};
const WHITE_B: Rgb = Rgb {
    r: 0xD5,
    g: 0xD7,
    b: 0xE9,
};
/// Fill of the rounded-square background variant.
pub const BACKGROUND: Rgb = Rgb {
    r: 0x0B,
    g: 0x0D,
    b: 0x13,
};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Part {
    Upper,
    Lower,
    White,
}

/// `objectBoundingBox` linear gradient: x1,y1 → x2,y2 as fractions of the shape's bounds.
#[derive(Clone, Copy)]
struct Grad {
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
}

pub struct Shape {
    pub part: Part,
    pub points: Vec<[f32; 2]>,
    bounds: [f32; 4],
    grad: Grad,
}

fn quad(out: &mut Vec<[f32; 2]>, p0: [f32; 2], c: [f32; 2], p1: [f32; 2]) {
    const N: usize = 16;
    for i in 1..=N {
        let t = i as f32 / N as f32;
        let u = 1.0 - t;
        out.push([
            u * u * p0[0] + 2.0 * u * t * c[0] + t * t * p1[0],
            u * u * p0[1] + 2.0 * u * t * c[1] + t * t * p1[1],
        ]);
    }
}

fn finish(part: Part, points: Vec<[f32; 2]>, grad: Grad) -> Shape {
    let mut b = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for p in &points {
        b[0] = b[0].min(p[0]);
        b[1] = b[1].min(p[1]);
        b[2] = b[2].max(p[0]);
        b[3] = b[3].max(p[1]);
    }
    Shape {
        part,
        points,
        bounds: b,
        grad,
    }
}

/// The three paths of the logo in paint order (upper facet, lower facet, white stem), in a
/// 256 × 256 coordinate space.
pub fn shapes() -> Vec<Shape> {
    // M105 144 H213 Q220 144 215 151 L181 195 Q178 199 171 199 H87 Z
    let mut upper = vec![[105.0, 144.0], [213.0, 144.0]];
    quad(&mut upper, [213.0, 144.0], [220.0, 144.0], [215.0, 151.0]);
    upper.push([181.0, 195.0]);
    quad(&mut upper, [181.0, 195.0], [178.0, 199.0], [171.0, 199.0]);
    upper.push([87.0, 199.0]);

    // M87 199 L213 144 Q220 144 215 151 L181 195 Q178 199 171 199 Z
    let mut lower = vec![[87.0, 199.0], [213.0, 144.0]];
    quad(&mut lower, [213.0, 144.0], [220.0, 144.0], [215.0, 151.0]);
    lower.push([181.0, 195.0]);
    quad(&mut lower, [181.0, 195.0], [178.0, 199.0], [171.0, 199.0]);

    // M105 57 H148 Q155 57 152 65 L87 199 H44 Q36 199 40 191 L98 64 Q101 57 105 57 Z
    let mut white = vec![[105.0, 57.0], [148.0, 57.0]];
    quad(&mut white, [148.0, 57.0], [155.0, 57.0], [152.0, 65.0]);
    white.push([87.0, 199.0]);
    white.push([44.0, 199.0]);
    quad(&mut white, [44.0, 199.0], [36.0, 199.0], [40.0, 191.0]);
    white.push([98.0, 64.0]);
    quad(&mut white, [98.0, 64.0], [101.0, 57.0], [105.0, 57.0]);
    white.pop(); // closing point equals the first

    vec![
        finish(
            Part::Upper,
            upper,
            Grad {
                x1: 0.0,
                y1: 0.0,
                x2: 1.0,
                y2: 0.3,
            },
        ),
        finish(
            Part::Lower,
            lower,
            Grad {
                x1: 0.0,
                y1: 0.0,
                x2: 1.0,
                y2: 0.2,
            },
        ),
        finish(
            Part::White,
            white,
            Grad {
                x1: 0.0,
                y1: 0.0,
                x2: 0.8,
                y2: 1.0,
            },
        ),
    ]
}

/// The two end colours of a part's gradient for this accent.
fn stops(part: Part, accent: Rgb) -> (Rgb, Rgb) {
    let p = logo_palette(accent);
    let dark = Rgb::parse_hex(&p.dark).unwrap_or(accent);
    let light = Rgb::parse_hex(&p.light).unwrap_or(accent);
    match part {
        Part::Upper => (dark, accent),
        Part::Lower => (accent, light),
        Part::White => (WHITE_A, WHITE_B),
    }
}

impl Shape {
    fn contains(&self, x: f32, y: f32) -> bool {
        let [x0, y0, x1, y1] = self.bounds;
        if x < x0 || x > x1 || y < y0 || y > y1 {
            return false;
        }
        let mut inside = false;
        let n = self.points.len();
        let mut j = n - 1;
        for i in 0..n {
            let (a, b) = (self.points[i], self.points[j]);
            if (a[1] > y) != (b[1] > y) && x < (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]) + a[0] {
                inside = !inside;
            }
            j = i;
        }
        inside
    }

    fn color_at(&self, x: f32, y: f32, ends: (Rgb, Rgb)) -> [f32; 3] {
        let [x0, y0, x1, y1] = self.bounds;
        let (u, v) = ((x - x0) / (x1 - x0), (y - y0) / (y1 - y0));
        let g = self.grad;
        let (dx, dy) = (g.x2 - g.x1, g.y2 - g.y1);
        let t = (((u - g.x1) * dx + (v - g.y1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
        let (a, b) = ends;
        [
            a.r as f32 + (b.r as f32 - a.r as f32) * t,
            a.g as f32 + (b.g as f32 - a.g as f32) * t,
            a.b as f32 + (b.b as f32 - a.b as f32) * t,
        ]
    }
}

fn rrect_contains(x: f32, y: f32) -> bool {
    // 8..248 square with 56 radius corners
    let (lo, hi, r) = (8.0, 248.0, 56.0);
    if x < lo || x > hi || y < lo || y > hi {
        return false;
    }
    let cx = x.clamp(lo + r, hi - r);
    let cy = y.clamp(lo + r, hi - r);
    (x - cx).powi(2) + (y - cy).powi(2) <= r * r
}

/// Renders the logo to straight-alpha RGBA, `px` × `px`. The transparent variant is cropped to
/// the glyph (28..228); the background variant is the full 256 square on a dark rounded tile.
pub fn render_rgba(px: u32, accent: Rgb, background: bool) -> Vec<u8> {
    let (origin, span) = if background {
        (0.0, 256.0)
    } else {
        (28.0, 200.0)
    };
    let shapes = shapes();
    let ends: Vec<(Rgb, Rgb)> = shapes.iter().map(|s| stops(s.part, accent)).collect();
    let ss = if px >= 96 { 3 } else { 5 };
    let mut out = vec![0u8; (px * px * 4) as usize];
    for y in 0..px {
        for x in 0..px {
            let (mut r, mut g, mut b, mut a) = (0.0f32, 0.0, 0.0, 0.0);
            for sy in 0..ss {
                for sx in 0..ss {
                    let fx = origin + (x as f32 + (sx as f32 + 0.5) / ss as f32) / px as f32 * span;
                    let fy = origin + (y as f32 + (sy as f32 + 0.5) / ss as f32) / px as f32 * span;
                    let mut col: Option<[f32; 3]> = None;
                    for (s, e) in shapes.iter().zip(&ends).rev() {
                        if s.contains(fx, fy) {
                            col = Some(s.color_at(fx, fy, *e));
                            break;
                        }
                    }
                    if col.is_none() && background && rrect_contains(fx, fy) {
                        col = Some([
                            BACKGROUND.r as f32,
                            BACKGROUND.g as f32,
                            BACKGROUND.b as f32,
                        ]);
                    }
                    if let Some(c) = col {
                        r += c[0];
                        g += c[1];
                        b += c[2];
                        a += 1.0;
                    }
                }
            }
            if a > 0.0 {
                let i = ((y * px + x) * 4) as usize;
                let n = (ss * ss) as f32;
                out[i] = (r / a).round() as u8;
                out[i + 1] = (g / a).round() as u8;
                out[i + 2] = (b / a).round() as u8;
                out[i + 3] = (a / n * 255.0).round() as u8;
            }
        }
    }
    out
}

fn path_d(points: &[[f32; 2]]) -> String {
    let mut d = String::new();
    for (i, p) in points.iter().enumerate() {
        d.push_str(&format!(
            "{}{:.2} {:.2} ",
            if i == 0 { "M" } else { "L" },
            p[0],
            p[1]
        ));
    }
    d.push('Z');
    d
}

/// The logo as standalone SVG text with explicit colours (no CSS variables, no `color-mix`),
/// so any SVG renderer draws it identically. `background` adds the dark rounded square.
pub fn svg(accent: Rgb, background: bool) -> String {
    let view = if background {
        "0 0 256 256"
    } else {
        "28 28 200 200"
    };
    let mut s =
        format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"{view}\">\n  <defs>\n");
    let all = shapes();
    for sh in &all {
        let (a, b) = stops(sh.part, accent);
        let g = sh.grad;
        s.push_str(&format!(
            "    <linearGradient id=\"g{:?}\" x1=\"{}%\" y1=\"{}%\" x2=\"{}%\" y2=\"{}%\"><stop offset=\"0%\" stop-color=\"{}\"/><stop offset=\"100%\" stop-color=\"{}\"/></linearGradient>\n",
            sh.part,
            g.x1 * 100.0,
            g.y1 * 100.0,
            g.x2 * 100.0,
            g.y2 * 100.0,
            a.hex(),
            b.hex()
        ));
    }
    s.push_str("  </defs>\n");
    if background {
        s.push_str(&format!(
            "  <rect x=\"8\" y=\"8\" width=\"240\" height=\"240\" rx=\"56\" fill=\"{}\"/>\n",
            BACKGROUND.hex()
        ));
    }
    for sh in &all {
        s.push_str(&format!(
            "  <path d=\"{}\" fill=\"url(#g{:?})\"/>\n",
            path_d(&sh.points),
            sh.part
        ));
    }
    s.push_str("</svg>\n");
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(px: u32, accent: Rgb, x: u32, y: u32) -> [u8; 4] {
        let img = render_rgba(px, accent, true);
        let i = ((y * px + x) * 4) as usize;
        [img[i], img[i + 1], img[i + 2], img[i + 3]]
    }

    #[test]
    fn hex_parsing() {
        assert_eq!(
            Rgb::parse_hex("#8754F5"),
            Some(Rgb {
                r: 0x87,
                g: 0x54,
                b: 0xF5
            })
        );
        assert_eq!(
            Rgb::parse_hex("f80"),
            Some(Rgb {
                r: 255,
                g: 0x88,
                b: 0
            })
        );
        assert_eq!(Rgb::parse_hex("#12345"), None);
        assert_eq!(Rgb::parse_hex("zzzzzz"), None);
    }

    #[test]
    fn derived_shades() {
        let p = logo_palette(Rgb::parse_hex("#8754F5").unwrap());
        assert_eq!(p.accent, "#8754F5");
        assert_eq!(p.dark, "#4A2E87");
        assert_eq!(p.light, "#A57FF8");
    }

    #[test]
    fn every_accent_keeps_the_split_and_the_white_stem() {
        for hex in [
            "#8754F5", "#3B82F6", "#EF4444", "#22C55E", "#F97316", "#EC4899", "#123456",
        ] {
            let acc = Rgb::parse_hex(hex).unwrap();
            // the stem stays white
            let stem = sample(256, acc, 100, 100);
            assert!(
                stem[0] > 200 && stem[1] > 200 && stem[2] > 200,
                "{hex} stem {stem:?}"
            );
            // upper facet is the darker gradient, lower facet the lighter
            let upper = sample(256, acc, 140, 165);
            let lower = sample(256, acc, 190, 165);
            let lum = |c: [u8; 4]| c[0] as u32 * 3 + c[1] as u32 * 6 + c[2] as u32;
            assert!(
                lum(lower) > lum(upper),
                "{hex} lower {lower:?} upper {upper:?}"
            );
            assert_eq!(upper[3], 255);
        }
    }

    #[test]
    fn svg_has_explicit_colours_only() {
        let s = svg(Rgb::parse_hex("#8754F5").unwrap(), true);
        assert!(!s.contains("color-mix") && !s.contains("var("));
        assert!(s.contains("#4A2E87") && s.contains("#A57FF8") && s.contains("<rect"));
        assert!(!svg(Rgb::parse_hex("#8754F5").unwrap(), false).contains("<rect"));
    }
}
