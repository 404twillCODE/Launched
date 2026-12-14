//! Xbox app / PC Game Pass / Microsoft Store games built with the GDK.
//!
//! Each drive's `.GamingRoot` file names the folder the Xbox app installs to (`XboxGames` by
//! default, but any name the user picked). Every game folder there has a `Content` folder with a
//! `MicrosoftGame.config`. Games are started through their package family name
//! (`shell:AppsFolder\<family>!<app id>`), which comes from the registered-packages registry key;
//! that key also lists games installed elsewhere (for example under `WindowsApps`).

use super::Ctx;
use crate::model::{Install, Launch, Platform, Source};
use crate::sys::Hive;
use crate::{titles, util};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

const PACKAGES: &str =
    "Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppModel\\Repository\\Packages";

#[derive(Debug, Default, PartialEq)]
pub struct GameConfig {
    pub identity: String,
    pub display_name: Option<String>,
    pub exe: Option<String>,
    pub app_id: String,
}

/// Reads the parts of a `MicrosoftGame.config` the scanner needs.
pub fn parse_config(xml: &str) -> Option<GameConfig> {
    let tag = |name: &str| -> Option<&str> {
        let open = format!("<{name}");
        let mut from = 0;
        loop {
            let i = from + xml[from..].find(&open)?;
            let rest = &xml[i + open.len()..];
            if rest.starts_with(|c: char| c.is_whitespace() || c == '/' || c == '>') {
                return Some(&rest[..rest.find('>')?]);
            }
            from = i + open.len();
        }
    };
    let identity = util::xml_attr(tag("Identity")?, "Name")?.trim().to_string();
    if identity.is_empty() {
        return None;
    }
    let display_name = tag("ShellVisuals")
        .and_then(|t| util::xml_attr(t, "DefaultDisplayName"))
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty() && !n.to_lowercase().starts_with("ms-resource:"));
    let first_exe = tag("Executable");
    Some(GameConfig {
        identity,
        display_name,
        exe: first_exe
            .and_then(|t| util::xml_attr(t, "Name"))
            .filter(|n| !n.trim().is_empty()),
        app_id: first_exe
            .and_then(|t| util::xml_attr(t, "Id"))
            .unwrap_or_else(|| "Game".into()),
    })
}

/// The install folders named by a drive's `.GamingRoot` (relative to the drive root).
pub fn gaming_roots(drive: &Path) -> Vec<PathBuf> {
    let Ok(b) = std::fs::read(drive.join(".GamingRoot")) else {
        return Vec::new();
    };
    if b.len() < 10 || &b[0..4] != b"RGBX" || b.len() > 64 * 1024 {
        return Vec::new();
    }
    let units: Vec<u16> = b[8..]
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    units
        .split(|&u| u == 0)
        .map(String::from_utf16_lossy)
        .map(|s| s.trim().trim_start_matches('\\').to_string())
        .filter(|s| !s.is_empty() && !s.contains(".."))
        .map(|s| drive.join(s))
        .filter(|p| p.is_dir())
        .collect()
}

/// A registered package: name, family name and the folder it is installed in.
#[derive(Debug, Clone)]
struct Package {
    name: String,
    family: String,
    root: Option<PathBuf>,
}

fn packages(cx: &Ctx) -> Vec<Package> {
    let reg = &cx.env.registry;
    reg.subkeys(Hive::CurrentUser, PACKAGES)
        .into_iter()
        .filter_map(|full| {
            // Name_Version_Architecture_ResourceId_PublisherId
            let parts: Vec<&str> = full.split('_').collect();
            if parts.len() < 5 {
                return None;
            }
            let name = parts[0].to_string();
            let family = format!("{name}_{}", parts[parts.len() - 1]);
            let root = reg
                .string(
                    Hive::CurrentUser,
                    &format!("{PACKAGES}\\{full}"),
                    "PackageRootFolder",
                )
                .and_then(|r| util::path_from_record(&r));
            Some(Package { name, family, root })
        })
        .collect()
}

/// A game from a folder holding `MicrosoftGame.config`, when its executable is really there
/// (add-ons and Game Pass "trackers" carry a config but no program).
fn game_in(content: &Path, family: &str, fallback_title: &str, source: Source) -> Option<Install> {
    let cfg = parse_config(&util::read_text(&content.join("MicrosoftGame.config"))?)?;
    let exe_rel = cfg.exe.as_deref()?.replace('/', "\\");
    let exe = content.join(&exe_rel);
    if !exe.is_file() {
        return None;
    }
    let title = cfg
        .display_name
        .unwrap_or_else(|| titles::pretty(fallback_title));
    Some(
        Install::new(
            Platform::Xbox,
            title,
            Launch::uri(format!("shell:AppsFolder\\{family}!{}", cfg.app_id)),
            source,
        )
        .with_id(family)
        .with_dir(content)
        .with_exe(Some(exe)),
    )
}

