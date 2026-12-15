//! Finds installed games on a Windows PC.
//!
//! [`scan`] reads launcher records (Steam, Epic, GOG, Xbox, Ubisoft, EA, Battle.net, Rockstar,
//! Riot, Amazon, itch.io), ROM libraries (RetroBat and standalone emulators) and looks for
//! standalone games in uninstall records, shortcuts and game folders, optionally walking whole
//! drives. It only reads: nothing found is ever started, changed or deleted, and no network is used.
//!
//! Work runs on a few background-priority threads (low CPU and disk priority) and reuses a
//! [`ScanCache`] from the previous run so repeated scans stay cheap.

mod cache;
mod classify;
mod dedup;
mod detect;
pub mod env;
mod lnk;
mod model;
mod pool;
mod size;
pub mod sys;
mod titles;
mod util;
mod vdf;

pub use cache::ScanCache;
pub use detect::emulators::EmulatorConfig;
pub use detect::steam::steam_folder;
pub use env::Env;
pub use model::{dir_key, Install, Launch, LaunchKind, Platform, SizeSource, Source};

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, Ordering};
use std::time::Instant;

/// Results at or above this confidence can go straight into the library.
pub const CONFIRM_THRESHOLD: f32 = 0.70;
/// Results between this and [`CONFIRM_THRESHOLD`] should be offered for review.
/// Nothing below it is returned.
pub const REVIEW_THRESHOLD: f32 = 0.40;

/// What to scan and how.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ScanOptions {
    /// Platforms to look for; empty means all.
    pub platforms: Vec<Platform>,
    /// Drive roots that drive-based discovery may touch (`D:\`); empty means every local drive.
    pub drives: Vec<PathBuf>,
    /// Folders the user keeps games in: their sub-folders are classified and loose ROMs found.
    pub folders: Vec<PathBuf>,
    /// Folders whose contents must never be reported.
    pub exclusions: Vec<PathBuf>,
    /// Walk entire drives for standalone games (slow the first time, cached afterwards).
    pub deep: bool,
    /// Where the deep walk starts; empty means the drives above.
    pub deep_roots: Vec<PathBuf>,
    /// Emulators the user set up by hand.
    pub emulators: Vec<EmulatorConfig>,
    /// Measure folder sizes the launcher does not report.
    pub measure_sizes: bool,
    /// Measured sizes younger than this are reused without walking the folder again.
    pub size_max_age_days: u32,
    /// Worker threads; 0 picks a small number based on the CPU.
    pub threads: usize,
    /// Run workers at background priority (low CPU and disk priority).
    pub background: bool,
}

impl Default for ScanOptions {
    fn default() -> Self {
        ScanOptions {
            platforms: Vec::new(),
            drives: Vec::new(),
            folders: Vec::new(),
            exclusions: Vec::new(),
            deep: false,
            deep_roots: Vec::new(),
            emulators: Vec::new(),
            measure_sizes: true,
            size_max_age_days: 7,
            threads: 0,
            background: true,
        }
    }
}

impl ScanOptions {
    pub(crate) fn wants(&self, p: Platform) -> bool {
        self.platforms.is_empty() || self.platforms.contains(&p)
    }

    pub(crate) fn worker_count(&self) -> usize {
        if self.threads > 0 {
            return self.threads;
        }
        let cpus = std::thread::available_parallelism().map_or(2, |n| n.get());
        // leave most of the machine to the user; disks rarely gain from more than four readers
        (cpus / 2).clamp(1, 4)
    }
}

/// Phases reported by [`ScanControl::progress`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    Idle,
    Launchers,
    Drives,
    Sizes,
    Done,
}

/// Shared between the scanning thread and the UI: cancel, and read progress at any time.
#[derive(Debug, Default)]
pub struct ScanControl {
    cancel: AtomicBool,
    phase: AtomicU8,
    steps_total: AtomicU64,
    steps_done: AtomicU64,
    dirs_visited: AtomicU64,
    found: AtomicU64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub phase: Phase,
    /// Units of work in the current phase (detectors, top-level folders, sizes).
    pub steps_total: u64,
    pub steps_done: u64,
    /// Folders looked at by the drive walk so far.
    pub dirs_visited: u64,
    /// Candidates found so far (before duplicates are merged).
    pub found: u64,
}

impl ScanControl {
    pub fn new() -> ScanControl {
        ScanControl::default()
    }

    /// Asks a running scan to stop soon; it returns what it found so far.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    pub fn progress(&self) -> Progress {
        let phase = match self.phase.load(Ordering::Relaxed) {
            1 => Phase::Launchers,
            2 => Phase::Drives,
            3 => Phase::Sizes,
            4 => Phase::Done,
            _ => Phase::Idle,
        };
        Progress {
            phase,
            steps_total: self.steps_total.load(Ordering::Relaxed),
            steps_done: self.steps_done.load(Ordering::Relaxed),
            dirs_visited: self.dirs_visited.load(Ordering::Relaxed),
            found: self.found.load(Ordering::Relaxed),
        }
    }

    fn start_phase(&self, p: Phase, steps: usize) {
        self.phase.store(p as u8, Ordering::Relaxed);
        self.steps_total.store(steps as u64, Ordering::Relaxed);
        self.steps_done.store(0, Ordering::Relaxed);
    }

    pub(crate) fn step(&self) {
        self.steps_done.fetch_add(1, Ordering::Relaxed);
    }

    pub(crate) fn visited(&self, n: u64) {
        self.dirs_visited.fetch_add(n, Ordering::Relaxed);
    }

    pub(crate) fn add_found(&self, n: usize) {
        self.found.fetch_add(n as u64, Ordering::Relaxed);
    }
}

