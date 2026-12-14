//! Deep filesystem scan: bounded, pausable, cancellable, loop-safe, cached.
//! Never opens, runs or modifies anything it finds.

use crate::classify;
use crate::config::ScanSpeed;
use crate::db::{dir_key, Db};
use crate::detect::is_excluded;
use crate::model::*;
use crate::util;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct ScanControl {
    pub cancel: AtomicBool,
    pub pause: AtomicBool,
}

impl ScanControl {
    pub fn new() -> Arc<ScanControl> {
        Arc::new(ScanControl::default())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanState {
    Idle,
    Running,
    Paused,
    Finished,
    Cancelled,
}

/// Live progress, readable from the UI thread at any time.
pub struct Progress {
    pub state: Mutex<ScanState>,
    pub current_root: Mutex<String>,
    pub current_dir: Mutex<String>,
    pub dirs_scanned: AtomicU64,
    pub found: AtomicU64,
    pub cache_hits: AtomicU64,
    pub units_total: AtomicUsize,
    pub units_done: AtomicUsize,
    started: Mutex<Option<Instant>>,
    paused_for: Mutex<Duration>,
    pause_started: Mutex<Option<Instant>>,
}

impl Progress {
    pub fn new() -> Arc<Progress> {
        Arc::new(Progress {
            state: Mutex::new(ScanState::Idle),
            current_root: Mutex::new(String::new()),
            current_dir: Mutex::new(String::new()),
            dirs_scanned: AtomicU64::new(0),
            found: AtomicU64::new(0),
            cache_hits: AtomicU64::new(0),
            units_total: AtomicUsize::new(0),
            units_done: AtomicUsize::new(0),
            started: Mutex::new(None),
            paused_for: Mutex::new(Duration::ZERO),
            pause_started: Mutex::new(None),
        })
    }

    pub fn reset(&self) {
        *self.state.lock() = ScanState::Running;
        *self.current_root.lock() = String::new();
        *self.current_dir.lock() = String::new();
        self.dirs_scanned.store(0, Ordering::Relaxed);
        self.found.store(0, Ordering::Relaxed);
        self.cache_hits.store(0, Ordering::Relaxed);
        self.units_total.store(0, Ordering::Relaxed);
        self.units_done.store(0, Ordering::Relaxed);
        *self.started.lock() = Some(Instant::now());
        *self.paused_for.lock() = Duration::ZERO;
        *self.pause_started.lock() = None;
    }

    pub fn elapsed(&self) -> Duration {
        let Some(s) = *self.started.lock() else {
            return Duration::ZERO;
        };
        let paused = *self.paused_for.lock()
            + self
                .pause_started
                .lock()
                .map_or(Duration::ZERO, |p| p.elapsed());
        s.elapsed().saturating_sub(paused)
    }

    pub fn fraction(&self) -> f32 {
        let t = self.units_total.load(Ordering::Relaxed);
        if t == 0 {
            return 0.0;
        }
        (self.units_done.load(Ordering::Relaxed) as f32 / t as f32).clamp(0.0, 1.0)
    }

    /// Rough estimate based on how many top-level folders are finished; `None` until
    /// there is enough signal to be useful.
    pub fn eta(&self) -> Option<Duration> {
        let f = self.fraction();
        let el = self.elapsed();
        if f < 0.05 || el < Duration::from_secs(3) || f >= 1.0 {
            return None;
        }
        Some(Duration::from_secs_f32(el.as_secs_f32() * (1.0 - f) / f))
    }

    fn set_paused(&self, p: bool) {
        let mut st = self.state.lock();
        if p && *st == ScanState::Running {
            *st = ScanState::Paused;
            *self.pause_started.lock() = Some(Instant::now());
        } else if !p && *st == ScanState::Paused {
            *st = ScanState::Running;
            if let Some(s) = self.pause_started.lock().take() {
                *self.paused_for.lock() += s.elapsed();
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct DeepScanConfig {
    pub roots: Vec<PathBuf>,
    pub exclusions: Vec<PathBuf>,
    pub speed: ScanSpeed,
    pub db_path: Option<PathBuf>,
    /// Directories already known to be games (their insides are not scanned again).
    pub known_dirs: Vec<PathBuf>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ScanSummary {
    pub dirs_scanned: u64,
    pub found: u64,
    pub cancelled: bool,
}

#[derive(Serialize, Deserialize)]
struct CachedVerdict {
    title: String,
    exe: Option<PathBuf>,
    /// Classifier revision; verdicts from older rules are recomputed.
    #[serde(default)]
    v: u32,
}

const VERDICT_REV: u32 = 2;

const SKIP_DIR_NAMES: &[&str] = &[
    "$recycle.bin",
    "system volume information",
    "windows",
    "windowsapps",
    "node_modules",
    ".git",
    ".svn",
    "steamapps",
    "$windows.~bt",
    "$windows.~ws",
    "recovery",
    "config.msi",
    "msocache",
    "perflogs",
    "winsxs",
    "__pycache__",
    ".cache",
    ".cargo",
    ".rustup",
    ".gradle",
    ".m2",
    ".npm",
    ".nuget",
    "site-packages",
];

fn has_candidate_marker(entries: &[(String, bool)]) -> bool {
    entries.iter().any(|(n, is_dir)| {
        if *is_dir {
            matches!(
                n.as_str(),
                "bin" | "bin64" | "x64" | "win64" | "binaries" | "game" | "bin_x64"
            ) || n.ends_with("_data")
        } else {
            n.ends_with(".exe")
        }
    })
}

struct Ctx<'a> {
    cfg: &'a DeepScanConfig,
    ctl: &'a ScanControl,
    prog: &'a Progress,
    sink: &'a (dyn Fn(Discovered) + Sync),
    db: Option<Mutex<Db>>,
    known: std::collections::HashSet<String>,
}

fn wait_if_paused(ctx: &Ctx) -> bool {
    loop {
        if ctx.ctl.cancel.load(Ordering::Relaxed) {
            return false;
        }
        if !ctx.ctl.pause.load(Ordering::Relaxed) {
            ctx.prog.set_paused(false);
            return true;
        }
        ctx.prog.set_paused(true);
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn scan_dir_tree(ctx: &Ctx, start: &Path) {
    let mut stack: Vec<PathBuf> = vec![start.to_path_buf()];
    let mut ticks = 0u32;
    while let Some(dir) = stack.pop() {
        if !wait_if_paused(ctx) {
            return;
        }
        if classify::is_blocked_path(&dir) || is_excluded(&dir, &ctx.cfg.exclusions) {
            continue;
        }
        let n = ctx.prog.dirs_scanned.fetch_add(1, Ordering::Relaxed);
        if n.is_multiple_of(16) {
            *ctx.prog.current_dir.lock() = dir.to_string_lossy().into_owned();
        }
        ticks += 1;
        if ticks.is_multiple_of(32) {
            let p = ctx.cfg.speed.pause();
            if !p.is_zero() {
                std::thread::sleep(p);
            }
        }
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        }; // access denied etc: skip quietly
        let mut names: Vec<(String, bool)> = Vec::new();
        let mut children: Vec<PathBuf> = Vec::new();
        for e in rd.flatten() {
            let Ok(md) = e.metadata() else { continue };
            let is_dir = md.is_dir();
            if is_dir && util::is_reparse(&md) {
                continue; // junctions/symlinks: never followed, so no loops
            }
            let lname = e.file_name().to_string_lossy().to_lowercase();
            if is_dir {
                if SKIP_DIR_NAMES.contains(&lname.as_str()) {
                    continue;
                }
                children.push(e.path());
            }
            names.push((lname, is_dir));
        }
        let key = dir_key(&dir);
        if ctx.known.contains(&key) {
            continue; // a platform already told us this is a game
        }
        let mut is_game_root = false;
        if has_candidate_marker(&names) {
            let mtime = util::mtime_secs(&dir);
            let cached = ctx
                .db
                .as_ref()
                .and_then(|d| d.lock().cache_get(&key).ok().flatten());
            let hit = cached.and_then(|(m, score, payload)| {
                if m != mtime {
                    return None;
                }
                let c: CachedVerdict = serde_json::from_str(&payload).ok()?;
                (c.v == VERDICT_REV).then_some((score, c.title, c.exe))
            });
            let verdict: Option<(f32, String, Option<PathBuf>)> = match hit {
                Some(h) => {
                    ctx.prog.cache_hits.fetch_add(1, Ordering::Relaxed);
                    Some(h)
                }
                None => {
                    let v = classify::classify_dir(&dir);
                    let (score, title, exe) = match &v {
                        Some(v) => (v.score, v.title.clone(), v.exe.clone()),
                        None => (0.0, String::new(), None),
                    };
                    if let Some(db) = &ctx.db {
                        let payload = serde_json::to_string(&CachedVerdict {
                            title: title.clone(),
                            exe: exe.clone(),
                            v: VERDICT_REV,
                        })
                        .unwrap_or_default();
                        let _ = db.lock().cache_put(&key, mtime, score, &payload);
                    }
                    v.map(|v| (v.score, v.title, v.exe))
                }
            };
            if let Some((score, title, Some(exe))) = verdict {
                if score >= REVIEW_THRESHOLD {
                    let mut d = Discovered::new(
                        Platform::Standalone,
                        title,
                        Launch::Exe(exe.clone()),
                        "deep-scan",
                    );
                    d.exe = Some(exe);
                    d.install_dir = Some(dir.clone());
                    d.confidence = score;
                    d.installed_at = util::ctime_secs(&dir);
                    ctx.prog.found.fetch_add(1, Ordering::Relaxed);
                    (ctx.sink)(d);
                    is_game_root = true;
                }
            }
        }
        if !is_game_root {
            stack.extend(children);
        }
    }
}

/// Runs a deep scan to completion (blocking). Call from a worker thread.
pub fn deep_scan(
    cfg: &DeepScanConfig,
    ctl: &ScanControl,
    prog: &Progress,
    sink: &(dyn Fn(Discovered) + Sync),
) -> ScanSummary {
    prog.reset();
    // Deduplicate roots: drop any root that lies inside another root.
    let mut roots: Vec<PathBuf> = cfg.roots.iter().filter(|r| r.is_dir()).cloned().collect();
    roots.sort_by_key(|r| dir_key(r).len());
    let mut kept: Vec<PathBuf> = Vec::new();
    for r in roots {
        let k = dir_key(&r);
        if !kept.iter().any(|p| {
            let pk = dir_key(p);
            k == pk || k.starts_with(&format!("{}\\", pk.trim_end_matches('\\')))
        }) {
            kept.push(r);
        }
    }
    // Work units: immediate children of each root (so workers share the load), plus the roots themselves.
    let mut units: Vec<(PathBuf, String)> = Vec::new();
    for r in &kept {
        let label = r.to_string_lossy().into_owned();
        units.push((r.clone(), label.clone())); // root-level files (non-recursive handled below)
        if let Ok(rd) = std::fs::read_dir(r) {
            for e in rd.flatten() {
                if let Ok(md) = e.metadata() {
                    if md.is_dir() && !util::is_reparse(&md) {
                        units.push((e.path(), label.clone()));
                    }
                }
            }
        }
    }
    prog.units_total
        .store(units.len().max(1), Ordering::Relaxed);

    let ctx = Ctx {
        cfg,
        ctl,
        prog,
        sink,
        db: cfg
            .db_path
            .as_ref()
            .and_then(|p| Db::open(p).ok())
            .map(Mutex::new),
        known: cfg.known_dirs.iter().map(|p| dir_key(p)).collect(),
    };
    let queue = Mutex::new(units.into_iter().rev().collect::<Vec<_>>());
    let workers = cfg.speed.workers().max(1);
    std::thread::scope(|s| {
        for _ in 0..workers {
            s.spawn(|| loop {
                if ctl.cancel.load(Ordering::Relaxed) {
                    return;
                }
                let Some((unit, root_label)) = queue.lock().pop() else {
                    return;
                };
                *prog.current_root.lock() = root_label.clone();
                // A root itself is scanned shallowly (only its own entries) to avoid re-walking its children.
                if kept.iter().any(|r| dir_key(r) == dir_key(&unit)) {
                    scan_single_dir(&ctx, &unit);
                } else {
                    scan_dir_tree(&ctx, &unit);
                }
                prog.units_done.fetch_add(1, Ordering::Relaxed);
            });
        }
    });
    let cancelled = ctl.cancel.load(Ordering::Relaxed);
    *prog.state.lock() = if cancelled {
        ScanState::Cancelled
    } else {
        ScanState::Finished
    };
    ScanSummary {
        dirs_scanned: prog.dirs_scanned.load(Ordering::Relaxed),
        found: prog.found.load(Ordering::Relaxed),
        cancelled,
    }
}

/// Examine just the root directory (the children are separate work units).
fn scan_single_dir(ctx: &Ctx, dir: &Path) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let names: Vec<(String, bool)> = rd
        .flatten()
        .filter_map(|e| {
            e.metadata()
                .ok()
                .map(|m| (e.file_name().to_string_lossy().to_lowercase(), m.is_dir()))
        })
        .collect();
    if !has_candidate_marker(&names)
        || classify::is_blocked_path(dir)
        || is_excluded(dir, &ctx.cfg.exclusions)
    {
        return;
    }
    if let Some(v) = classify::classify_dir(dir) {
        if v.score >= REVIEW_THRESHOLD {
            if let Some(exe) = v.exe.clone() {
                let mut d = Discovered::new(
                    Platform::Standalone,
                    v.title,
                    Launch::Exe(exe.clone()),
                    "deep-scan",
                );
                d.exe = Some(exe);
                d.install_dir = Some(dir.to_path_buf());
                d.confidence = v.score;
                ctx.prog.found.fetch_add(1, Ordering::Relaxed);
                (ctx.sink)(d);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex as StdMutex;

    fn touch(p: &Path, n: usize) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, vec![0u8; n]).unwrap();
    }

    fn build_tree(root: &Path) {
        // a Unity game two levels down, an app, an installer-only dir, and a nested non-game
        let g = root.join("Stuff").join("Fun").join("Space Quest");
        touch(&g.join("SpaceQuest.exe"), 3000);
        touch(&g.join("UnityPlayer.dll"), 10);
        touch(&g.join("SpaceQuest_Data").join("a"), 10);
        touch(&root.join("Tools").join("Hexer").join("hexer.exe"), 3000);
        touch(&root.join("Junk").join("setup.exe"), 3000);
        // game inside a game folder must not be reported twice
        touch(&g.join("Mods").join("Inner").join("inner.exe"), 100);
    }

    fn run(cfg: &DeepScanConfig, ctl: &ScanControl) -> (ScanSummary, Vec<Discovered>) {
        let found = StdMutex::new(Vec::new());
        let prog = Progress::new();
        let s = deep_scan(cfg, ctl, &prog, &|d| found.lock().unwrap().push(d));
        (s, found.into_inner().unwrap())
    }

    fn cfg(root: &Path) -> DeepScanConfig {
        DeepScanConfig {
            roots: vec![root.to_path_buf()],
            exclusions: vec![],
            speed: ScanSpeed::High,
            db_path: None,
            known_dirs: vec![],
        }
    }

    #[test]
    fn finds_only_the_game() {
        let t = crate::testutil::tmp().unwrap();
        build_tree(t.path());
        let (s, found) = run(&cfg(t.path()), &ScanControl::default());
        assert!(!s.cancelled);
        let confirmed: Vec<_> = found
            .iter()
            .filter(|d| d.confidence >= CONFIRM_THRESHOLD)
            .collect();
        assert_eq!(confirmed.len(), 1, "{found:?}");
        assert_eq!(confirmed[0].title, "Space Quest");
        assert!(found.iter().all(|d| !d
            .install_dir
            .as_ref()
            .unwrap()
            .to_string_lossy()
            .contains("Inner")));
    }

    #[test]
    fn respects_exclusions() {
        let t = crate::testutil::tmp().unwrap();
        build_tree(t.path());
        let mut c = cfg(t.path());
        c.exclusions = vec![t.path().join("Stuff")];
        let (_, found) = run(&c, &ScanControl::default());
        assert!(found.iter().all(|d| d.confidence < CONFIRM_THRESHOLD));
    }

    #[test]
    fn cancel_stops_immediately() {
        let t = crate::testutil::tmp().unwrap();
        build_tree(t.path());
        let ctl = ScanControl::default();
        ctl.cancel.store(true, Ordering::Relaxed);
        let (s, found) = run(&cfg(t.path()), &ctl);
        assert!(s.cancelled);
        assert!(found.is_empty());
    }

    #[test]
    fn overlapping_roots_scanned_once() {
        let t = crate::testutil::tmp().unwrap();
        build_tree(t.path());
        let mut c = cfg(t.path());
        c.roots.push(t.path().join("Stuff"));
        let (_, found) = run(&c, &ScanControl::default());
        assert_eq!(found.iter().filter(|d| d.title == "Space Quest").count(), 1);
    }

    #[test]
    fn cache_is_used_on_second_run() {
        let t = crate::testutil::tmp().unwrap();
        build_tree(t.path());
        let dbp = t.path().join("c.db");
        Db::open(&dbp).unwrap();
        let mut c = cfg(&t.path().join("Stuff"));
        c.db_path = Some(dbp);
        let prog = Progress::new();
        let ctl = ScanControl::default();
        deep_scan(&c, &ctl, &prog, &|_| {});
        assert_eq!(prog.cache_hits.load(Ordering::Relaxed), 0);
        deep_scan(&c, &ctl, &prog, &|_| {});
        assert!(prog.cache_hits.load(Ordering::Relaxed) > 0);
    }

    #[test]
    fn junction_loops_do_not_hang() {
        let t = crate::testutil::tmp().unwrap();
        build_tree(t.path());
        let loop_dir = t.path().join("Stuff").join("loop");
        // create a directory junction pointing back at the root (needs no admin rights)
        let ok = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(&loop_dir)
            .arg(t.path())
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        let (s, found) = run(&cfg(t.path()), &ScanControl::default());
        assert!(!s.cancelled);
        assert!(
            found.iter().filter(|d| d.title == "Space Quest").count() == 1,
            "ok={ok}"
        );
    }
}
