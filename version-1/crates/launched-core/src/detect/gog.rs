//! GOG: per-game registry keys written by the installer (works with or without Galaxy).

use crate::model::*;
use std::path::PathBuf;
use winreg::enums::*;
use winreg::RegKey;

pub fn detect() -> Vec<Discovered> {
    let mut out = Vec::new();
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    for base in [
        "SOFTWARE\\WOW6432Node\\GOG.com\\Games",
        "SOFTWARE\\GOG.com\\Games",
    ] {
        let Ok(games) = hklm.open_subkey(base) else {
            continue;
        };
        for name in games.enum_keys().flatten() {
            let Ok(k) = games.open_subkey(&name) else {
                continue;
            };
            let depends: String = k.get_value("dependsOn").unwrap_or_default();
            if !depends.trim().is_empty() {
                continue; // DLC
            }
            let title: String = k.get_value("gameName").unwrap_or_default();
            let path: String = k.get_value("path").unwrap_or_default();
            let exe: String = k.get_value("exe").unwrap_or_default();
            if title.is_empty() || path.is_empty() {
                continue;
            }
            let dir = PathBuf::from(path);
            let exe_path = if exe.is_empty() {
                None
            } else {
                Some(PathBuf::from(exe))
            };
            let launch = match &exe_path {
                Some(e) => Launch::Exe(e.clone()),
                None => match crate::classify::classify_dir(&dir).and_then(|v| v.exe) {
                    Some(e) => Launch::Exe(e),
                    None => continue,
                },
            };
            let mut d = Discovered::new(Platform::Gog, title, launch, "gog-registry");
            d.external_id = Some(name);
            d.exe = exe_path;
            d.install_dir = Some(dir);
            out.push(d);
        }
    }
    out
}
