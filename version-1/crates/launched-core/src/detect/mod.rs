//! Detection engine: platform manifests, registry, shortcuts and known folders.
//! Every detector is independent and tolerant of missing launchers or corrupt data.

pub mod amazon;
pub mod battlenet;
pub mod ea;
pub mod emulator;
pub mod epic;
pub mod gog;
pub mod itch;
pub mod registry;
pub mod retrobat;
pub mod riot;
pub mod rockstar;
pub mod roms;
pub mod shortcuts;
pub mod steam;
pub mod systems;
pub mod ubisoft;
pub mod xbox;

use crate::classify;
use crate::config::EmulatorConfig;
use crate::model::*;
use crate::util;
use std::path::{Path, PathBuf};
use winreg::enums::*;
use winreg::RegKey;

#[derive(Debug, Clone, Default)]
pub struct DetectOptions {
    pub emulators: Vec<EmulatorConfig>,
    pub disabled: Vec<Platform>,
    pub exclusions: Vec<PathBuf>,
    /// User-added folders; their sub-folders are classified like known game folders.
    pub extra_roots: Vec<PathBuf>,
    /// Restrict drive-based discovery to these drive roots (empty = every scannable drive).
    pub drives: Vec<PathBuf>,
}

pub fn is_excluded(p: &Path, exclusions: &[PathBuf]) -> bool {
    let k = crate::db::dir_key(p);
    exclusions.iter().any(|e| {
        let ek = crate::db::dir_key(e);
        k == ek || k.starts_with(&format!("{ek}\\"))
    })
}

const KNOWN_FOLDERS: &[&str] = &[
    "Games",
    "Game",
    "GOG Games",
    "GOG Galaxy\\Games",
    "Epic Games",
    "XboxGames",
    "Riot Games",
    "Program Files\\EA Games",
    "Program Files (x86)\\Ubisoft\\Ubisoft Game Launcher\\games",
    "Program Files\\Ubisoft\\Ubisoft Game Launcher\\games",
    "Program Files (x86)\\GOG Galaxy\\Games",
    "Program Files\\Epic Games",
    "Program Files (x86)\\Epic Games",
    "Program Files (x86)\\Origin Games",
    "Program Files\\Rockstar Games",
    "Program Files\\Amazon Games",
    "Program Files (x86)\\Battle.net",
    "Blizzard",
    "itch",
    "Program Files\\Itch",
];

/// Steam libraries live anywhere; look for `steamapps` at drive root and one/two levels below.
pub fn find_steam_libraries(drives: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for d in drives {
        if d.join("steamapps").is_dir() {
            out.push(d.clone());
        }
        let Ok(rd) = std::fs::read_dir(d) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            let Ok(md) = e.metadata() else { continue };
            if !md.is_dir() || util::is_reparse(&md) || classify::is_blocked_path(&p) {
                continue;
            }
            if p.join("steamapps").is_dir() {
                out.push(p.clone());
                continue;
            }
            let name = e.file_name().to_string_lossy().to_lowercase();
            if matches!(
                name.as_str(),
                "games" | "program files" | "program files (x86)" | "steam" | "steamlibrary"
            ) || name.contains("steam")
                || name.contains("game")
            {
                if let Ok(rd2) = std::fs::read_dir(&p) {
                    for e2 in rd2.flatten() {
                        let p2 = e2.path();
                        if p2.join("steamapps").is_dir() {
                            out.push(p2);
                        }
                    }
                }
            }
        }
    }
    out
}

fn classify_children(root: &Path, source: &'static str, depth: usize, out: &mut Vec<Discovered>) {
    let Ok(rd) = std::fs::read_dir(root) else {
        return;
    };
    for e in rd.flatten() {
        let Ok(md) = e.metadata() else { continue };
        if !md.is_dir() || util::is_reparse(&md) {
            continue;
        }
        let p = e.path();
        if classify::is_blocked_path(&p) {
            continue;
        }
        match classify::classify_dir(&p) {
            Some(v) if v.score >= REVIEW_THRESHOLD => {
                if let Some(exe) = v.exe.clone() {
                    let mut d = Discovered::new(
                        Platform::Standalone,
                        v.title,
                        Launch::Exe(exe.clone()),
                        source,
                    );
                    d.exe = Some(exe);
                    d.install_dir = Some(p);
                    d.confidence = v.score;
                    out.push(d);
                    continue;
                }
            }
            _ => {}
        }
        if depth > 0 {
            classify_children(&p, source, depth - 1, out);
        }
    }
}

