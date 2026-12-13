//! Start Menu and Desktop shortcuts that point at game executables.

use crate::classify;
use crate::model::*;
use std::path::{Path, PathBuf};

fn roots() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(a) = std::env::var_os("APPDATA") {
        v.push(PathBuf::from(a).join("Microsoft\\Windows\\Start Menu\\Programs"));
    }
    if let Some(a) = std::env::var_os("PROGRAMDATA") {
        v.push(PathBuf::from(a).join("Microsoft\\Windows\\Start Menu\\Programs"));
    }
    if let Some(u) = std::env::var_os("USERPROFILE") {
        let u = PathBuf::from(u);
        v.push(u.join("Desktop"));
        v.push(u.join("OneDrive\\Desktop"));
    }
    if let Some(p) = std::env::var_os("PUBLIC") {
        v.push(PathBuf::from(p).join("Desktop"));
    }
    v
}

const SKIP: &[&str] = &[
    "uninstall",
    "readme",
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
];

pub fn detect() -> Vec<Discovered> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for root in roots() {
        walk(&root, 0, &mut |lnk| {
            let stem = lnk
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let ls = stem.to_lowercase();
            if SKIP.iter().any(|s| ls.contains(s)) {
                return;
            }
            let Some((target, args)) = crate::util::parse_lnk(lnk) else {
                return;
            };
            if !target.is_file()
                || target
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| !e.eq_ignore_ascii_case("exe"))
                    .unwrap_or(true)
            {
                return;
            }
            let Some(dir) = target.parent().map(Path::to_path_buf) else {
                return;
            };
            if classify::is_blocked_path(&dir) || !seen.insert(crate::db::dir_key(&dir)) {
                return;
            }
            if classify::is_negative_exe(
                &target
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_lowercase(),
            ) {
                return;
            }
            let Some(v) = classify::classify_dir(&dir) else {
                return;
            };
            // a shortcut is corroborating evidence that something is a user-facing program
            let score = if v.score > 0.0 {
                v.score + 0.1
            } else {
                v.score
            };
            if score < REVIEW_THRESHOLD {
                return;
            }
            let mut d = Discovered::new(
                Platform::Standalone,
                stem,
                Launch::Exe(target.clone()),
                "shortcut",
            );
            d.exe = Some(target);
            d.install_dir = Some(dir);
            d.args = args;
            d.confidence = score.min(1.0);
            out.push(d);
        });
    }
    out
}

fn walk(dir: &Path, depth: usize, f: &mut dyn FnMut(&Path)) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let Ok(md) = e.metadata() else { continue };
        if md.is_dir() {
            if depth < 3 && !crate::util::is_reparse(&md) {
                walk(&p, depth + 1, f);
            }
        } else if p
            .extension()
            .and_then(|x| x.to_str())
            .is_some_and(|x| x.eq_ignore_ascii_case("lnk"))
        {
            f(&p);
        }
    }
}
