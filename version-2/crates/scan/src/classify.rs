//! "Is this folder a game?" Scores a folder from the names and sizes of its files and the
//! version resource of its executables. Nothing is ever run or opened for writing.

use crate::sys;
use crate::titles;
use crate::util::{self, Entry};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Bump when the rules change so cached verdicts are recomputed.
pub const RULES_REVISION: u32 = 1;

#[derive(Debug, Clone, PartialEq)]
pub struct Verdict {
    /// 0.0 to 1.0
    pub score: f32,
    pub title: String,
    pub exe: PathBuf,
}

/// Path fragments (lower case, backslash-wrapped) of places that hold software, caches or
/// launcher internals, never games worth listing.
const BLOCKED: &[&str] = &[
    "\\windows\\",
    "\\$recycle.bin\\",
    "\\system volume information\\",
    "\\windowsapps\\",
    "\\common files\\",
    "\\programdata\\microsoft\\",
    "\\programdata\\package cache\\",
    "\\appdata\\local\\packages\\",
    "\\appdata\\local\\microsoft\\",
    "\\appdata\\roaming\\microsoft\\",
    "\\appdata\\locallow\\",
    "\\appdata\\local\\ubisoft\\",
    "\\appdata\\local\\nvidia\\",
    "\\appdata\\local\\google\\",
    "\\ms-playwright\\",
    "\\node_modules\\",
    "\\.git\\",
    "\\.cargo\\",
    "\\.rustup\\",
    "\\.nuget\\",
    "\\.gradle\\",
    "\\.vscode\\",
    "\\microsoft visual studio\\",
    "\\microsoft office\\",
    "\\microsoft sql server\\",
    "\\windows kits\\",
    "\\windows defender\\",
    "\\nvidia corporation\\",
    "\\amd\\",
    "\\intel\\",
    "\\jetbrains\\",
    "\\adobe\\",
    "\\dotnet\\",
    "\\java\\",
    "\\nodejs\\",
    "\\msys64\\",
    "\\docker\\",
    "\\vmware\\",
    "\\oracle\\virtualbox\\",
    "\\7-zip\\",
    "\\obs-studio\\",
    "\\discord\\",
    "\\google\\chrome\\",
    "\\microsoft\\edge\\",
    "\\mozilla firefox\\",
    "\\program files\\git\\",
    "\\steam\\bin\\",
    "\\steam\\steamapps\\common\\steamworks shared\\",
    "\\steamapps\\common\\steam controller configs\\",
    "\\epic games\\launcher\\",
    "\\epic online services\\",
    "\\electronic arts\\ea desktop\\",
    "\\rockstar games\\launcher\\",
    "\\rockstar games\\social club\\",
    "\\riot client\\",
    "\\riot vanguard\\",
    "\\battle.net\\",
    "\\binaries\\win64\\",
    "\\binaries\\wingdk\\",
];

/// Store clients and helpers: a folder that holds one of these is the launcher, not a game.
const STORE_CLIENTS: &[&str] = &[
    "steam.exe",
    "epicgameslauncher.exe",
    "battle.net.exe",
    "battle.net launcher.exe",
    "galaxyclient.exe",
    "upc.exe",
    "ubisoftconnect.exe",
    "eadesktop.exe",
    "origin.exe",
    "riotclientservices.exe",
    "riotclientux.exe",
    "playnite.desktopapp.exe",
    "playnite.fullscreenapp.exe",
    "itch.exe",
    "amazon games.exe",
    "xboxpcapp.exe",
    "gamingservices.exe",
];

/// Executable name fragments that are never the game itself.
const TOOL_EXE: &[&str] = &[
    "unins",
    "uninstall",
    "setup",
    "install",
    "redist",
    "vcredist",
    "vc_redist",
    "dxsetup",
    "dxwebsetup",
    "dotnetfx",
    "ndp4",
    "crash",
    "dumpuploader",
    "createdump",
    "bugreport",
    "errorreport",
    "easyanticheat",
    "battleye",
    "beclient",
    "_be.exe",
    "anticheat",
    "eosbootstrapper",
    "eosinstaller",
    "bootstrapper",
    "updater",
    "update.exe",
    "patcher",
    "helper",
    "cefprocess",
    "cefsubprocess",
    "crashpad",
    "handler",
    "oalinst",
    "physx",
    "7z",
    "unitycrashhandler",
    "repair",
    "cleanup",
    "diagnos",
    "benchmark",
    "msiexec",
    "destager",
    "notification",
    "vulkan",
];

