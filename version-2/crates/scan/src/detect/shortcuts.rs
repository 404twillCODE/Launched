//! Standalone games from Start Menu and Desktop shortcuts whose target folder looks like a game.

use super::Ctx;
use crate::classify;
use crate::model::{dir_key, Install, Launch, Platform, Source};
use crate::{lnk, titles, util, REVIEW_THRESHOLD};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Shortcut names that point at documentation, tools or uninstallers.
const SKIP_NAMES: &[&str] = &[
    "uninstall",
    "readme",
    "read me",
    "manual",
    "website",
    "support",
    "configur",
    "settings",
    "update",
    "help",
    "documentation",
    "license",
    "changelog",
    "server",
    "editor",
    "sdk",
    "benchmark",
    "launcher",
];

fn roots(cx: &Ctx) -> Vec<PathBuf> {
    let e = cx.env;
    let start = "Microsoft\\Windows\\Start Menu\\Programs";
    let mut v = Vec::new();
    v.extend(e.app_data.as_ref().map(|p| p.join(start)));
    v.extend(e.program_data.as_ref().map(|p| p.join(start)));
    if let Some(u) = &e.user_profile {
        v.push(u.join("Desktop"));
        v.push(u.join("OneDrive").join("Desktop"));
    }
    v.extend(e.public.as_ref().map(|p| p.join("Desktop")));
    v
}

fn shortcuts_below(dir: &Path, depth: u32, out: &mut Vec<PathBuf>) {
    for e in util::list_dir(dir) {
        if e.is_dir {
            if depth < 3 {
                shortcuts_below(&e.path, depth + 1, out);
            }
        } else if e.name.ends_with(".lnk") {
            out.push(e.path);
        }
    }
}

pub fn detect(cx: &Ctx) -> Vec<Install> {
    let mut links = Vec::new();
    for r in roots(cx) {
        shortcuts_below(&r, 0, &mut links);
    }
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for l in links {
        if cx.cancelled() {
            break;
        }
        let name = l
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let ln = name.to_lowercase();
        if SKIP_NAMES.iter().any(|s| ln.contains(s)) {
            continue;
        }
        let Some(s) = lnk::read(&l) else { continue };
        let exe_name = util::file_name_lower(&s.target);
        if util::ext_lower(&s.target) != "exe"
            || classify::is_tool_exe(&exe_name)
            || classify::is_store_client(&exe_name)
            || !s.target.is_file()
        {
            continue;
        }
        let Some(dir) = s.target.parent().map(Path::to_path_buf) else {
            continue;
        };
        if classify::is_blocked(&dir) || !seen.insert(dir_key(&dir)) {
            continue;
        }
        let Some(v) = cx.cache.classify(&dir) else {
            continue;
        };
        // a shortcut someone made is a little extra evidence of a program people start
        let score = if v.score > 0.0 { v.score + 0.1 } else { 0.0 };
        if score < REVIEW_THRESHOLD {
            continue;
        }
        let mut i = Install::new(
            Platform::Standalone,
            titles::strip_version(&name),
            Launch::exe(&s.target, s.args.trim()),
            Source::Shortcut,
        )
        .with_dir(&dir)
        .with_exe(Some(s.target.clone()));
        i.confidence = score.min(1.0);
        out.push(i);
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
    fn desktop_shortcut_to_a_game() {
        let t = tempfile::tempdir().unwrap();
        let env = testing::env(t.path(), MemRegistry::new());
        let game = t.path().join("Games").join("Velvet Road");
        testing::unity_game(&game, "VelvetRoad.exe");
        let target = game.join("VelvetRoad.exe");
        let desk = env.user_profile.as_ref().unwrap().join("Desktop");
        std::fs::create_dir_all(&desk).unwrap();
        std::fs::write(
            desk.join("Velvet Road.lnk"),
            lnk::build(&target.to_string_lossy(), "-skipintro"),
        )
        .unwrap();
        std::fs::write(
            desk.join("Velvet Road Manual.lnk"),
            lnk::build(&target.to_string_lossy(), ""),
        )
        .unwrap();
        let found = testing::run(&env, &ScanOptions::default(), detect);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].title, "Velvet Road");
        assert_eq!(found[0].launch.args, "-skipintro");
    }
}
