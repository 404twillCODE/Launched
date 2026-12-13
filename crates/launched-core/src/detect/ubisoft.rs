//! Ubisoft Connect: `HKLM\…\Ubisoft\Launcher\Installs\<id>` plus the matching uninstall entry for the title.

use crate::model::*;
use std::path::PathBuf;
use winreg::enums::*;
use winreg::RegKey;

pub fn detect() -> Vec<Discovered> {
    let mut out = Vec::new();
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let Ok(installs) = hklm.open_subkey("SOFTWARE\\WOW6432Node\\Ubisoft\\Launcher\\Installs")
    else {
        return out;
    };
    for id in installs.enum_keys().flatten() {
        let Ok(k) = installs.open_subkey(&id) else {
            continue;
        };
        let dir: String = k.get_value("InstallDir").unwrap_or_default();
        if dir.is_empty() {
            continue;
        }
        let dir = PathBuf::from(dir.replace('/', "\\"));
        if !dir.is_dir() {
            continue;
        }
        let uninstall =
            format!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Uplay Install {id}");
        let title = ["SOFTWARE\\WOW6432Node", "SOFTWARE"]
            .iter()
            .find_map(|b| {
                let p = uninstall.replacen("SOFTWARE", b, 1);
                hklm.open_subkey(p)
                    .ok()?
                    .get_value::<String, _>("DisplayName")
                    .ok()
            })
            .or_else(|| {
                dir.file_name()
                    .map(|n| crate::classify::pretty_title(&n.to_string_lossy()))
            });
        let Some(title) = title else { continue };
        let mut d = Discovered::new(
            Platform::Ubisoft,
            title,
            Launch::Uri(format!("uplay://launch/{id}/0")),
            "ubisoft-registry",
        );
        d.external_id = Some(id);
        d.install_dir = Some(dir);
        out.push(d);
    }
    out
}
