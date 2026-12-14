//! Installed-application records (Add/Remove Programs) filtered through the game classifier.

use crate::classify;
use crate::model::*;
use std::path::PathBuf;
use winreg::enums::*;
use winreg::RegKey;

const SKIP_NAME_PARTS: &[&str] = &[
    "redistributable",
    "runtime",
    "driver",
    "update for",
    "hotfix",
    "security update",
    "sdk",
    "visual c++",
    ".net",
    "framework",
    "directx",
    "physx",
    "openal",
    "vulkan",
    "webview",
    "edge",
    "chrome",
    "firefox",
    "microsoft ",
    "windows ",
    "nvidia ",
    "intel(r)",
    "realtek",
    "amd ",
    "java",
    "python",
    "node.js",
    "git ",
];

pub fn detect() -> Vec<Discovered> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (hive, view) in [
        (HKEY_LOCAL_MACHINE, KEY_READ | KEY_WOW64_64KEY),
        (HKEY_LOCAL_MACHINE, KEY_READ | KEY_WOW64_32KEY),
        (HKEY_CURRENT_USER, KEY_READ),
    ] {
        let root = RegKey::predef(hive);
        let Ok(un) = root.open_subkey_with_flags(
            "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
            view,
        ) else {
            continue;
        };
        for key in un.enum_keys().flatten() {
            let Ok(k) = un.open_subkey(&key) else {
                continue;
            };
            let name: String = k.get_value("DisplayName").unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            let lname = name.to_lowercase();
            if key.starts_with("Steam App ")
                || key.starts_with("Uplay Install ")
                || lname.contains("epic games launcher")
            {
                continue; // managed by their own platform detectors
            }
            if k.get_value::<u32, _>("SystemComponent").unwrap_or(0) == 1
                || k.get_value::<String, _>("ParentKeyName").is_ok()
            {
                continue;
            }
            if SKIP_NAME_PARTS.iter().any(|s| lname.contains(s)) {
                continue;
            }
            // Directory: InstallLocation, else the folder of DisplayIcon / UninstallString.
            let loc: String = k.get_value("InstallLocation").unwrap_or_default();
            let mut dir = PathBuf::from(loc.trim().trim_matches('"').trim_end_matches('\\'));
            if loc.trim().is_empty() || !dir.is_dir() {
                let icon: String = k.get_value("DisplayIcon").unwrap_or_default();
                let un_s: String = k.get_value("UninstallString").unwrap_or_default();
                let cand = [icon, un_s].into_iter().find_map(|s| {
                    let s = s.trim().trim_start_matches('"');
                    let end = s.to_ascii_lowercase().find(".exe")? + 4;
                    let p = PathBuf::from(&s[..end]);
                    p.parent().map(|p| p.to_path_buf())
                });
                match cand {
                    Some(c) if c.is_dir() => dir = c,
                    _ => continue,
                }
            }
            if classify::is_blocked_path(&dir) || !seen.insert(crate::db::dir_key(&dir)) {
                continue;
            }
            let Some(v) = classify::classify_dir(&dir) else {
                continue;
            };
            let publisher: String = k.get_value("Publisher").unwrap_or_default();
            let mut score = v.score;
            if score > 0.0 && classify::publisher_is_game_company(&publisher) {
                score += 0.2;
            }
            if score < REVIEW_THRESHOLD {
                continue;
            }
            let Some(exe) = v.exe.clone() else { continue };
            let mut d = Discovered::new(
                Platform::Standalone,
                name,
                Launch::Exe(exe.clone()),
                "installed-programs",
            );
            d.exe = Some(exe);
            d.install_dir = Some(dir);
            d.confidence = score.min(1.0);
            if !publisher.is_empty() {
                d.developer = Some(publisher);
            }
            out.push(d);
        }
    }
    out
}