/// Fast discovery from known locations, manifests, registry and shortcuts.
pub fn quick_scan(opts: &DetectOptions, progress: &(dyn Fn(&str) + Sync)) -> Vec<Discovered> {
    let all_drives: Vec<PathBuf> = util::scannable_drives()
        .into_iter()
        .map(|d| d.root)
        .collect();
    let drives: Vec<PathBuf> = if opts.drives.is_empty() {
        all_drives.clone()
    } else {
        all_drives
            .iter()
            .filter(|d| opts.drives.contains(d))
            .cloned()
            .collect()
    };
    let enabled = |p: Platform| !opts.disabled.contains(&p);
    let steam_libs = find_steam_libraries(&drives);

    let mut results: Vec<Vec<Discovered>> = Vec::new();
    std::thread::scope(|s| {
        let mut jobs: Vec<(&str, std::thread::ScopedJoinHandle<Vec<Discovered>>)> = Vec::new();
        macro_rules! job {
            ($label:expr, $plat:expr, $body:expr) => {
                if enabled($plat) {
                    jobs.push((
                        $label,
                        s.spawn(|| {
                            progress($label);
                            std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| $body))
                                .unwrap_or_else(|_| {
                                    tracing::error!("detector '{}' panicked", $label);
                                    Vec::new()
                                })
                        }),
                    ));
                }
            };
        }
        job!(
            "Steam libraries",
            Platform::Steam,
            steam::detect(&steam_libs)
        );
        job!("Epic Games manifests", Platform::Epic, epic::detect());
        job!("GOG registry", Platform::Gog, gog::detect());
        job!(
            "Xbox / Game Pass packages",
            Platform::Xbox,
            xbox::detect(&drives)
        );
        job!("Ubisoft Connect", Platform::Ubisoft, ubisoft::detect());
        job!("EA app", Platform::Ea, ea::detect(&drives));
        job!("Battle.net", Platform::BattleNet, battlenet::detect());
        job!("Rockstar", Platform::Rockstar, rockstar::detect());
        job!("Riot Games", Platform::Riot, riot::detect());
        job!("Amazon Games", Platform::Amazon, amazon::detect());
        job!("itch.io", Platform::Itch, itch::detect());
        job!(
            "Emulator libraries",
            Platform::Emulator,
            emulator::detect(&opts.emulators)
        );
        job!(
            "ROM libraries (RetroBat & emulators)",
            Platform::Emulator,
            roms::detect(&drives, &opts.extra_roots)
        );
        job!(
            "Installed programs",
            Platform::Standalone,
            registry::detect()
        );
        job!(
            "Start Menu & Desktop shortcuts",
            Platform::Standalone,
            shortcuts::detect()
        );
        job!("Known game folders", Platform::Standalone, {
            let mut v = Vec::new();
            for d in &drives {
                for f in KNOWN_FOLDERS {
                    let p = d.join(f);
                    if p.is_dir() {
                        classify_children(&p, "known-folder", 1, &mut v);
                    }
                }
            }
            for r in &opts.extra_roots {
                classify_children(r, "custom-folder", 2, &mut v);
            }
            v
        });
        for (_, j) in jobs {
            if let Ok(r) = j.join() {
                results.push(r);
            }
        }
    });

    let mut all: Vec<Discovered> = results.into_iter().flatten().collect();
    all.retain(|d| {
        d.install_dir
            .as_deref()
            .is_none_or(|p| !is_excluded(p, &opts.exclusions))
            && !d.title.trim().is_empty()
            && validate_discovery(d)
    });
    all
}

