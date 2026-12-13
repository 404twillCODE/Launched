//! Rockstar Games: registry install folders written by the Rockstar launcher.

use crate::model::*;
use std::path::PathBuf;
use winreg::enums::*;
use winreg::RegKey;

pub fn detect() -> Vec<Discovered> {
    let mut out = Vec::new();
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    for base in [
        "SOFTWARE\\WOW6432Node\\Rockstar Games",
        "SOFTWARE\\Rockstar Games",
    ] {
        let Ok(k) = hklm.open_subkey(base) else {
            continue;
        };
        for name in k.enum_keys().flatten() {
            if name.to_lowercase().contains("launcher")
                || name.to_lowercase().contains("social club")
            {
                continue;
            }
            let Ok(g) = k.open_subkey(&name) else {
                continue;
            };
            let dir: String = g.get_value("InstallFolder").unwrap_or_default();
            let dir = PathBuf::from(dir.trim_end_matches('\\'));
            if !dir.is_dir() {
                continue;
            }
            let Some(exe) = crate::classify::classify_dir(&dir).and_then(|v| v.exe) else {
                continue;
            };
            let mut d = Discovered::new(
                Platform::Rockstar,
                name.clone(),
                Launch::Exe(exe.clone()),
                "rockstar-registry",
            );
            d.external_id = Some(name);
            d.exe = Some(exe);
            d.install_dir = Some(dir);
            out.push(d);
        }
    }
    out
}