/// Names that only lower an executable's chance: plenty of games ship `launcher.exe`.
const WEAK_EXE: &[&str] = &[
    "launcher",
    "config",
    "settings",
    "editor",
    "tool",
    "server",
    "dedicated",
    "console",
];

/// Publishers and studios whose names in a version resource or uninstall entry count as evidence.
const GAME_COMPANIES: &[&str] = &[
    "2k games",
    "505 games",
    "activision",
    "annapurna",
    "arkane",
    "bandai namco",
    "behaviour",
    "bethesda",
    "blizzard",
    "capcom",
    "cd projekt",
    "codemasters",
    "coffee stain",
    "creative assembly",
    "deep silver",
    "devolver",
    "electronic arts",
    "epic games",
    "focus entertainment",
    "fromsoftware",
    "frontier developments",
    "gaijin",
    "gearbox",
    "hello games",
    "id software",
    "io interactive",
    "kalypso",
    "koei tecmo",
    "konami",
    "krafton",
    "larian",
    "mojang",
    "naughty dog",
    "nexon",
    "ninja kiwi",
    "obsidian",
    "paradox",
    "plaion",
    "raw fury",
    "re-logic",
    "rebellion",
    "relic",
    "remedy",
    "riot games",
    "rockstar",
    "sega",
    "square enix",
    "supergiant",
    "take-two",
    "team17",
    "thq",
    "tinybuild",
    "ubisoft",
    "valve",
    "warner bros",
    "wargaming",
];

const ARCHIVE_EXTS: &[&str] = &[
    "pak", "pck", "bsa", "ba2", "vpk", "wad", "arc", "bundle", "assets", "forge", "upk", "uasset",
    "rpa", "xp3", "bank", "fsb", "xnb", "big", "cpk", "psarc", "ucas", "utoc", "npk", "rpf",
    "dat1",
];

const MIDDLEWARE: &[&str] = &[
    "openvr_api.dll",
    "bink2w64.dll",
    "binkw64.dll",
    "binkw32.dll",
    "nvngx_dlss.dll",
    "amd_fidelityfx_dx12.dll",
    "amd_ags_x64.dll",
    "xinput1_3.dll",
    "fmod.dll",
    "fmodstudio.dll",
    "fmodex64.dll",
    "libfmod.dll",
    "wwisesdk.dll",
    "aksoundengine.dll",
    "openal32.dll",
    "discord_game_sdk.dll",
    "physx3_x64.dll",
    "phonon.dll",
    "gfsdk_aftermath_lib.x64.dll",
];

/// Folders whose binaries live one level down.
const BIN_DIRS: &[&str] = &[
    "bin", "bin64", "bin_x64", "x64", "win64", "binaries", "game",
];

pub fn is_blocked(p: &Path) -> bool {
    let mut s = p.to_string_lossy().to_lowercase().replace('/', "\\");
    if !s.ends_with('\\') {
        s.push('\\');
    }
    BLOCKED.iter().any(|b| s.contains(b)) || (s.contains(TEMP) && !test_dir(&s))
}

/// Temporary files: installers and archive tools unpack game-shaped folders here.
const TEMP: &str = "\\appdata\\local\\temp\\";

/// Unit tests build their fixtures in `tempfile` folders (`.tmpXXXX`) under the temp folder.
#[cfg(test)]
fn test_dir(s: &str) -> bool {
    s.contains("\\.tmp")
}

#[cfg(not(test))]
fn test_dir(_: &str) -> bool {
    false
}

pub fn is_tool_exe(name_lower: &str) -> bool {
    TOOL_EXE.iter().any(|t| name_lower.contains(t))
}

pub fn is_store_client(name_lower: &str) -> bool {
    STORE_CLIENTS.contains(&name_lower)
}