/// Last line of defence against malformed manifest data.
pub fn validate_discovery(d: &Discovered) -> bool {
    if d.title.len() > 300 || d.title.contains('\0') {
        return false;
    }
    if let Launch::Uri(u) = &d.launch {
        if !is_safe_uri(u) {
            tracing::warn!("rejecting launch URI from '{}': {u}", d.title);
            return false;
        }
    }
    true
}

/// Only known protocol shapes may be handed to Explorer.
pub fn is_safe_uri(u: &str) -> bool {
    if u.len() > 2048 || u.chars().any(|c| c.is_control()) {
        return false;
    }
    let l = u.to_ascii_lowercase();
    if l.starts_with("shell:appsfolder\\") {
        return u.len() > 17;
    }
    // A space or quote could split the URI into extra arguments for the protocol handler.
    if u.contains(' ') || u.contains('"') {
        return false;
    }
    const OK: &[&str] = &[
        "steam://",
        "com.epicgames.launcher://",
        "uplay://",
        "battlenet://",
        "amazon-games://",
        "origin2://",
        "goggalaxy://",
        "ms-xbl-",
        "xbox://",
        "itch://",
        "rockstar://",
        "eadesktop://",
        "ea://",
        "riotclient://",
    ];
    OK.iter().any(|p| l.starts_with(p))
}

// ------------------------------------------------------------------ launcher status

#[derive(Debug, Clone)]
pub struct LauncherStatus {
    pub platform: Platform,
    pub installed: bool,
    pub path: Option<PathBuf>,
}

fn reg_string(hive: winreg::HKEY, sub: &str, name: &str) -> Option<String> {
    RegKey::predef(hive)
        .open_subkey(sub)
        .ok()?
        .get_value(name)
        .ok()
}

fn env_path(var: &str, rest: &str) -> Option<PathBuf> {
    std::env::var_os(var).map(|b| PathBuf::from(b).join(rest))
}

pub fn launcher_status() -> Vec<LauncherStatus> {
    let pf86 = std::env::var_os("ProgramFiles(x86)")
        .map(PathBuf::from)
        .unwrap_or_else(|| "C:\\Program Files (x86)".into());
    let pf = std::env::var_os("ProgramFiles")
        .map(PathBuf::from)
        .unwrap_or_else(|| "C:\\Program Files".into());
    let first = |c: Vec<Option<PathBuf>>| c.into_iter().flatten().find(|p| p.exists());
    let mut v = Vec::new();
    let mut push = |p: Platform, path: Option<PathBuf>| {
        v.push(LauncherStatus {
            platform: p,
            installed: path.is_some(),
            path,
        })
    };

    push(
        Platform::Steam,
        steam::steam_root()
            .map(|r| r.join("steam.exe"))
            .filter(|p| p.exists()),
    );
    push(
        Platform::Epic,
        first(vec![
            env_path(
                "LOCALAPPDATA",
                "Epic Games\\Launcher\\EpicGamesLauncher.exe",
            ),
            reg_string(
                HKEY_LOCAL_MACHINE,
                "SOFTWARE\\WOW6432Node\\Epic Games\\EpicGamesLauncher",
                "AppDataPath",
            )
            .and(Some(pf86.join(
                "Epic Games\\Launcher\\Portal\\Binaries\\Win32\\EpicGamesLauncher.exe",
            ))),
            Some(pf86.join("Epic Games\\Launcher\\Portal\\Binaries\\Win32\\EpicGamesLauncher.exe")),
            Some(pf86.join("Epic Games\\Launcher\\Portal\\Binaries\\Win64\\EpicGamesLauncher.exe")),
        ]),
    );
    push(
        Platform::Gog,
        first(vec![
            reg_string(
                HKEY_LOCAL_MACHINE,
                "SOFTWARE\\WOW6432Node\\GOG.com\\GalaxyClient\\paths",
                "client",
            )
            .map(|d| PathBuf::from(d).join("GalaxyClient.exe")),
            Some(pf86.join("GOG Galaxy\\GalaxyClient.exe")),
        ]),
    );
    push(
        Platform::Xbox,
        first(vec![Some(pf.join("WindowsApps"))
            .filter(|p| p.exists())
            .and_then(|_| xbox_app_present())]),
    );
    push(
        Platform::BattleNet,
        first(vec![
            Some(pf86.join("Battle.net\\Battle.net Launcher.exe")),
            Some(pf86.join("Battle.net\\Battle.net.exe")),
        ]),
    );
    push(
        Platform::Ubisoft,
        first(vec![
            reg_string(
                HKEY_LOCAL_MACHINE,
                "SOFTWARE\\WOW6432Node\\Ubisoft\\Launcher",
                "InstallDir",
            )
            .map(|d| PathBuf::from(d).join("UbisoftConnect.exe")),
            Some(pf86.join("Ubisoft\\Ubisoft Game Launcher\\UbisoftConnect.exe")),
        ]),
    );
    push(
        Platform::Ea,
        first(vec![
            Some(pf.join("Electronic Arts\\EA Desktop\\EA Desktop\\EADesktop.exe")),
            Some(pf.join("EA Desktop\\EA Desktop\\EADesktop.exe")),
            Some(pf86.join("Origin\\Origin.exe")),
        ]),
    );
    push(
        Platform::Rockstar,
        first(vec![
            reg_string(
                HKEY_LOCAL_MACHINE,
                "SOFTWARE\\WOW6432Node\\Rockstar Games\\Launcher",
                "InstallFolder",
            )
            .map(|d| PathBuf::from(d).join("Launcher.exe")),
            Some(pf.join("Rockstar Games\\Launcher\\Launcher.exe")),
        ]),
    );
    push(Platform::Riot, riot::client_path());
    push(
        Platform::Amazon,
        first(vec![env_path(
            "LOCALAPPDATA",
            "Amazon Games\\App\\Amazon Games.exe",
        )]),
    );
    push(
        Platform::Itch,
        first(vec![env_path("LOCALAPPDATA", "itch\\itch.exe")]),
    );
    v
}

