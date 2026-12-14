//! The drive walk: visits every folder below the roots (never following links), classifies the
//! ones that hold executables and stops descending at the first game found. Folders a launcher
//! already reported, and folders owned by a store (GDK / packaged apps), are skipped whole.

use super::Ctx;
use crate::classify;
use crate::model::{dir_key, key_within, Install, Launch, Platform, Source};
use crate::{pool, util, REVIEW_THRESHOLD};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Folder names never entered.
const SKIP: &[&str] = &[
    "$recycle.bin",
    "system volume information",
    "$windows.~bt",
    "$windows.~ws",
    "$winreagent",
    "windows",
    "windowsapps",
    "winsxs",
    "recovery",
    "config.msi",
    "msocache",
    "perflogs",
    "steamapps",
    "node_modules",
    ".git",
    ".svn",
    ".hg",
    ".cache",
    ".cargo",
    ".rustup",
    ".gradle",
    ".m2",
    ".npm",
    ".nuget",
    ".vs",
    "__pycache__",
    "site-packages",
    "obj",
    "temp",
    "tmp",
];

/// Inside `AppData`, only these places hold games.
const APPDATA_KEEP: &[&str] = &["Local\\Programs", "Roaming\\itch\\apps"];

struct Walk<'a> {
    cx: &'a Ctx<'a>,
    known: &'a HashSet<String>,
    excluded: Vec<String>,
}

impl Walk<'_> {
    fn skip(&self, dir: &Path) -> bool {
        let k = dir_key(dir);
        self.known.contains(&k)
            || self.excluded.iter().any(|e| key_within(&k, e))
            || classify::is_blocked(dir)
    }

    fn tree(&self, start: PathBuf, out: &mut Vec<Install>) {
        let mut stack = vec![start];
        let mut visited = 0u64;
        while let Some(dir) = stack.pop() {
            if self.cx.cancelled() {
                break;
            }
            if self.skip(&dir) {
                continue;
            }
            visited += 1;
            if visited.is_multiple_of(64) {
                self.cx.control.visited(64);
            }
            let entries = util::list_dir(&dir);
            let names: Vec<(String, bool)> =
                entries.iter().map(|e| (e.name.clone(), e.is_dir)).collect();
            // store-owned content (Xbox / packaged apps): the Xbox detector covers it
            if names
                .iter()
                .any(|(n, d)| !d && (n == "microsoftgame.config" || n == "appxmanifest.xml"))
            {
                continue;
            }
            if classify::worth_classifying(&names) {
                if let Some(v) = self
                    .cx
                    .cache
                    .classify(&dir)
                    .filter(|v| v.score >= REVIEW_THRESHOLD)
                {
                    let mut i = Install::new(
                        Platform::Standalone,
                        &v.title,
                        Launch::exe(&v.exe, ""),
                        Source::DeepScan,
                    )
                    .with_dir(&dir)
                    .with_exe(Some(v.exe));
                    i.confidence = v.score;
                    self.cx.control.add_found(1);
                    out.push(i);
                    continue; // a game's own sub-folders are part of it
                }
            }
            for e in entries.into_iter().filter(|e| e.is_dir) {
                if SKIP.contains(&e.name.as_str()) || e.name.starts_with("$") {
                    continue;
                }
                if e.name == "appdata" {
                    stack.extend(
                        APPDATA_KEEP
                            .iter()
                            .map(|k| e.path.join(k))
                            .filter(|p| p.is_dir()),
                    );
                    continue;
                }
                stack.push(e.path);
            }
        }
        self.cx.control.visited(visited % 64);
    }
}

/// Walks `roots` with `workers` background threads. `on_units` receives the number of work
/// units (top-level folders) once they are known, for progress.
pub(crate) fn walk(
    cx: &Ctx,
    roots: &[PathBuf],
    known: &HashSet<String>,
    workers: usize,
    on_units: impl Fn(usize),
) -> Vec<Install> {
    // drop roots inside other roots
    let mut keys: Vec<(String, PathBuf)> = roots
        .iter()
        .filter(|r| r.is_dir())
        .map(|r| (dir_key(r), r.clone()))
        .collect();
    keys.sort_by_key(|(k, _)| k.len());
    let mut kept: Vec<(String, PathBuf)> = Vec::new();
    for (k, r) in keys {
        if !kept.iter().any(|(o, _)| key_within(&k, o)) {
            kept.push((k, r));
        }
    }
    let w = Walk {
        cx,
        known,
        excluded: cx.opts.exclusions.iter().map(|e| dir_key(e)).collect(),
    };
    // units: each root's own folder (classified without descending) and its sub-folders
    let mut units: Vec<(PathBuf, bool)> = Vec::new();
    for (_, r) in &kept {
        units.push((r.clone(), false));
        for e in util::list_dir(r).into_iter().filter(|e| e.is_dir) {
            if !SKIP.contains(&e.name.as_str()) && !e.name.starts_with('$') {
                units.push((e.path, true));
            }
        }
    }
    on_units(units.len());
    let found = pool::run(units, workers, cx.opts.background, |(dir, recurse)| {
        let mut out = Vec::new();
        if recurse {
            w.tree(dir, &mut out);
        } else if dir.parent().is_some() && !w.skip(&dir) {
            if let Some(v) = cx
                .cache
                .classify(&dir)
                .filter(|v| v.score >= REVIEW_THRESHOLD)
            {
                let mut i = Install::new(
                    Platform::Standalone,
                    &v.title,
                    Launch::exe(&v.exe, ""),
                    Source::DeepScan,
                )
                .with_dir(&dir)
                .with_exe(Some(v.exe));
                i.confidence = v.score;
                out.push(i);
            }
        }
        cx.control.step();
        out
    });
    found.into_iter().flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cache::{Live, ScanCache};
    use crate::detect::testing;
    use crate::sys::MemRegistry;
    use crate::{ScanControl, ScanOptions};

    #[test]
    fn walks_and_stops_at_games() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("drive");
        testing::unity_game(
            &root
                .join("Dev")
                .join("Paper Lantern")
                .join("Builds")
                .join("Windows-v1.2"),
            "Paper Lantern.exe",
        );
        // nested game inside a game is not reported separately
        testing::unity_game(
            &root
                .join("Dev")
                .join("Paper Lantern")
                .join("Builds")
                .join("Windows-v1.2")
                .join("Extra"),
            "Extra.exe",
        );
        testing::unity_game(&root.join("Known").join("Already"), "Already.exe");
        testing::unity_game(&root.join("Skip Me").join("Hidden"), "Hidden.exe");
        testing::unity_game(&root.join("node_modules").join("x"), "x.exe");
        testing::write(
            &root
                .join("XboxLib")
                .join("G")
                .join("Content")
                .join("MicrosoftGame.config"),
            "<Game/>",
        );
        testing::unity_game(&root.join("XboxLib").join("G").join("Content"), "G.exe");
        let env = testing::env(t.path(), MemRegistry::new());
        let opts = ScanOptions {
            exclusions: vec![root.join("skip me")],
            ..Default::default()
        };
        let live = Live::new(ScanCache::new());
        let control = ScanControl::new();
        let cx = Ctx {
            env: &env,
            opts: &opts,
            cache: &live,
            control: &control,
        };
        let known: HashSet<String> = [dir_key(&root.join("Known").join("Already"))].into();
        let found = walk(&cx, std::slice::from_ref(&root), &known, 2, |_| {});
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].title, "Paper Lantern");
        assert!(control.progress().dirs_visited > 5);
    }
}