/// Timing and outcome of one detector.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DetectorStat {
    pub name: String,
    pub found: usize,
    pub millis: u64,
    /// The detector hit a bug and was skipped (its results are missing).
    pub failed: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScanStats {
    pub millis: u64,
    pub detectors: Vec<DetectorStat>,
    pub dirs_visited: u64,
    pub verdicts_reused: u64,
    pub sizes_measured: usize,
    pub sizes_reused: usize,
    /// Candidates dropped as duplicates of another result.
    pub duplicates_merged: usize,
}

#[derive(Debug, Clone)]
pub struct ScanReport {
    /// Every install found, sorted by platform then title.
    pub installs: Vec<Install>,
    /// Pass this to the next scan (and persist it with [`ScanCache::to_json`]).
    pub cache: ScanCache,
    pub stats: ScanStats,
    /// `true` when [`ScanControl::cancel`] stopped the scan early.
    pub cancelled: bool,
}

/// Scans this PC. Blocks until done; call it from a worker thread.
pub fn scan(opts: &ScanOptions, cache: ScanCache) -> ScanReport {
    scan_with(&Env::system(), opts, cache, &ScanControl::new())
}

/// [`scan`] with an explicit environment (tests, other folders) and a control handle for
/// cancelling and progress.
pub fn scan_with(
    env: &Env,
    opts: &ScanOptions,
    cache: ScanCache,
    control: &ScanControl,
) -> ScanReport {
    let started = Instant::now();
    let mut env = env.clone();
    if !opts.drives.is_empty() {
        let wanted: HashSet<String> = opts.drives.iter().map(|d| dir_key(d)).collect();
        env.drives.retain(|d| wanted.contains(&dir_key(d)));
    }
    let live = cache::Live::new(cache);
    let workers = opts.worker_count();
    let cx = detect::Ctx {
        env: &env,
        opts,
        cache: &live,
        control,
    };

    // 1. launcher records, ROM libraries and the cheap standalone sources, in parallel
    let detectors = detect::all(opts);
    control.start_phase(Phase::Launchers, detectors.len());
    let runs = pool::run(detectors, workers, opts.background, |(name, f)| {
        let t = Instant::now();
        let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&cx)));
        control.step();
        let (found, failed) = match found {
            Ok(v) => (v, false),
            Err(_) => (Vec::new(), true),
        };
        control.add_found(found.len());
        let stat = DetectorStat {
            name: name.to_string(),
            found: found.len(),
            millis: t.elapsed().as_millis() as u64,
            failed,
        };
        (stat, found)
    });
    let mut stats = ScanStats::default();
    let mut all: Vec<Install> = Vec::new();
    for (stat, found) in runs {
        stats.detectors.push(stat);
        all.extend(found);
    }

    // 2. optional walk of whole drives, skipping folders already explained
    let walked = opts.deep && opts.wants(Platform::Standalone) && !control.is_cancelled();
    if walked {
        let t = Instant::now();
        let known: HashSet<String> = all
            .iter()
            .filter_map(|i| i.install_dir.as_deref().map(dir_key))
            .collect();
        let roots = if opts.deep_roots.is_empty() {
            env.drives.clone()
        } else {
            opts.deep_roots.clone()
        };
        let found = detect::deep::walk(&cx, &roots, &known, workers, |n| {
            control.start_phase(Phase::Drives, n)
        });
        stats.detectors.push(DetectorStat {
            name: "deep".into(),
            found: found.len(),
            millis: t.elapsed().as_millis() as u64,
            failed: false,
        });
        all.extend(found);
    }

    // 3. merge what several methods found, drop exclusions and weak candidates
    let before = all.len();
    let mut installs = dedup::merge(all, &opts.exclusions);
    stats.duplicates_merged = before - installs.len();

    // 4. sizes the launchers did not report
    if opts.measure_sizes && !control.is_cancelled() {
        let max_age = opts.size_max_age_days as i64 * 24 * 3600;
        let todo: Vec<usize> = (0..installs.len())
            .filter(|&i| {
                installs[i].size_bytes.is_none()
                    && installs[i]
                        .install_dir
                        .as_deref()
                        .is_some_and(|d| d.is_dir())
            })
            .collect();
        control.start_phase(Phase::Sizes, todo.len());
        let dirs: Vec<(usize, PathBuf)> = todo
            .iter()
            .map(|&i| (i, installs[i].install_dir.clone().unwrap()))
            .collect();
        let measured = pool::run(dirs, workers, opts.background, |(i, dir)| {
            let r = match live.size(&dir, max_age) {
                Some(b) => Some((b, true)),
                None => size::dir_size(&dir, &control.cancel).map(|b| {
                    live.put_size(&dir, b);
                    (b, false)
                }),
            };
            control.step();
            (i, r)
        });
        for (i, r) in measured {
            if let Some((bytes, reused)) = r {
                if reused {
                    stats.sizes_reused += 1;
                } else {
                    stats.sizes_measured += 1;
                }
                let inst = &mut installs[i];
                inst.size_bytes = Some(bytes);
                inst.size_source = Some(SizeSource::Measured);
            }
        }
    }

    let keep_sizes: HashSet<String> = installs
        .iter()
        .filter(|i| i.size_source == Some(SizeSource::Measured))
        .filter_map(|i| i.install_dir.as_deref().map(dir_key))
        .collect();
    let cancelled = control.is_cancelled();
    stats.verdicts_reused = live.hits.load(Ordering::Relaxed);
    stats.dirs_visited = control.progress().dirs_visited;
    let cache = live.finish(
        walked && !cancelled && opts.deep_roots.is_empty(),
        &keep_sizes,
    );
    control.start_phase(Phase::Done, 0);
    stats.millis = started.elapsed().as_millis() as u64;
    ScanReport {
        installs,
        cache,
        stats,
        cancelled,
    }
}