fn xbox_app_present() -> Option<PathBuf> {
    let k = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppModel\\Repository\\Packages")
        .ok()?;
    k.enum_keys()
        .flatten()
        .any(|n| n.starts_with("Microsoft.GamingApp_"))
        .then(|| {
            PathBuf::from("shell:AppsFolder\\Microsoft.GamingApp_8wekyb3d8bbwe!Microsoft.Xbox.App")
        })
}

pub fn launcher_launch_uri(p: Platform) -> Option<&'static str> {
    Some(match p {
        Platform::Steam => "steam://open/main",
        Platform::Epic => "com.epicgames.launcher://",
        Platform::Gog => "goggalaxy://",
        Platform::BattleNet => "battlenet://",
        Platform::Ubisoft => "uplay://",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_allowlist() {
        assert!(is_safe_uri("steam://rungameid/10"));
        assert!(is_safe_uri("shell:AppsFolder\\Foo_abc!Game"));
        assert!(!is_safe_uri("javascript:alert(1)"));
        assert!(!is_safe_uri("file:///C:/Windows/System32/calc.exe"));
        assert!(!is_safe_uri("steam://x\nrm"));
        assert!(!is_safe_uri("cmd.exe /c calc"));
    }

    #[test]
    fn exclusions_match_subpaths_only() {
        let ex = vec![PathBuf::from("D:\\Games\\Old")];
        assert!(is_excluded(Path::new("d:\\games\\old\\x"), &ex));
        assert!(is_excluded(Path::new("D:\\Games\\Old"), &ex));
        assert!(!is_excluded(Path::new("D:\\Games\\Older"), &ex));
    }

    #[test]
    fn finds_nested_steam_library() {
        let t = crate::testutil::tmp().unwrap();
        std::fs::create_dir_all(t.path().join("Games").join("SteamLib").join("steamapps")).unwrap();
        std::fs::create_dir_all(t.path().join("SteamLibrary").join("steamapps")).unwrap();
        let libs = find_steam_libraries(&[t.path().to_path_buf()]);
        assert_eq!(libs.len(), 2);
    }

    #[test]
    fn launcher_status_runs() {
        let s = launcher_status();
        assert!(s.iter().any(|l| l.platform == Platform::Steam));
    }
}
