//! RetroBat support: locating an install, its launcher, gamelist.xml metadata and media art.
//! RetroBat starts a ROM with `emulatorLauncher.exe -system <folder> -rom "<path>"`
//! (the same command line EmulationStation uses), which picks and configures the emulator.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use winreg::enums::*;
use winreg::RegKey;

/// A folder is a RetroBat install if it has a `roms` folder next to the frontend.
pub fn is_retrobat_root(dir: &Path) -> bool {
    dir.join("roms").is_dir()
        && (dir.join("retrobat.exe").is_file() || dir.join("emulationstation").is_dir())
}

/// Folders that might hold an install: registry, running processes and common locations.
pub fn candidate_roots(drives: &[PathBuf], extra: &[PathBuf]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    if let Ok(k) = RegKey::predef(HKEY_CURRENT_USER).open_subkey("Software\\RetroBat") {
        for name in ["LatestKnownInstallPath", "InstallPath", "Path"] {
            if let Ok(v) = k.get_value::<String, _>(name) {
                out.push(PathBuf::from(v));
            }
        }
    }
    for (hive, sub) in [
        (
            HKEY_CURRENT_USER,
            "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
        ),
        (
            HKEY_LOCAL_MACHINE,
            "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
        ),
    ] {
        let Ok(k) = RegKey::predef(hive).open_subkey(sub) else {
            continue;
        };
        for n in k.enum_keys().flatten() {
            let Ok(s) = k.open_subkey(&n) else { continue };
            let dn: String = s.get_value("DisplayName").unwrap_or_default();
            if n.to_lowercase().contains("retrobat") || dn.to_lowercase().contains("retrobat") {
                if let Ok(l) = s.get_value::<String, _>("InstallLocation") {
                    out.push(PathBuf::from(l));
                }
            }
        }
    }
    for p in running_roots() {
        out.push(p);
    }
    let mut homes: Vec<PathBuf> = Vec::new();
    if let Some(h) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        homes.extend(["", "Desktop", "Documents", "Downloads", "Games"].map(|s| h.join(s)));
    }
    for base in drives.iter().chain(extra.iter()).chain(homes.iter()) {
        for rel in [
            "RetroBat",
            "retrobat",
            "Emulation\\RetroBat",
            "Emulators\\RetroBat",
            "Games\\RetroBat",
            "Program Files\\RetroBat",
            "Program Files (x86)\\RetroBat",
        ] {
            out.push(base.join(rel));
        }
        out.push(base.clone());
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|p| seen.insert(p.to_string_lossy().to_lowercase()));
    out
}

/// Install folders of RetroBat processes that are running right now.
fn running_roots() -> Vec<PathBuf> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_exe(UpdateKind::OnlyIfNotSet),
    );
    let mut out = Vec::new();
    for p in sys.processes().values() {
        let Some(exe) = p.exe() else { continue };
        let name = exe
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        if matches!(
            name.as_str(),
            "retrobat.exe" | "emulationstation.exe" | "emulatorlauncher.exe"
        ) {
            let dir = exe.parent();
            out.extend(dir.map(Path::to_path_buf));
            out.extend(dir.and_then(Path::parent).map(Path::to_path_buf));
        }
    }
    out
}

/// `emulatorLauncher.exe` of an install.
pub fn launcher(root: &Path) -> Option<PathBuf> {
    [
        "emulationstation\\emulatorLauncher.exe",
        "system\\emulatorLauncher.exe",
        "emulatorLauncher.exe",
    ]
    .iter()
    .map(|r| root.join(r))
    .find(|p| p.is_file())
}

/// The ROM folder RetroBat uses: `es_settings.cfg` may point it away from `<root>\roms`.
pub fn roms_dir(root: &Path) -> PathBuf {
    let cfg = root.join("emulationstation\\.emulationstation\\es_settings.cfg");
    if let Ok(text) = std::fs::read_to_string(cfg) {
        if let Some(i) = text.find("name=\"ROMDirectory\"") {
            let rest = &text[i..];
            if let Some(v) = attr(rest.split('>').next().unwrap_or(""), "value") {
                let p = PathBuf::from(v.replace('/', "\\"));
                let p = if p.is_absolute() { p } else { root.join(p) };
                if p.is_dir() {
                    return p;
                }
            }
        }
    }
    root.join("roms")
}

fn attr(tag: &str, name: &str) -> Option<String> {
    let key = format!("{name}=\"");
    let i = tag.find(&key)? + key.len();
    let end = tag[i..].find('"')?;
    Some(decode(&tag[i..i + end]))
}

pub fn decode(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn tag_text(block: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}>");
    let i = block.find(&open)? + open.len();
    let end = block[i..].find(&format!("</{tag}>"))?;
    let t = decode(block[i..i + end].trim());
    (!t.is_empty()).then_some(t)
}

