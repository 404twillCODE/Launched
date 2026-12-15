//! Finding the games on this PC, quietly, every time Launched starts.
//!
//! A quick pass over the launchers' own records comes first, so games show up within
//! moments. A full pass follows at low priority; it walks the drives the first time and
//! reuses its cache afterwards. While a game runs, the full pass waits.

use crate::{library, now, play, Shared};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

/// Set to skip the search (tests on made-up libraries).
pub const NO_SEARCH_ENV: &str = "LAUNCHED2_NO_SEARCH";

fn cache_file(shared: &Shared) -> std::path::PathBuf {
    shared.paths.root.join("cache").join("search.json")
}

fn pass(shared: &Arc<Shared>, deep: bool, control: &scan::ScanControl) -> bool {
    let cache = std::fs::read_to_string(cache_file(shared))
        .map(|s| scan::ScanCache::from_json(&s))
        .unwrap_or_default();
    let emulators = shared
        .store()
        .map(|s| crate::emulators::configs(&crate::emulators::list(&s)))
        .unwrap_or_default();
    let opts = scan::ScanOptions {
        emulators,
        deep,
        // sizes are measured where they are shown (Free up space)
        measure_sizes: false,
        background: true,
        exclusions: vec![shared.paths.root.clone()],
        ..Default::default()
    };
    let report = scan::scan_with(&scan::Env::system(), &opts, cache, control);
    let _ = std::fs::write(cache_file(shared), report.cache.to_json());
    #[cfg(windows)]
    let drives = space::system::drives();
    #[cfg(not(windows))]
    let drives: Vec<char> = Vec::new();
    let merged = match shared.store() {
        Ok(mut store) => library::merge_scan(&mut store, &report.installs, now(), &drives, &|p| {
            p.try_exists().unwrap_or(true)
        }),
        Err(_) => return false,
    };
    if let Ok(m) = merged {
        if m.added + m.gone > 0 {
            shared.emit("library-changed", m.added);
            if let Ok(rows) = shared
                .store()
                .and_then(|s| s.art().map_err(|e| e.to_string()))
            {
                shared.art.set_sources(rows);
            }
            #[cfg(windows)]
            play::refresh(shared);
            if m.added > 0 {
                let _ = crate::artwork::start(shared, None, false);
            }
            crate::desk::refresh_tray(shared);
            // Hours are matched to games, so newly found games need them read again: on a
            // first run nothing is listed yet when Launched reads them at start.
            if m.added > 0 && crate::ledger::sync_if_wanted(shared) {
                shared.emit("library-changed", 0);
            }
        }
    }
    !report.cancelled
}

/// One quick pass on its own thread, after the emulators changed.
pub fn rescan(shared: &Arc<Shared>) {
    if std::env::var_os(NO_SEARCH_ENV).is_some() {
        return;
    }
    let shared = Arc::clone(shared);
    std::thread::spawn(move || {
        pass(&shared, false, &scan::ScanControl::new());
        // games coming back count as neither added nor gone, so always say so
        shared.emit("library-changed", 0);
    });
}

/// Runs the search on its own thread.
pub fn start(shared: &Arc<Shared>) {
    if std::env::var_os(NO_SEARCH_ENV).is_some() {
        return;
    }
    let shared = Arc::clone(shared);
    std::thread::Builder::new()
        .name("game-search".into())
        .spawn(move || {
            let control = scan::ScanControl::new();
            pass(&shared, false, &control);
            shared.searching.store(false, Ordering::SeqCst);
            shared.emit("searching", false);
            // the full pass never competes with a game
            for _ in 0..6 {
                while !play::running(&shared).is_empty() {
                    std::thread::sleep(Duration::from_secs(30));
                }
                let control = Arc::new(scan::ScanControl::new());
                let (watch, me) = (Arc::clone(&control), Arc::clone(&shared));
                let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
                let finished = Arc::clone(&done);
                let guard = std::thread::spawn(move || {
                    while !finished.load(Ordering::Relaxed) {
                        if !play::running(&me).is_empty() {
                            watch.cancel();
                            return;
                        }
                        std::thread::sleep(Duration::from_secs(5));
                    }
                });
                let complete = pass(&shared, true, &control);
                done.store(true, Ordering::Relaxed);
                let _ = guard.join();
                if complete {
                    break;
                }
            }
        })
        .ok();
}
