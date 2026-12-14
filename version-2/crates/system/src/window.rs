//! Remembering the window's size and position.
//!
//! All values are physical pixels on the virtual desktop. The app feeds every move and
//! resize to a [`Tracker`], saves [`Tracker::placement`] when the window closes (as JSON, in a
//! store key of its own, not inside the settings object the interface rewrites), and at the
//! next start passes it through [`restore`] with the monitors' work areas before showing the
//! window. A saved place that is no longer on any monitor is dropped.

use serde::{Deserialize, Serialize};

/// Where the window was, and whether it was maximised. `x`/`y`/`width`/`height` are always
/// the normal (restored) rectangle, so a maximised window comes back maximised on the same
/// monitor and un-maximises to where it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placement {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    #[serde(default)]
    pub maximized: bool,
}

/// A rectangle on the virtual desktop (a monitor's work area).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Rect {
    fn right(&self) -> i64 {
        self.x as i64 + self.width as i64
    }
    fn bottom(&self) -> i64 {
        self.y as i64 + self.height as i64
    }
    fn overlap(&self, o: &Rect) -> (i64, i64) {
        let w = self.right().min(o.right()) - (self.x as i64).max(o.x as i64);
        let h = self.bottom().min(o.bottom()) - (self.y as i64).max(o.y as i64);
        (w.max(0), h.max(0))
    }
}

/// Windows parks minimised windows near (-32000, -32000); such positions are never saved.
const PARKED: i32 = -30_000;
/// How much of the top of the window must be on a monitor for the user to grab it.
const GRAB_W: i64 = 120;
const GRAB_H: i64 = 32;

impl Placement {
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn from_json(text: &str) -> Option<Placement> {
        serde_json::from_str(text).ok()
    }

    fn rect(&self) -> Rect {
        Rect {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        }
    }
}

/// The saved placement adjusted to the monitors there are now, or `None` to use the
/// default size and position. The window is kept at least `min` (width, height) and no
/// bigger than the monitor it lands on, and must keep its title bar on a monitor.
pub fn restore(saved: &Placement, work_areas: &[Rect], min: (u32, u32)) -> Option<Placement> {
    if saved.x <= PARKED || saved.y <= PARKED || saved.width == 0 || saved.height == 0 {
        return None;
    }
    let mut p = *saved;
    p.width = p.width.max(min.0);
    p.height = p.height.max(min.1);
    // the monitor that holds most of the window
    let r = p.rect();
    let (best, area) = work_areas
        .iter()
        .map(|m| {
            let (w, h) = r.overlap(m);
            (m, w * h)
        })
        .max_by_key(|(_, a)| *a)?;
    if area == 0 {
        return None;
    }
    // shrink to fit that monitor, never below the minimum
    p.width = p.width.min(best.width).max(min.0);
    p.height = p.height.min(best.height).max(min.1);
    // the title bar must still be reachable on some monitor
    let bar = Rect {
        x: p.x,
        y: p.y,
        width: p.width,
        height: (GRAB_H as u32).min(p.height),
    };
    let grabbable = work_areas.iter().any(|m| {
        let (w, h) = bar.overlap(m);
        w >= GRAB_W.min(p.width as i64) && h >= GRAB_H.min(p.height as i64) / 2
    });
    grabbable.then_some(p)
}

/// One observation of the window, taken on a move or resize.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Observed {
    /// Outer position.
    pub x: i32,
    pub y: i32,
    /// Inner (client) size, as the window is created with.
    pub width: u32,
    pub height: u32,
    pub minimized: bool,
    pub maximized: bool,
    /// Hidden in the tray.
    pub hidden: bool,
}

/// Keeps the last normal rectangle and whether the window is maximised.
#[derive(Debug, Clone, Default)]
pub struct Tracker {
    normal: Option<Placement>,
    maximized: bool,
}

impl Tracker {
    /// Starts from what was saved (or nothing), so a window that is never moved still saves
    /// its old place.
    pub fn new(saved: Option<Placement>) -> Tracker {
        Tracker {
            normal: saved,
            maximized: saved.is_some_and(|p| p.maximized),
        }
    }

    pub fn observe(&mut self, o: Observed) {
        if o.minimized || o.hidden {
            return;
        }
        self.maximized = o.maximized;
        if o.maximized || o.x <= PARKED || o.y <= PARKED || o.width == 0 || o.height == 0 {
            return;
        }
        self.normal = Some(Placement {
            x: o.x,
            y: o.y,
            width: o.width,
            height: o.height,
            maximized: false,
        });
    }

