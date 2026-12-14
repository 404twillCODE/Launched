//! Standalone games in the usual game folders of each drive and in folders the user added:
//! each sub-folder is classified, and one level further down when it is only a container.

use super::Ctx;
use crate::classify;
use crate::model::{Install, Launch, Platform, Source};
use crate::{util, REVIEW_THRESHOLD};
use std::path::Path;

/// Drive-relative folders where games commonly live.
const KNOWN: &[&str] = &[
    "Games",
    "Game",
    "PC Games",
    "GOG Games",
    "Epic Games",
    "Riot Games",
    "Amazon Games\\Library",
    "itch",
    "Program Files\\Epic Games",
    "Program Files (x86)\\Epic Games",
    "Program Files\\GOG Galaxy\\Games",
    "Program Files (x86)\\GOG Galaxy\\Games",
    "Program Files\\Rockstar Games",
    "Program Files (x86)\\Ubisoft\\Ubisoft Game Launcher\\games",
    "Program Files\\Amazon Games\\Library",
];

fn visit(cx: &Ctx, dir: &Path, depth: u32, source: Source, out: &mut Vec<Install>) {
    for sub in util::subdirs(dir) {
        if cx.cancelled() {
            return;
        }
        if classify::is_blocked(&sub) {
            continue;
        }
        match cx.cache.classify(&sub) {
            Some(v) if v.score >= REVIEW_THRESHOLD => {
                let mut i = Install::new(
                    Platform::Standalone,
                    &v.title,
                    Launch::exe(&v.exe, ""),
                    source,
                )
                .with_dir(&sub)
                .with_exe(Some(v.exe));
                i.confidence = v.score;
                out.push(i);
            }
            _ if depth > 0 => visit(cx, &sub, depth - 1, source, out),
            _ => {}
        }
    }
}

pub fn detect(cx: &Ctx) -> Vec<Install> {
    let mut out = Vec::new();
    for drive in &cx.env.drives {
        for k in KNOWN {
            let d = drive.join(k);
            if d.is_dir() {
                visit(cx, &d, 1, Source::KnownFolder, &mut out);
            }
        }
    }
    if let Some(ad) = &cx.env.app_data {
        let apps = ad.join("itch").join("apps");
        if apps.is_dir() {
            visit(cx, &apps, 1, Source::KnownFolder, &mut out);
        }
    }
    for f in &cx.opts.folders {
        if f.is_dir() {
            visit(cx, f, 2, Source::CustomFolder, &mut out);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::testing;
    use crate::sys::MemRegistry;
    use crate::ScanOptions;

    #[test]
    fn classifies_children_and_grandchildren() {
        let t = tempfile::tempdir().unwrap();
        let drive = t.path().join("drive");
        testing::unity_game(&drive.join("Games").join("Fog Lake 1.2"), "FogLake.exe");
        testing::unity_game(
            &drive.join("Games").join("Jam Entries").join("Tiny Tower"),
            "TinyTower.exe",
        );
        testing::write(&drive.join("Games").join("Notes").join("readme.txt"), "x");
        let mine = t.path().join("Mine");
        testing::unity_game(&mine.join("A").join("B").join("Deep Cut"), "DeepCut.exe");
        let mut env = testing::env(t.path(), MemRegistry::new());
        env.drives = vec![drive];
        let opts = ScanOptions {
            folders: vec![mine],
            ..Default::default()
        };
        let mut found = testing::run(&env, &opts, detect);
        found.sort_by(|a, b| a.title.cmp(&b.title));
        let titles: Vec<&str> = found.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(titles, ["Deep Cut", "Fog Lake", "Tiny Tower"]);
        assert_eq!(found[0].source, Source::CustomFolder);
    }
}
