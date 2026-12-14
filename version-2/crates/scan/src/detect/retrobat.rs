//! RetroBat (EmulationStation-based frontend): locating installs, its ROM folder, system list,
//! `gamelist.xml` names and box art. RetroBat starts a ROM with
//! `emulatorLauncher.exe -system <folder> -rom "<path>"`, which picks and configures the emulator.

use super::{Ctx, UNINSTALL};
use crate::sys::Hive;
use crate::util;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub fn is_root(dir: &Path) -> bool {
    dir.join("roms").is_dir()
        && (dir.join("retrobat.exe").is_file() || dir.join("emulationstation").is_dir())
}

/// Places a RetroBat install might be: its registry keys, uninstall entry and usual folders.
pub fn candidates(cx: &Ctx) -> Vec<PathBuf> {
    let reg = &cx.env.registry;
    let mut out: Vec<PathBuf> = Vec::new();
    for v in ["LatestKnownInstallPath", "InstallPath", "Path"] {
        out.extend(
            reg.string(Hive::CurrentUser, "Software\\RetroBat", v)
                .and_then(|p| util::path_from_record(&p)),
        );
    }
    for hive in [Hive::CurrentUser, Hive::LocalMachine, Hive::LocalMachine32] {
        for k in reg.subkeys(hive, UNINSTALL) {
            let key = format!("{UNINSTALL}\\{k}");
            let name = reg.string(hive, &key, "DisplayName").unwrap_or_default();
            if k.to_lowercase().contains("retrobat") || name.to_lowercase().contains("retrobat") {
                out.extend(
                    reg.string(hive, &key, "InstallLocation")
                        .and_then(|p| util::path_from_record(&p)),
                );
            }
        }
    }
    let mut bases: Vec<PathBuf> = cx.env.drives.clone();
    if let Some(u) = &cx.env.user_profile {
        bases.extend(["", "Desktop", "Documents", "Downloads", "Games"].map(|s| u.join(s)));
    }
    bases.extend(cx.opts.folders.iter().cloned());
    for b in &bases {
        out.push(b.clone());
        for rel in [
            "RetroBat",
            "Emulation\\RetroBat",
            "Emulators\\RetroBat",
            "Games\\RetroBat",
            "Program Files\\RetroBat",
        ] {
            out.push(b.join(rel));
        }
    }
    out
}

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

/// The ROM folder: `ROMDirectory` in `es_settings.cfg` when set, else `<root>\roms`.
pub fn roms_dir(root: &Path) -> PathBuf {
    let cfg = util::read_text(
        &root
            .join("emulationstation")
            .join(".emulationstation")
            .join("es_settings.cfg"),
    );
    if let Some(text) = cfg {
        for line in text.split('<').filter(|t| t.contains("\"ROMDirectory\"")) {
            if let Some(v) = util::xml_attr(line, "value").and_then(|v| util::path_from_record(&v))
            {
                let p = if v.is_absolute() { v } else { root.join(v) };
                if p.is_dir() {
                    return p;
                }
            }
        }
    }
    root.join("roms")
}

/// A console from RetroBat's own `es_systems.cfg`.
#[derive(Debug, Clone, PartialEq)]
pub struct EsSystem {
    pub fullname: String,
    pub exts: Vec<String>,
}

/// RetroBat's systems by folder name (lower case). PC, port and shortcut systems are left out:
/// their entries are programs or links, not ROMs.
pub fn systems(root: &Path) -> HashMap<String, EsSystem> {
    let text = [
        "emulationstation\\.emulationstation\\es_systems.cfg",
        "system\\templates\\emulationstation\\es_systems.cfg",
    ]
    .iter()
    .find_map(|r| util::read_text(&root.join(r)))
    .unwrap_or_default();
    parse_systems(&text)
}

pub fn parse_systems(text: &str) -> HashMap<String, EsSystem> {
    const NOT_ROMS: &[&str] = &[
        "lnk", "bat", "cmd", "exe", "url", "ps1", "sh", "game", "pc", "steam", "epic", "gog",
        "amazon", "eagames", "libretro",
    ];
    let mut out = HashMap::new();
    for block in text.split("<system>").skip(1) {
        let block = block.split("</system>").next().unwrap_or(block);
        let (Some(name), Some(exts)) = (
            util::xml_text(block, "name"),
            util::xml_text(block, "extension"),
        ) else {
            continue;
        };
        let exts: Vec<String> = exts
            .split_whitespace()
            .map(|e| e.trim_start_matches('.').to_lowercase())
            .filter(|e| !e.is_empty())
            .collect();
        let pc = util::xml_text(block, "platform").is_some_and(|p| p.eq_ignore_ascii_case("pc"));
        if pc || exts.iter().any(|e| NOT_ROMS.contains(&e.as_str())) {
            continue;
        }
        let fullname = util::xml_text(block, "fullname").unwrap_or_else(|| name.clone());
        out.insert(name.to_lowercase(), EsSystem { fullname, exts });
    }
    out
}

