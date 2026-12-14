//! EA app / Origin: registry install records and `__Installer\installerdata.xml`.

use crate::model::*;
use std::path::{Path, PathBuf};
use winreg::enums::*;
use winreg::RegKey;

fn title_from_installerdata(dir: &Path) -> Option<String> {
    let xml = std::fs::read_to_string(dir.join("__Installer").join("installerdata.xml")).ok()?;
    let i = xml.find("<gameTitle>")?;
    let rest = &xml[i..];
    let j = rest.find("<localization")?;
    let rest = &rest[j..];
    let a = rest.find('>')? + 1;
    let b = rest[a..].find('<')?;
    let t = rest[a..a + b].trim();
    (!t.is_empty()).then(|| t.to_string())
}

pub fn detect(drive_roots: &[PathBuf]) -> Vec<Discovered> {
    let mut dirs: Vec<(Option<String>, PathBuf)> = Vec::new();
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    for base in [
        "SOFTWARE\\WOW6432Node\\EA Games",
        "SOFTWARE\\EA Games",
        "SOFTWARE\\WOW6432Node\\Electronic Arts",
        "SOFTWARE\\Electronic Arts",
    ] {
        let Ok(k) = hklm.open_subkey(base) else {
            continue;
        };
        for name in k.enum_keys().flatten() {
            let Ok(g) = k.open_subkey(&name) else {
                continue;
            };
            let dir: String = g
                .get_value("Install Dir")
                .or_else(|_| g.get_value("InstallDir"))
                .unwrap_or_default();
            if !dir.is_empty() {
                dirs.push((Some(name), PathBuf::from(dir)));
            }
        }
    }
    for d in drive_roots {
        for lib in [
            d.join("Program Files\\EA Games"),
            d.join("EA Games"),
            d.join("Program Files (x86)\\EA Games"),
            d.join("Program Files\\Electronic Arts"),
        ] {
            if let Ok(rd) = std::fs::read_dir(&lib) {
                for e in rd.flatten() {
                    if e.path().is_dir() {
                        dirs.push((None, e.path()));
                    }
                }
            }
        }
    }
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for (reg_name, dir) in dirs {
        if !dir.is_dir() || !seen.insert(crate::db::dir_key(&dir)) {
            continue;
        }
        let Some(v) = crate::classify::classify_dir(&dir) else {
            continue;
        };
        let Some(exe) = v.exe.clone() else { continue };
        let title = title_from_installerdata(&dir)
            .or(reg_name)
            .unwrap_or_else(|| v.title.clone());
        let mut d = Discovered::new(Platform::Ea, title, Launch::Exe(exe.clone()), "ea-registry");
        d.exe = Some(exe);
        d.install_dir = Some(dir);
        out.push(d);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reads_installerdata_title() {
        let t = crate::testutil::tmp().unwrap();
        std::fs::create_dir_all(t.path().join("__Installer")).unwrap();
        std::fs::write(t.path().join("__Installer").join("installerdata.xml"),
            "<DiPManifest><gameTitles><gameTitle><localization locale=\"en_US\">Mass Effect Legendary</localization></gameTitle></gameTitles></DiPManifest>").unwrap();
        assert_eq!(
            title_from_installerdata(t.path()).as_deref(),
            Some("Mass Effect Legendary")
        );
    }
}