pub fn is_game_company(name: &str) -> bool {
    let n = name.to_lowercase();
    !n.trim().is_empty() && GAME_COMPANIES.iter().any(|c| n.contains(c))
}

/// Product names that describe the engine or nothing at all.
fn generic_product(name: &str) -> bool {
    let n = titles::normalize(name);
    n.len() < 2
        || name.len() > 80
        || name.to_lowercase().contains(".exe")
        || n.starts_with("unity")
        || n.starts_with("unrealengine")
        || n.starts_with("godot")
        || n.starts_with("bootstrappackagedgame")
        || [
            "game",
            "application",
            "launcher",
            "client",
            "shipping",
            "win64",
            "microsoft",
            "nwjs",
            "electron",
            "renpy",
        ]
        .contains(&n.as_str())
}

/// Cheap pre-check used by the drive walk: worth classifying only if there is an
/// executable or a typical binaries / data folder. `names` are lower-case entry names.
pub fn worth_classifying(entries: &[(String, bool)]) -> bool {
    entries.iter().any(|(n, is_dir)| {
        if *is_dir {
            BIN_DIRS.contains(&n.as_str()) || n.ends_with("_data")
        } else {
            n.ends_with(".exe")
        }
    })
}

/// Scores `dir`. `None` when there is no usable executable or the folder is off-limits.
pub fn classify(dir: &Path) -> Option<Verdict> {
    if dir.parent().is_none() || dir.file_name().is_none() || is_blocked(dir) {
        return None;
    }
    let top = util::list_dir(dir);
    let mut deeper: Vec<Entry> = Vec::new();
    for e in top.iter().filter(|e| e.is_dir) {
        if BIN_DIRS.contains(&e.name.as_str()) {
            deeper.extend(util::list_dir(&e.path));
            if e.name == "binaries" {
                deeper.extend(util::list_dir(&e.path.join("Win64")));
            }
        } else if e.name != "engine" {
            // Unreal: <Project>\Binaries\Win64
            let w = e.path.join("Binaries").join("Win64");
            if w.is_dir() {
                deeper.extend(util::list_dir(&w));
            }
        }
    }
    let all: Vec<&Entry> = top.iter().chain(deeper.iter()).collect();
    let exes: Vec<&Entry> = all
        .iter()
        .copied()
        .filter(|e| !e.is_dir && e.name.ends_with(".exe"))
        .collect();
    if exes.is_empty() || exes.iter().any(|e| is_store_client(&e.name)) {
        return None;
    }
    let names: HashSet<&str> = all.iter().map(|e| e.name.as_str()).collect();
    let has = |n: &str| names.contains(n);
    let top_dir = |pred: &dyn Fn(&str) -> bool| top.iter().any(|e| e.is_dir && pred(&e.name));

    let mut score = 0.0f32;

    // desktop software
    let electron = has("chrome_100_percent.pak")
        || (has("libcef.dll") && !has("unityplayer.dll"))
        || (top_dir(&|n| n == "resources")
            && has("ffmpeg.dll")
            && has("icudtl.dat")
            && !has("nw.dll"));
    if electron {
        score -= 0.8;
    }
    if has("qt5core.dll") || has("qt6core.dll") {
        score -= 0.3;
    }
    if has("python3.dll") || has("jvm.dll") || (has("coreclr.dll") && !has("unityplayer.dll")) {
        score -= 0.2;
    }

    // engines
    let shipping = |e: &&Entry| {
        e.name.ends_with("-win64-shipping.exe") || e.name.ends_with("-wingdk-shipping.exe")
    };
    let unity =
        has("unityplayer.dll") && (top_dir(&|n| n.ends_with("_data")) || has("gameassembly.dll"));
    let unreal = exes.iter().any(shipping) || (top_dir(&|n| n == "engine") && !deeper.is_empty());
    if unity || unreal {
        score += 0.75;
    }
    if top.iter().any(|e| !e.is_dir && e.name.ends_with(".pck")) {
        score += 0.5; // Godot
    }
    if has("data.win") || has("game.droid") {
        score += 0.5; // GameMaker
    }
    if top_dir(&|n| n == "renpy") {
        score += 0.65;
    }
    if has("package.nw") || (has("nw.dll") && top_dir(&|n| n == "www")) {
        score += 0.4; // NW.js / RPG Maker
    }
    if has("gameinfo.txt") || (has("engine.dll") && has("tier0.dll")) {
        score += 0.4; // Source
    }
    if top
        .iter()
        .any(|e| e.name.starts_with("goggame-") && e.name.ends_with(".info"))
    {
        score += 0.8;
    }

    // store SDKs and middleware
    let mut sdk = 0.0f32;
    if has("steam_appid.txt") {
        sdk += 0.4;
    }
    if has("steam_api64.dll") || has("steam_api.dll") {
        sdk += 0.35;
    }
    if has("galaxy64.dll") || has("galaxy.dll") || has("eossdk-win64-shipping.dll") {
        sdk += 0.3;
    }
    score += sdk.min(0.6);
    if MIDDLEWARE.iter().any(|m| has(m)) {
        score += 0.12;
    }
    if has("sdl2.dll") || has("sdl3.dll") {
        score += 0.08;
    }
    if !electron
        && all.iter().any(|e| {
            !e.is_dir
                && e.name
                    .rsplit_once('.')
                    .is_some_and(|(_, x)| ARCHIVE_EXTS.contains(&x))
        })
    {
        score += 0.25;
    }
    let mut biggest = top
        .iter()
        .filter(|e| !e.is_dir)
        .map(|e| e.len)
        .max()
        .unwrap_or(0);
    for e in top.iter().filter(|e| {
        e.is_dir
            && matches!(
                e.name.as_str(),
                "data" | "content" | "paks" | "assets" | "maps" | "movies"
            )
    }) {
        biggest = biggest.max(
            util::list_dir(&e.path)
                .iter()
                .map(|x| x.len)
                .max()
                .unwrap_or(0),
        );
    }
    if biggest > 500 << 20 {
        score += 0.25;
    } else if biggest > 100 << 20 {
        score += 0.12;
    }
    let lp = format!(
        "{}\\",
        dir.to_string_lossy().to_lowercase().replace('/', "\\")
    );
    if [
        "\\games\\",
        "\\game\\",
        "\\my games\\",
        "\\steamapps\\common\\",
        "\\xboxgames\\",
        "\\epic games\\",
        "\\gog games\\",
        "\\ea games\\",
        "\\riot games\\",
        "\\itch\\apps\\",
        "\\itch.io\\",
    ]
    .iter()
    .any(|h| lp.contains(h))
    {
        score += 0.15;
    }

    // choose the executable
    let folder: String = titles::normalize(&dir.file_name()?.to_string_lossy());
    let mut best: Option<(&Entry, f32)> = None;
    for e in &exes {
        if is_tool_exe(&e.name) {
            continue;
        }
        let stem = titles::normalize(e.name.trim_end_matches(".exe"));
        let mut s = 0.0f32;
        if !folder.is_empty()
            && stem.len() > 2
            && (stem.contains(&folder) || folder.contains(&stem))
        {
            s += 3.0;
        }
        if WEAK_EXE.iter().any(|w| e.name.contains(w)) {
            s -= 2.0;
        }
        if shipping(e) {
            s -= 0.5; // the stub in the root starts the same game
        }
        if top.iter().any(|t| std::ptr::eq(t, *e)) {
            s += 0.5;
        }
        s += ((e.len as f64).ln_1p() / 25.0) as f32;
        if best.is_none_or(|(_, b)| s > b) {
            best = Some((e, s));
        }
    }
    let (exe, _) = best?;
    let info = if score > -0.5 {
        sys::exe_info(&exe.path)
    } else {
        sys::ExeInfo::default()
    };
    let described = format!(
        "{} {}",
        info.product_name.as_deref().unwrap_or(""),
        info.description.as_deref().unwrap_or("")
    )
    .to_lowercase();
    if [
        "anti-cheat",
        "anticheat",
        "battleye",
        "easy anti",
        "crash report",
        "uninstall",
        "redistributable",
    ]
    .iter()
    .any(|w| described.contains(w))
    {
        return None;
    }
    if info.company.as_deref().is_some_and(is_game_company) {
        score += 0.3;
    }
    if exe.len > 20 << 20 {
        score += 0.08;
    }
    if score > 0.0
        && top
            .iter()
            .any(|e| e.name.starts_with("unins") && e.name.ends_with(".exe"))
    {
        score += 0.05;
    }
    let title = match info.product_name.as_deref().filter(|p| !generic_product(p)) {
        Some(p) => crate::model::clean_title(p),
        None => titles::title_for_dir(dir, &exe.name),
    };
    Some(Verdict {
        score: score.clamp(0.0, 1.0),
        title,
        exe: exe.path.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn file(p: &Path, bytes: usize) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, vec![0u8; bytes]).unwrap();
    }

    #[test]
    fn unity_game_scores_high() {
        let t = tempfile::tempdir().unwrap();
        let g = t.path().join("Games").join("Lantern Hollow V0.4");
        file(&g.join("Lantern Hollow.exe"), 650_000);
        file(&g.join("UnityPlayer.dll"), 10);
        file(&g.join("UnityCrashHandler64.exe"), 10);
        fs::create_dir_all(g.join("Lantern Hollow_Data")).unwrap();
        let v = classify(&g).unwrap();
        assert!(v.score >= 0.85, "{v:?}");
        assert_eq!(v.title, "Lantern Hollow");
        assert_eq!(util::file_name_lower(&v.exe), "lantern hollow.exe");
    }

    #[test]
    fn unreal_layout_prefers_root_stub() {
        let t = tempfile::tempdir().unwrap();
        let g = t.path().join("Rust Valley");
        file(&g.join("RustValley.exe"), 300_000);
        file(
            &g.join("Engine")
                .join("Binaries")
                .join("ThirdParty")
                .join("x.dll"),
            1,
        );
        file(
            &g.join("RustValley")
                .join("Binaries")
                .join("Win64")
                .join("RustValley-Win64-Shipping.exe"),
            900_000,
        );
        file(
            &g.join("RustValley")
                .join("Content")
                .join("Paks")
                .join("RustValley-WindowsNoEditor.pak"),
            1,
        );
        let v = classify(&g).unwrap();
        assert!(v.score >= 0.7, "{v:?}");
        assert_eq!(util::file_name_lower(&v.exe), "rustvalley.exe");
    }

    #[test]
    fn electron_app_scores_low() {
        let t = tempfile::tempdir().unwrap();
        let g = t.path().join("Chatty");
        file(&g.join("Chatty.exe"), 100);
        file(&g.join("chrome_100_percent.pak"), 10);
        file(&g.join("ffmpeg.dll"), 10);
        let v = classify(&g).unwrap();
        assert_eq!(v.score, 0.0);
    }

    #[test]
    fn store_client_folder_is_not_a_game() {
        let t = tempfile::tempdir().unwrap();
        let g = t.path().join("Steam");
        file(&g.join("steam.exe"), 100);
        file(&g.join("steam_api64.dll"), 10);
        assert!(classify(&g).is_none());
    }

    #[test]
    fn only_tool_executables_gives_none() {
        let t = tempfile::tempdir().unwrap();
        let g = t.path().join("Thing");
        file(&g.join("unins000.exe"), 100);
        file(&g.join("vc_redist.x64.exe"), 100);
        assert!(classify(&g).is_none());
    }

    #[test]
    fn blocked_paths() {
        assert!(is_blocked(Path::new("C:\\Windows\\System32")));
        assert!(is_blocked(Path::new("C:\\Program Files\\WindowsApps")));
        assert!(is_blocked(Path::new(
            "C:\\Users\\u\\AppData\\Local\\Packages\\X"
        )));
        assert!(is_blocked(Path::new(
            "C:\\Users\\u\\AppData\\Local\\Temp\\setup-1234\\Game"
        )));
        assert!(!is_blocked(Path::new("D:\\Games\\Lantern")));
        assert!(!is_blocked(Path::new(
            "C:\\Users\\u\\AppData\\Roaming\\itch\\apps\\x"
        )));
    }

    #[test]
    fn drive_roots_are_never_games() {
        assert!(classify(Path::new("C:\\")).is_none());
    }
}