/// One `<game>` entry of a `gamelist.xml`.
#[derive(Debug, Default, Clone)]
pub struct GameEntry {
    pub name: Option<String>,
    pub thumb: Option<String>,
    pub hidden: bool,
}

/// `gamelist.xml` of a system folder, keyed by ROM path relative to that folder
/// (lower case, backslashes, no leading `.\`).
pub fn read_gamelist(sys_dir: &Path) -> HashMap<String, GameEntry> {
    let mut out = HashMap::new();
    let Ok(text) = std::fs::read_to_string(sys_dir.join("gamelist.xml")) else {
        return out;
    };
    for chunk in text.split("<game").skip(1) {
        // `<game>` or `<game id=..>`, but not `<gameList>`
        if !(chunk.starts_with('>') || chunk.starts_with(char::is_whitespace)) {
            continue;
        }
        let block = chunk.split("</game>").next().unwrap_or(chunk);
        let Some(path) = tag_text(block, "path") else {
            continue;
        };
        out.insert(
            rel_key(&path),
            GameEntry {
                name: tag_text(block, "name"),
                thumb: tag_text(block, "thumbnail"),
                hidden: tag_text(block, "hidden").is_some_and(|h| h.eq_ignore_ascii_case("true")),
            },
        );
    }
    out
}

pub fn rel_key(p: &str) -> String {
    let s = p.replace('/', "\\").to_lowercase();
    s.strip_prefix(".\\").unwrap_or(&s).to_string()
}

// Box art only: RetroBat's `-image` files are screenshots, `-thumb` is the portrait box.
const ART_DIRS: &[&str] = &[
    "media\\box2dfront",
    "media\\covers",
    "media\\boxart",
    "media\\box2d",
    "media\\mixrbv2",
    "media\\mixrbv1",
    "media\\thumbnails",
    "images",
    "downloaded_images",
    "downloaded_media\\box2dfront",
];
const ART_SUFFIXES: &[&str] = &["-thumb", "", "-boxart", "-cover", "-box"];
const ART_EXTS: &[&str] = &["png", "jpg", "jpeg", "webp"];

/// Cover art for a ROM: the gamelist's `<thumbnail>` first, then the conventional media folders.
pub fn find_cover(sys_dir: &Path, stem: &str, listed: Option<&str>) -> Option<PathBuf> {
    if let Some(img) = listed {
        let img = img.replace('/', "\\");
        let p = PathBuf::from(img.strip_prefix(".\\").unwrap_or(&img));
        let p = if p.is_absolute() { p } else { sys_dir.join(p) };
        if p.is_file() {
            return Some(p);
        }
    }
    for dir in ART_DIRS {
        let d = sys_dir.join(dir);
        if !d.is_dir() {
            continue;
        }
        for suf in ART_SUFFIXES {
            for ext in ART_EXTS {
                let p = d.join(format!("{stem}{suf}.{ext}"));
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    None
}

/// A system as described by RetroBat's `es_systems.cfg`.
#[derive(Debug, Clone)]
pub struct EsSystem {
    pub fullname: String,
    pub exts: Vec<String>,
}

/// Systems RetroBat can run, keyed by folder name (lower case). PC stores, ports and
/// script-style systems are left out: those are not ROMs.
pub fn read_systems(root: &Path) -> HashMap<String, EsSystem> {
    let mut out = HashMap::new();
    let text = [
        "emulationstation\\.emulationstation\\es_systems.cfg",
        "system\\templates\\emulationstation\\es_systems.cfg",
    ]
    .iter()
    .find_map(|r| std::fs::read_to_string(root.join(r)).ok())
    .unwrap_or_default();
    const NOT_ROMS: &[&str] = &[
        ".lnk",
        ".bat",
        ".cmd",
        ".sh",
        ".exe",
        ".libretro",
        ".steam",
        ".epic",
        ".url",
        ".ps1",
        ".pc",
        ".game",
        ".gog",
        ".amazon",
        ".eagames",
    ];
    for block in text.split("<system>").skip(1) {
        let block = block.split("</system>").next().unwrap_or(block);
        let (Some(name), Some(exts)) = (tag_text(block, "name"), tag_text(block, "extension"))
        else {
            continue;
        };
        let exts: Vec<String> = exts.split_whitespace().map(|e| e.to_lowercase()).collect();
        let pc = tag_text(block, "platform").is_some_and(|p| p.eq_ignore_ascii_case("pc"));
        if pc || exts.iter().any(|e| NOT_ROMS.contains(&e.as_str())) {
            continue;
        }
        out.insert(
            name.to_lowercase(),
            EsSystem {
                fullname: tag_text(block, "fullname").unwrap_or_else(|| name.clone()),
                exts: exts
                    .iter()
                    .map(|e| e.trim_start_matches('.').to_string())
                    .collect(),
            },
        );
    }
    out
}
