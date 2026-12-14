//! Cheap background monitoring: filesystem notifications on library folders and a
//! drive-mount poll. Both only emit "something changed" signals; the app then runs
//! a quick reconcile. No continuous full-drive scanning.

use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchSignal {
    /// Files appeared/disappeared in a library folder or manifest folder.
    LibraryChanged,
    /// A drive was mounted or unmounted.
    DrivesChanged,
}

pub struct Watcher_ {
    stop: Arc<AtomicBool>,
    _watcher: Option<RecommendedWatcher>,
}

impl Drop for Watcher_ {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn drive_mask() -> u32 {
    unsafe { windows_sys::Win32::Storage::FileSystem::GetLogicalDrives() }
}

/// Folders worth watching: manifests and library roots that exist right now.
pub fn watch_targets(extra: &[PathBuf]) -> Vec<(PathBuf, RecursiveMode)> {
    let mut v: Vec<(PathBuf, RecursiveMode)> = Vec::new();
    let epic = crate::detect::epic::manifests_dir();
    if epic.is_dir() {
        v.push((epic, RecursiveMode::NonRecursive));
    }
    let drives: Vec<PathBuf> = crate::util::scannable_drives()
        .into_iter()
        .map(|d| d.root)
        .collect();
    for lib in crate::detect::find_steam_libraries(&drives) {
        let apps = lib.join("steamapps");
        if apps.is_dir() {
            v.push((apps, RecursiveMode::NonRecursive));
        }
    }
    for d in &drives {
        for f in [
            "XboxGames",
            "Games",
            "GOG Games",
            "Epic Games",
            "Riot Games",
            "Program Files\\EA Games",
        ] {
            let p = d.join(f);
            if p.is_dir() {
                v.push((p, RecursiveMode::NonRecursive));
            }
        }
    }
    for e in extra {
        if e.is_dir() {
            v.push((e.clone(), RecursiveMode::NonRecursive));
        }
    }
    v
}

/// Starts monitoring; `on_signal` is invoked from a background thread (debounced).
pub fn start(
    extra: Vec<PathBuf>,
    on_signal: impl Fn(WatchSignal) + Send + Sync + 'static,
) -> Watcher_ {
    let stop = Arc::new(AtomicBool::new(false));
    let on_signal = Arc::new(on_signal);
    let pending = Arc::new(parking_lot::Mutex::new(None::<Instant>));

    let p2 = pending.clone();
    let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if res.is_ok() {
            *p2.lock() = Some(Instant::now());
        }
    })
    .ok()
    .map(|mut w| {
        for (path, mode) in watch_targets(&extra) {
            if let Err(e) = w.watch(&path, mode) {
                tracing::debug!("cannot watch {}: {e}", path.display());
            }
        }
        w
    });

    let stop2 = stop.clone();
    let cb = on_signal.clone();
    std::thread::Builder::new()
        .name("watch-debounce".into())
        .spawn(move || {
            let mut last_mask = drive_mask();
            let mut ticks = 0u32;
            while !stop2.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(500));
                ticks += 1;
                // debounce: fire once things have been quiet for 4 seconds
                let fire = {
                    let mut p = pending.lock();
                    match *p {
                        Some(t) if t.elapsed() > Duration::from_secs(4) => {
                            *p = None;
                            true
                        }
                        _ => false,
                    }
                };
                if fire {
                    cb(WatchSignal::LibraryChanged);
                }
                if ticks.is_multiple_of(4) {
                    let m = drive_mask();
                    if m != last_mask {
                        last_mask = m;
                        cb(WatchSignal::DrivesChanged);
                    }
                }
            }
        })
        .ok();
    Watcher_ {
        stop,
        _watcher: watcher,
    }
}