pub fn detect(cx: &Ctx) -> Vec<Install> {
    let pkgs = packages(cx);
    let family_of: HashMap<String, String> = pkgs
        .iter()
        .map(|p| (p.name.to_lowercase(), p.family.clone()))
        .collect();
    let mut out: Vec<Install> = Vec::new();
    let mut seen = HashSet::new();

    // games in the Xbox app's install folders: the real files, preferred
    for drive in &cx.env.drives {
        for lib in gaming_roots(drive) {
            for game in util::subdirs(&lib) {
                if cx.cancelled() {
                    return out;
                }
                let content = game.join("Content");
                let Some(cfg) = util::read_text(&content.join("MicrosoftGame.config"))
                    .and_then(|t| parse_config(&t))
                else {
                    continue;
                };
                let Some(family) = family_of.get(&cfg.identity.to_lowercase()) else {
                    continue; // not registered for this user: cannot be started
                };
                let folder = game
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();
                if let Some(i) = game_in(&content, family, &folder, Source::XboxLibrary) {
                    if seen.insert(family.to_lowercase()) {
                        out.push(i);
                    }
                }
            }
        }
    }
    // other registered GDK packages (installed under WindowsApps or a custom store folder)
    for p in &pkgs {
        if cx.cancelled() {
            break;
        }
        if seen.contains(&p.family.to_lowercase()) {
            continue;
        }
        let Some(root) = &p.root else { continue };
        let tail = p.name.rsplit('.').next().unwrap_or(&p.name).to_string();
        if let Some(i) = game_in(root, &p.family, &tail, Source::XboxPackage) {
            seen.insert(p.family.to_lowercase());
            out.push(i);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::testing;
    use crate::sys::MemRegistry;
    use crate::ScanOptions;

    const CONFIG: &str = include_str!("../../tests/fixtures/xbox/MicrosoftGame.config");

    #[test]
    fn config_parsing() {
        let c = parse_config(CONFIG).unwrap();
        assert_eq!(c.identity, "ExampleStudio.HarborLights");
        assert_eq!(c.display_name.as_deref(), Some("Harbor Lights & Friends"));
        assert_eq!(c.exe.as_deref(), Some("HarborLights.exe"));
        assert_eq!(c.app_id, "HarborGame");
        let dlc = parse_config(include_str!("../../tests/fixtures/xbox/dlc.config")).unwrap();
        assert_eq!(dlc.display_name, None);
        assert_eq!(dlc.exe, None);
        assert!(parse_config("<Game></Game>").is_none());
    }

    fn gaming_root_file(dir: &str) -> Vec<u8> {
        let mut b = b"RGBX".to_vec();
        b.extend(1u32.to_le_bytes());
        for u in dir.encode_utf16() {
            b.extend(u.to_le_bytes());
        }
        b.extend([0, 0]);
        b
    }

    #[test]
    fn finds_library_games_and_registered_packages() {
        let t = tempfile::tempdir().unwrap();
        let drive = t.path().join("drive");
        std::fs::create_dir_all(&drive).unwrap();
        std::fs::write(drive.join(".GamingRoot"), gaming_root_file("My Xbox")).unwrap();
        // a game with its executable, an add-on without one
        let game = drive.join("My Xbox").join("Harbor Lights").join("Content");
        testing::write(&game.join("MicrosoftGame.config"), CONFIG);
        testing::write(&game.join("HarborLights.exe"), "x");
        let dlc = drive.join("My Xbox").join("Harbor DLC").join("Content");
        testing::write(
            &dlc.join("MicrosoftGame.config"),
            include_str!("../../tests/fixtures/xbox/dlc.config"),
        );
        // a package registered outside the library
        let other = t
            .path()
            .join("WindowsApps")
            .join("Other.Game_1.0.0.0_x64__pub2");
        testing::write(
            &other.join("MicrosoftGame.config"),
            &CONFIG
                .replace("ExampleStudio.HarborLights", "Other.Game")
                .replace("Harbor Lights &amp; Friends", "ms-resource:x"),
        );
        testing::write(&other.join("HarborLights.exe"), "x");

        let mut reg = MemRegistry::new();
        let staged = t
            .path()
            .join("WindowsApps")
            .join("ExampleStudio.HarborLights_1.2.3.0_x64__pub1");
        reg.set_str(
            Hive::CurrentUser,
            &format!("{PACKAGES}\\ExampleStudio.HarborLights_1.2.3.0_x64__pub1"),
            "PackageRootFolder",
            &staged.to_string_lossy(),
        );
        reg.set_str(
            Hive::CurrentUser,
            &format!("{PACKAGES}\\ExampleStudio.HarborLightsDLC_1.0.0.0_x64__pub1"),
            "PackageRootFolder",
            "C:\\nowhere",
        );
        reg.set_str(
            Hive::CurrentUser,
            &format!("{PACKAGES}\\Other.Game_1.0.0.0_x64__pub2"),
            "PackageRootFolder",
            &other.to_string_lossy(),
        );
        let mut env = testing::env(t.path(), reg);
        env.drives = vec![drive.clone()];
        let mut found = testing::run(&env, &ScanOptions::default(), detect);
        found.sort_by(|a, b| a.title.cmp(&b.title));
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(found[0].title, "Game");
        assert_eq!(found[0].source, Source::XboxPackage);
        assert_eq!(found[1].title, "Harbor Lights & Friends");
        assert_eq!(
            found[1].external_id.as_deref(),
            Some("ExampleStudio.HarborLights_pub1")
        );
        assert_eq!(
            found[1].launch.target,
            "shell:AppsFolder\\ExampleStudio.HarborLights_pub1!HarborGame"
        );
        assert_eq!(found[1].install_dir.as_deref(), Some(game.as_path()));
    }

    #[test]
    fn gaming_root_parsing() {
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(t.path().join("Games Here")).unwrap();
        std::fs::write(t.path().join(".GamingRoot"), gaming_root_file("Games Here")).unwrap();
        assert_eq!(gaming_roots(t.path()), vec![t.path().join("Games Here")]);
        std::fs::write(t.path().join(".GamingRoot"), b"junk").unwrap();
        assert!(gaming_roots(t.path()).is_empty());
    }
}
