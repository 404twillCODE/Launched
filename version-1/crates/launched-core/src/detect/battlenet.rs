//! Battle.net: Blizzard/Activision titles from their uninstall registry records.

use crate::model::*;
use std::path::PathBuf;
use winreg::enums::*;
use winreg::RegKey;

/// Battle.net product codes for `battlenet://<code>` launches.
fn product_code(title: &str) -> Option<&'static str> {
    let t = title.to_lowercase();
    let table: &[(&str, &str)] = &[
        ("world of warcraft", "WoW"),
        ("diablo iv", "Fen"),
        ("diablo ii: resurrected", "OSI"),
        ("diablo iii", "D3"),
        ("overwatch", "Pro"),
        ("hearthstone", "WTCG"),
        ("starcraft ii", "S2"),
        ("starcraft remastered", "S1"),
        ("warcraft iii", "W3"),
        ("heroes of the storm", "Hero"),
    ];
    table
        .iter()
        .find(|(n, _)| t.starts_with(n))
        .map(|(_, c)| *c)
}

pub fn detect() -> Vec<Discovered> {
    let mut out = Vec::new();
    for (hive, view) in [
        (HKEY_LOCAL_MACHINE, KEY_READ | KEY_WOW64_32KEY),
        (HKEY_LOCAL_MACHINE, KEY_READ | KEY_WOW64_64KEY),
        (HKEY_CURRENT_USER, KEY_READ),
    ] {
        let root = RegKey::predef(hive);
        let Ok(un) = root.open_subkey_with_flags(
            "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
            view,
        ) else {
            continue;
        };
        for name in un.enum_keys().flatten() {
            let Ok(k) = un.open_subkey(&name) else {
                continue;
            };
            let publisher: String = k.get_value("Publisher").unwrap_or_default();
            if !publisher.to_lowercase().contains("blizzard entertainment") {
                continue;
            }
            let title: String = k.get_value("DisplayName").unwrap_or_default();
            if title.is_empty() || title.to_lowercase().contains("battle.net") {
                continue;
            }
            let loc: String = k.get_value("InstallLocation").unwrap_or_default();
            let dir = PathBuf::from(loc);
            if !dir.is_dir() {
                continue;
            }
            let exe = crate::classify::classify_dir(&dir).and_then(|v| v.exe);
            let launch = match (product_code(&title), &exe) {
                (Some(code), _) => Launch::Uri(format!("battlenet://{code}")),
                (None, Some(e)) => Launch::Exe(e.clone()),
                _ => continue,
            };
            let mut d = Discovered::new(Platform::BattleNet, title, launch, "battlenet-registry");
            d.external_id = Some(name);
            d.exe = exe;
            d.install_dir = Some(dir);
            out.push(d);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn maps_codes() {
        assert_eq!(product_code("World of Warcraft"), Some("WoW"));
        assert_eq!(product_code("Diablo IV"), Some("Fen"));
        assert_eq!(product_code("Some Other Game"), None);
    }
}
