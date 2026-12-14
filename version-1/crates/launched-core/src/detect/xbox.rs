//! Xbox app / PC Game Pass / Microsoft Store (GDK) games via `MicrosoftGame.config`
//! and the package registry (needed for the package family name used to launch).

use crate::model::*;
use quick_xml::events::Event;
use quick_xml::Reader;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use winreg::enums::*;
use winreg::RegKey;

#[derive(Debug, Default, PartialEq)]
pub struct GameConfig {
    pub identity_name: String,
    pub display_name: Option<String>,
    pub app_id: String,
    pub exe_name: Option<String>,
    pub store_id: Option<String>,
}

pub fn parse_config(xml: &str) -> Option<GameConfig> {
    let mut r = Reader::from_str(xml);
    let mut cfg = GameConfig {
        app_id: "Game".into(),
        ..Default::default()
    };
    let mut in_store = false;
    let mut first_exe = true;
    loop {
        match r.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e)) => {
                let name = e.name().as_ref().to_string();
                let attr = |key: &str| -> Option<String> {
                    e.attributes()
                        .flatten()
                        .find(|a| a.key.as_ref() == key)
                        .and_then(|a| {
                            a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                                .ok()
                                .map(|v| v.into_owned())
                        })
                };
                match name.as_str() {
                    "Identity" => cfg.identity_name = attr("Name").unwrap_or_default(),
                    "ShellVisuals" => cfg.display_name = attr("DefaultDisplayName"),
                    "Executable" if first_exe => {
                        if let Some(id) = attr("Id") {
                            cfg.app_id = id;
                        }
                        cfg.exe_name = attr("Name");
                        first_exe = false;
                    }
                    "StoreId" => in_store = true,
                    _ => {}
                }
            }
            Ok(Event::Text(t)) if in_store => {
                cfg.store_id = Some(
                    t.xml_content(quick_xml::XmlVersion::Implicit1_0)
                        .trim()
                        .to_string(),
                );
                in_store = false;
            }
            Ok(Event::End(_)) => in_store = false,
            Ok(Event::Eof) => break,
            Err(_) => return None,
            _ => {}
        }
    }
    (!cfg.identity_name.is_empty()).then_some(cfg)
}

/// package name -> package family name (`Name_PublisherId`), from the registered packages.
fn registered_families() -> HashMap<String, String> {
    let mut map = HashMap::new();
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let Ok(k) = hkcu.open_subkey(
        "Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppModel\\Repository\\Packages",
    ) else {
        return map;
    };
    for full in k.enum_keys().flatten() {
        // Name_Version_Arch_ResourceId_PublisherId
        let parts: Vec<&str> = full.split('_').collect();
        if parts.len() >= 5 {
            let name = parts[0].to_string();
            let publisher = parts[parts.len() - 1];
            map.entry(name.clone())
                .or_insert_with(|| format!("{name}_{publisher}"));
        }
    }
    map
}

/// `X:\XboxGames` on every given drive plus extra user-provided library roots.
pub fn library_roots(drives: &[PathBuf]) -> Vec<PathBuf> {
    drives
        .iter()
        .map(|d| d.join("XboxGames"))
        .filter(|p| p.is_dir())
        .collect()
}

/// Registered packages with their install folder: (package name, family name, root folder).
/// Game Pass titles installed under `C:\\Program Files\\WindowsApps` live here, not in `XboxGames`.
fn registered_packages() -> Vec<(String, String, PathBuf)> {
    let mut out = Vec::new();
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let Ok(k) = hkcu.open_subkey(
        "Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppModel\\Repository\\Packages",
    ) else {
        return out;
    };
    for full in k.enum_keys().flatten() {
        let parts: Vec<&str> = full.split('_').collect();
        if parts.len() < 5 {
            continue;
        }
        let Ok(sub) = k.open_subkey(&full) else {
            continue;
        };
        let Ok(root) = sub.get_value::<String, _>("PackageRootFolder") else {
            continue;
        };
        let name = parts[0].to_string();
        let family = format!("{name}_{}", parts[parts.len() - 1]);
        out.push((name, family, PathBuf::from(root)));
    }
    out
}

