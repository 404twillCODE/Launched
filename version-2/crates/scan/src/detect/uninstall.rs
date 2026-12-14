//! Standalone games from installed-program records (Add/Remove Programs), checked by the classifier.

use super::{Ctx, UNINSTALL};
use crate::classify;
use crate::model::{dir_key, Install, Launch, Platform, Source};
use crate::sys::Hive;
use crate::{titles, util, REVIEW_THRESHOLD};
use std::collections::HashSet;
use std::path::PathBuf;

/// Name fragments of runtimes, drivers and everyday software.
const NOT_GAMES: &[&str] = &[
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
    "browser",
    "chrome",
    "firefox",
    "microsoft ",
    "windows ",
    "nvidia ",
    "geforce",
    "radeon",
    "intel(r)",
    "realtek",
    "java",
    "python",
    "node.js",
    "git ",
    "visual studio",
    "antivirus",
    "vpn",
    "launcher",
    "anti-cheat",
    "anticheat",
    "easy anti",
    "battleye",
    "toolkit",
    "codec",
    "plugin",
    "plug-in",
    "toolbox",
];

/// Uninstall key prefixes that belong to launchers with their own detector.
const OWNED_KEYS: &[&str] = &["steam app ", "uplay install ", "riot game "];

/// The folder an uninstall entry points at: `InstallLocation`, else the folder of its icon or uninstaller.
fn entry_dir(location: &str, icon: &str, uninstaller: &str) -> Option<PathBuf> {
    if let Some(d) = util::path_from_record(location).filter(|d| d.is_dir()) {
        return Some(d);
    }
    [icon, uninstaller].iter().find_map(|s| {
        let s = s.trim().trim_start_matches('"');
        let end = s.to_ascii_lowercase().find(".exe")? + 4;
        let parent = PathBuf::from(&s[..end]).parent()?.to_path_buf();
        parent.is_dir().then_some(parent)
    })
}

pub fn detect(cx: &Ctx) -> Vec<Install> {
    let reg = &cx.env.registry;
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for hive in [Hive::LocalMachine, Hive::LocalMachine32, Hive::CurrentUser] {
        for key_name in reg.subkeys(hive, UNINSTALL) {
            if cx.cancelled() {
                return out;
            }
            let lk = key_name.to_lowercase();
            if OWNED_KEYS.iter().any(|p| lk.starts_with(p)) {
                continue;
            }
            let key = format!("{UNINSTALL}\\{key_name}");
            let get = |v: &str| reg.string(hive, &key, v).unwrap_or_default();
            let name = get("DisplayName");
            let ln = name.to_lowercase();
            if name.trim().is_empty() || NOT_GAMES.iter().any(|w| ln.contains(w)) {
                continue;
            }
            if reg.dword(hive, &key, "SystemComponent") == Some(1)
                || !get("ParentKeyName").is_empty()
            {
                continue;
            }
            let uninstaller = get("UninstallString");
            if super::battlenet::product_uid(&uninstaller).is_some() {
                continue;
            }
            let Some(dir) = entry_dir(&get("InstallLocation"), &get("DisplayIcon"), &uninstaller)
            else {
                continue;
            };
            if dir.parent().is_none() || classify::is_blocked(&dir) || !seen.insert(dir_key(&dir)) {
                continue;
            }
            let Some(v) = cx.cache.classify(&dir) else {
                continue;
            };
            let mut score = v.score;
            if score > 0.0 && classify::is_game_company(&get("Publisher")) {
                score += 0.2;
            }
            if score < REVIEW_THRESHOLD {
                continue;
            }
            let title = titles::strip_version(&name);
            let mut i = Install::new(
                Platform::Standalone,
                title,
                Launch::exe(&v.exe, ""),
                Source::UninstallRegistry,
            )
            .with_dir(&dir)
            .with_exe(Some(v.exe));
            i.confidence = score.min(1.0);
            out.push(i);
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
    fn games_pass_and_software_does_not() {
        let t = tempfile::tempdir().unwrap();
        let game = t.path().join("Games").join("Copper Sky");
        testing::unity_game(&game, "CopperSky.exe");
        testing::write(&game.join("unins000.exe"), "x");
        let tool = t.path().join("Apps").join("Notes");
        testing::write(&tool.join("notes.exe"), "x");
        let mut reg = MemRegistry::new();
        let k = format!("{UNINSTALL}\\{{0000-1111}}_is1");
        reg.set_str(Hive::LocalMachine, &k, "DisplayName", "Copper Sky 1.0.2");
        reg.set_str(
            Hive::LocalMachine,
            &k,
            "UninstallString",
            &format!("\"{}\"", game.join("unins000.exe").to_string_lossy()),
        );
        let k2 = format!("{UNINSTALL}\\Notes");
        reg.set_str(Hive::LocalMachine, &k2, "DisplayName", "Notes");
        reg.set_str(
            Hive::LocalMachine,
            &k2,
            "InstallLocation",
            &tool.to_string_lossy(),
        );
        let k3 = format!("{UNINSTALL}\\Steam App 400100");
        reg.set_str(Hive::LocalMachine, &k3, "DisplayName", "Lantern Hollow");
        reg.set_str(
            Hive::LocalMachine,
            &k3,
            "InstallLocation",
            &game.to_string_lossy(),
        );
        let env = testing::env(t.path(), reg);
        let found = testing::run(&env, &ScanOptions::default(), detect);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].title, "Copper Sky");
        assert_eq!(found[0].install_dir.as_deref(), Some(game.as_path()));
        assert!(found[0].confidence >= 0.7);
    }
}