/// One `<game>` of a `gamelist.xml`.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Listed {
    pub name: Option<String>,
    pub thumbnail: Option<String>,
    pub hidden: bool,
}

/// Lower-case, backslashes, no leading `.\`: how gamelist paths are compared.
pub fn rel_key(p: &str) -> String {
    let s = p.replace('/', "\\").to_lowercase();
    s.strip_prefix(".\\").unwrap_or(&s).to_string()
}

pub fn gamelist(sys_dir: &Path) -> HashMap<String, Listed> {
    util::read_text(&sys_dir.join("gamelist.xml"))
        .map(|t| parse_gamelist(&t))
        .unwrap_or_default()
}

pub fn parse_gamelist(text: &str) -> HashMap<String, Listed> {
    let mut out = HashMap::new();
    for chunk in text.split("<game").skip(1) {
        // `<game>` / `<game id=...>`, not `<gameList>`
        if !chunk.starts_with(['>', ' ', '\t', '\r', '\n']) {
            continue;
        }
        let block = chunk.split("</game>").next().unwrap_or(chunk);
        let Some(path) = util::xml_text(block, "path") else {
            continue;
        };
        out.insert(
            rel_key(&path),
            Listed {
                name: util::xml_text(block, "name"),
                thumbnail: util::xml_text(block, "thumbnail")
                    .or_else(|| util::xml_text(block, "image")),
                hidden: util::xml_text(block, "hidden")
                    .is_some_and(|h| h.eq_ignore_ascii_case("true")),
            },
        );
    }
    out
}

const ART_DIRS: &[&str] = &[
    "media\\box2dfront",
    "media\\covers",
    "media\\boxart",
    "media\\box2d",
    "media\\thumbnails",
    "images",
    "downloaded_images",
];
const ART_SUFFIXES: &[&str] = &["", "-thumb", "-boxart", "-cover"];
const ART_EXTS: &[&str] = &["png", "jpg", "jpeg", "webp"];

/// Box art for a ROM: the gamelist's picture first, then the usual media folders.
pub fn cover(sys_dir: &Path, stem: &str, listed: Option<&str>) -> Option<PathBuf> {
    if let Some(p) = listed.and_then(util::path_from_record) {
        let rel = p.to_string_lossy().trim_start_matches(".\\").to_string();
        let p = if p.is_absolute() {
            p
        } else {
            sys_dir.join(rel)
        };
        if p.is_file() {
            return Some(p);
        }
    }
    for d in ART_DIRS {
        let dir = sys_dir.join(d);
        if !dir.is_dir() {
            continue;
        }
        for suf in ART_SUFFIXES {
            for ext in ART_EXTS {
                let p = dir.join(format!("{stem}{suf}.{ext}"));
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gamelist_entries() {
        let g = parse_gamelist(include_str!("../../tests/fixtures/retrobat/gamelist.xml"));
        assert_eq!(g.len(), 2);
        let e = &g["quest, the - part ii (europe).zip"];
        assert_eq!(e.name.as_deref(), Some("The Quest: Part II"));
        assert!(g["hidden thing (usa).zip"].hidden);
    }

    #[test]
    fn system_list_skips_pc_entries() {
        let s = parse_systems(include_str!("../../tests/fixtures/retrobat/es_systems.cfg"));
        assert_eq!(s.len(), 2);
        assert_eq!(s["gb"].exts, ["gb", "zip", "7z"]);
        assert_eq!(s["oddconsole"].fullname, "Odd Console");
    }

    #[test]
    fn rom_dir_setting() {
        let t = tempfile::tempdir().unwrap();
        let custom = t.path().join("Elsewhere ROMs");
        std::fs::create_dir_all(&custom).unwrap();
        let cfg = include_str!("../../tests/fixtures/retrobat/es_settings.cfg")
            .replace("{ROMS}", &custom.to_string_lossy());
        crate::detect::testing::write(
            &t.path()
                .join("emulationstation")
                .join(".emulationstation")
                .join("es_settings.cfg"),
            &cfg,
        );
        assert_eq!(roms_dir(t.path()), custom);
        assert_eq!(
            roms_dir(&t.path().join("nope")),
            t.path().join("nope").join("roms")
        );
    }
}