fn from_package(name: &str, family: &str, root: &Path) -> Option<Discovered> {
    let xml = std::fs::read_to_string(root.join("MicrosoftGame.config")).ok()?;
    let cfg = parse_config(&xml)?;
    // DLC and tracker packages carry a config but no executable of their own
    let exe = cfg.exe_name.as_deref().filter(|e| !e.trim().is_empty())?;
    if !root.join(exe).is_file() {
        return None;
    }
    let tail = name.rsplit('.').next().unwrap_or(name);
    let title = cfg
        .display_name
        .filter(|n| !n.starts_with("ms-resource:") && !n.trim().is_empty())
        .unwrap_or_else(|| crate::classify::pretty_title(tail));
    let mut d = Discovered::new(
        Platform::Xbox,
        title,
        Launch::Uri(format!("shell:AppsFolder\\{family}!{}", cfg.app_id)),
        "xbox-package",
    );
    d.external_id = Some(family.to_string());
    d.install_dir = Some(root.to_path_buf());
    Some(d)
}

pub fn detect(drive_roots: &[PathBuf]) -> Vec<Discovered> {
    let families = registered_families();
    let mut out = Vec::new();
    for root in library_roots(drive_roots) {
        let Ok(rd) = std::fs::read_dir(&root) else {
            continue;
        };
        for e in rd.flatten() {
            let content = e.path().join("Content");
            if !content.is_dir() {
                continue;
            }
            if let Some(d) = from_content(
                &content,
                &e.file_name().to_string_lossy(),
                &families,
                Platform::Xbox,
            ) {
                out.push(d);
            }
        }
    }
    // Packages installed outside XboxGames (Game Pass titles in WindowsApps, other store roots)
    for (name, family, root) in registered_packages() {
        if out
            .iter()
            .any(|d| d.external_id.as_deref() == Some(family.as_str()))
        {
            continue;
        }
        if let Some(d) = from_package(&name, &family, &root) {
            out.push(d);
        }
    }
    out
}

fn from_content(
    content: &Path,
    folder: &str,
    families: &HashMap<String, String>,
    platform: Platform,
) -> Option<Discovered> {
    let xml = std::fs::read_to_string(content.join("MicrosoftGame.config")).ok()?;
    let cfg = match parse_config(&xml) {
        Some(c) => c,
        None => {
            tracing::warn!("unreadable MicrosoftGame.config in {}", content.display());
            return None;
        }
    };
    let pfn = families.get(&cfg.identity_name)?;
    let title = cfg
        .display_name
        .filter(|n| !n.starts_with("ms-resource:") && !n.trim().is_empty())
        .unwrap_or_else(|| crate::classify::pretty_title(folder));
    let mut d = Discovered::new(
        platform,
        title,
        Launch::Uri(format!("shell:AppsFolder\\{pfn}!{}", cfg.app_id)),
        "xbox-gameconfig",
    );
    d.external_id = Some(pfn.clone());
    d.install_dir = Some(content.to_path_buf());
    Some(d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_game_config() {
        let xml = r#"<?xml version="1.0"?><Game configVersion="1"><Identity Name="Microsoft.Foo" Publisher="CN=X" Version="1.0.0.0"/>
        <ExecutableList><Executable Name="Foo.exe" Id="Game" TargetDeviceFamily="PC"/></ExecutableList>
        <ShellVisuals DefaultDisplayName="Foo Game" PublisherDisplayName="X"/><StoreId>9ABCDEF</StoreId></Game>"#;
        let c = parse_config(xml).unwrap();
        assert_eq!(c.identity_name, "Microsoft.Foo");
        assert_eq!(c.display_name.as_deref(), Some("Foo Game"));
        assert_eq!(c.app_id, "Game");
        assert_eq!(c.exe_name.as_deref(), Some("Foo.exe"));
        assert_eq!(c.store_id.as_deref(), Some("9ABCDEF"));

        assert!(parse_config("not xml").is_none());
    }
}