    /// What to save, if the window has ever had a normal place.
    pub fn placement(&self) -> Option<Placement> {
        self.normal.map(|p| Placement {
            maximized: self.maximized,
            ..p
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: (u32, u32) = (1060, 560);

    fn mon(x: i32, y: i32, w: u32, h: u32) -> Rect {
        Rect {
            x,
            y,
            width: w,
            height: h,
        }
    }

    fn at(x: i32, y: i32, w: u32, h: u32) -> Placement {
        Placement {
            x,
            y,
            width: w,
            height: h,
            maximized: false,
        }
    }

    #[test]
    fn json_round_trip_and_old_shape() {
        let p = Placement {
            maximized: true,
            ..at(10, 20, 1400, 900)
        };
        assert_eq!(Placement::from_json(&p.to_json()), Some(p));
        assert_eq!(
            Placement::from_json(r#"{"x":1,"y":2,"width":1200,"height":700}"#),
            Some(at(1, 2, 1200, 700))
        );
        assert_eq!(Placement::from_json("nonsense"), None);
    }

    #[test]
    fn visible_place_is_kept() {
        let monitors = [mon(0, 0, 2560, 1400)];
        let p = at(100, 80, 1400, 900);
        assert_eq!(restore(&p, &monitors, MIN), Some(p));
    }

    #[test]
    fn place_on_a_monitor_that_is_gone_is_dropped() {
        // saved on a second monitor to the right, which is no longer connected
        let p = at(2700, 100, 1400, 900);
        assert_eq!(restore(&p, &[mon(0, 0, 2560, 1400)], MIN), None);
        // with it connected again it is kept
        let two = [mon(0, 0, 2560, 1400), mon(2560, 0, 1920, 1040)];
        assert_eq!(restore(&p, &two, MIN), Some(p));
    }

    #[test]
    fn monitors_left_of_and_above_the_main_one_work() {
        let monitors = [mon(0, 0, 1920, 1040), mon(-1920, -200, 1920, 1040)];
        let p = at(-1800, -150, 1200, 800);
        assert_eq!(restore(&p, &monitors, MIN), Some(p));
    }

    #[test]
    fn title_bar_off_screen_is_dropped() {
        // only the bottom of the window is on the monitor; the title bar is above it
        let p = at(100, -700, 1400, 900);
        assert_eq!(restore(&p, &[mon(0, 0, 1920, 1040)], MIN), None);
    }

    #[test]
    fn too_big_and_too_small_are_fixed() {
        let monitors = [mon(0, 0, 1280, 680)];
        let big = restore(&at(0, 0, 3000, 2000), &monitors, MIN).unwrap();
        assert_eq!((big.width, big.height), (1280, 680));
        let small = restore(&at(10, 10, 300, 200), &monitors, MIN).unwrap();
        assert_eq!((small.width, small.height), MIN);
    }

    #[test]
    fn parked_or_empty_is_ignored() {
        let monitors = [mon(0, 0, 1920, 1040)];
        assert_eq!(
            restore(&at(-32000, -32000, 1200, 800), &monitors, MIN),
            None
        );
        assert_eq!(restore(&at(10, 10, 0, 800), &monitors, MIN), None);
        assert_eq!(restore(&at(10, 10, 1200, 800), &[], MIN), None);
    }

    #[test]
    fn tracker_keeps_the_normal_rect_while_maximised_or_minimised() {
        let mut t = Tracker::new(None);
        assert_eq!(t.placement(), None);
        let normal = Observed {
            x: 50,
            y: 60,
            width: 1300,
            height: 800,
            minimized: false,
            maximized: false,
            hidden: false,
        };
        t.observe(normal);
        t.observe(Observed {
            x: -8,
            y: -8,
            width: 2576,
            height: 1416,
            maximized: true,
            ..normal
        });
        assert_eq!(
            t.placement(),
            Some(Placement {
                maximized: true,
                ..at(50, 60, 1300, 800)
            })
        );
        // minimising does not forget that it was maximised
        t.observe(Observed {
            x: -32000,
            y: -32000,
            minimized: true,
            maximized: false,
            ..normal
        });
        assert!(t.placement().unwrap().maximized);
        t.observe(normal);
        assert_eq!(t.placement(), Some(at(50, 60, 1300, 800)));
    }

    #[test]
    fn tracker_starts_from_the_saved_place() {
        let saved = Placement {
            maximized: true,
            ..at(1, 2, 1200, 700)
        };
        assert_eq!(Tracker::new(Some(saved)).placement(), Some(saved));
    }
}
