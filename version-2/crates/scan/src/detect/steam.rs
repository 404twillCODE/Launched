//! Steam: every library from `libraryfolders.vdf` (plus `steamapps` folders found on drives
//! when Steam itself is gone or forgot a library) and their `appmanifest_*.acf` files.

use super::Ctx;
use crate::env::Env;
use crate::model::{dir_key, Install, Launch, Platform, SizeSource, Source};
use crate::sys::Hive;
use crate::{classify, util, vdf};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Runtimes and redistributables Steam installs alongside games.
const NOT_GAMES: &[u32] = &[
    228980, 1070560, 1391110, 1628350, 1493710, 1826330, 1161040, 2180100,
];
/// Software sold on Steam (VR runtime, desktop wallpaper, 3D suite, benchmark, streaming):
/// offered for review rather than added outright.
const SOFTWARE: &[u32] = &[250820, 431960, 365670, 223850, 1905180];

pub fn steam_root(cx: &Ctx) -> Option<PathBuf> {
    steam_folder(cx.env)
}

/// Where Steam is installed, on whichever drive, as its registry entries say.
pub fn steam_folder(env: &Env) -> Option<PathBuf> {
    let reg = &env.registry;
    let candidates = [
        reg.string(Hive::CurrentUser, "Software\\Valve\\Steam", "SteamPath"),
        reg.string(
            Hive::LocalMachine32,
            "SOFTWARE\\Valve\\Steam",
            "InstallPath",
        ),
        reg.string(Hive::LocalMachine, "SOFTWARE\\Valve\\Steam", "InstallPath"),
    ];
    candidates
        .into_iter()
        .flatten()
        .filter_map(|p| util::path_from_record(&p))
        .find(|p| p.join("steamapps").is_dir())
}

/// Library folders listed by Steam (each holds a `steamapps` folder), the root first.
pub fn listed_libraries(root: &Path) -> Vec<PathBuf> {
    let mut out = vec![root.to_path_buf()];
    let text = util::read_text(&root.join("steamapps").join("libraryfolders.vdf"))
        .or_else(|| util::read_text(&root.join("config").join("libraryfolders.vdf")));
    if let Some(doc) = text.as_deref().and_then(vdf::parse) {
        if let Some(lf) = doc.get("libraryfolders") {
            for (key, entry) in lf.children() {
                let path = match entry {
                    vdf::Node::Block(_) => entry.text("path"),
                    // the old format: "1" "D:\\SteamLibrary"
                    vdf::Node::Text(t) if key.chars().all(|c| c.is_ascii_digit()) => {
                        Some(t.as_str())
                    }
                    vdf::Node::Text(_) => None,
                };
                out.extend(path.and_then(util::path_from_record));
            }
        }
    }
    out
}

/// `steamapps` folders on drive roots or up to two levels below them, in folders whose
/// names suggest a game library.
pub fn libraries_on_drives(drives: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for d in drives {
        if d.join("steamapps").is_dir() {
            out.push(d.clone());
        }
        for e in util::list_dir(d).into_iter().filter(|e| e.is_dir) {
            if classify::is_blocked(&e.path) {
                continue;
            }
            if e.path.join("steamapps").is_dir() {
                out.push(e.path.clone());
                continue;
            }
            let n = &e.name;
            if n.contains("steam") || n.contains("game") || n.starts_with("program files") {
                for sub in util::subdirs(&e.path) {
                    if sub.join("steamapps").is_dir() {
                        out.push(sub);
                    }
                }
            }
        }
    }
    out
}

#[derive(Debug, PartialEq)]
pub struct Manifest {
    pub appid: u32,
    pub name: String,
    pub installdir: String,
    pub size: u64,
}

/// A fully installed app from an `.acf`; `None` for partial installs and broken files.
pub fn parse_manifest(text: &str) -> Option<Manifest> {
    let doc = vdf::parse(text)?;
    let s = doc.get("AppState")?;
    let flags = s.int("StateFlags").unwrap_or(0);
    if flags & 4 == 0 {
        return None;
    }
    Some(Manifest {
        appid: u32::try_from(s.int("appid")?).ok()?,
        name: s.text("name")?.trim().to_string(),
        installdir: s.text("installdir")?.trim().to_string(),
        size: s.int("SizeOnDisk").unwrap_or(0).max(0) as u64,
    })
}

pub fn detect(cx: &Ctx) -> Vec<Install> {
    let mut libs: Vec<PathBuf> = steam_root(cx)
        .map(|r| listed_libraries(&r))
        .unwrap_or_default();
    libs.extend(libraries_on_drives(&cx.env.drives));
    let mut seen = HashSet::new();
    libs.retain(|l| l.join("steamapps").is_dir() && seen.insert(dir_key(l)));
    let mut out = Vec::new();
    let mut ids = HashSet::new();
    for lib in libs {
        if cx.cancelled() {
            break;
        }
        let apps = lib.join("steamapps");
        for e in util::list_dir(&apps) {
            if e.is_dir || !e.name.starts_with("appmanifest_") || !e.name.ends_with(".acf") {
                continue;
            }
            let Some(m) = util::read_text(&e.path).as_deref().and_then(parse_manifest) else {
                continue;
            };
            let name_l = m.name.to_lowercase();
            if NOT_GAMES.contains(&m.appid)
                || m.name.is_empty()
                || m.installdir.is_empty()
                || name_l.starts_with("proton ")
                || name_l.starts_with("steam linux runtime")
                || name_l.starts_with("steamworks common")
                || !ids.insert(m.appid)
            {
                continue;
            }
            let dir = apps.join("common").join(&m.installdir);
            if !dir.is_dir() {
                continue;
            }
            let mut i = Install::new(
                Platform::Steam,
                &m.name,
                Launch::uri(format!("steam://rungameid/{}", m.appid)),
                Source::SteamManifest,
            )
            .with_id(m.appid.to_string())
            .with_dir(&dir)
            .with_size(Some(m.size), SizeSource::Manifest);
            if SOFTWARE.contains(&m.appid) {
                i.confidence = 0.5;
            }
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

    #[test]
    fn manifest_parsing() {
        let m = parse_manifest(include_str!(
            "../../tests/fixtures/steam/appmanifest_400100.acf"
        ))
        .unwrap();
        assert_eq!(
            m,
            Manifest {
                appid: 400100,
                name: "Lantern Hollow".into(),
                installdir: "Lantern Hollow".into(),
                size: 52428800
            }
        );
        assert!(parse_manifest(include_str!(
            "../../tests/fixtures/steam/appmanifest_400200.acf"
        ))
        .is_none());
        assert!(parse_manifest("garbage {").is_none());
    }

    #[test]
    fn finds_games_in_every_library() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("Steam");
        let lib = t.path().join("SteamLibrary");
        let esc = t.path().to_string_lossy().replace('\\', "\\\\");
        let vdf_text =
            include_str!("../../tests/fixtures/steam/libraryfolders.vdf").replace("{ROOT}", &esc);
        testing::write(
            &root.join("steamapps").join("libraryfolders.vdf"),
            &vdf_text,
        );
        for f in ["appmanifest_400100.acf", "appmanifest_400200.acf"] {
            let text = match f {
                "appmanifest_400100.acf" => {
                    include_str!("../../tests/fixtures/steam/appmanifest_400100.acf")
                }
                _ => include_str!("../../tests/fixtures/steam/appmanifest_400200.acf"),
            };
            testing::write(&lib.join("steamapps").join(f), text);
        }
        testing::write(
            &root.join("steamapps").join("appmanifest_228980.acf"),
            include_str!("../../tests/fixtures/steam/appmanifest_228980.acf"),
        );
        std::fs::create_dir_all(lib.join("steamapps").join("common").join("Lantern Hollow"))
            .unwrap();
        std::fs::create_dir_all(
            root.join("steamapps")
                .join("common")
                .join("Steamworks Shared"),
        )
        .unwrap();
        let mut reg = MemRegistry::new();
        reg.set_str(
            Hive::CurrentUser,
            "Software\\Valve\\Steam",
            "SteamPath",
            &root.to_string_lossy().replace('\\', "/"),
        );
        let env = testing::env(t.path(), reg);
        let found = testing::run(&env, &ScanOptions::default(), detect);
        assert_eq!(found.len(), 1, "{found:?}");
        let g = &found[0];
        assert_eq!(g.title, "Lantern Hollow");
        assert_eq!(g.external_id.as_deref(), Some("400100"));
        assert_eq!(g.launch, Launch::uri("steam://rungameid/400100"));
        assert_eq!(g.size_bytes, Some(52428800));
        assert_eq!(
            g.install_dir.as_deref(),
            Some(
                lib.join("steamapps")
                    .join("common")
                    .join("Lantern Hollow")
                    .as_path()
            )
        );
    }

    #[test]
    fn finds_libraries_without_steam() {
        let t = tempfile::tempdir().unwrap();
        let drive = t.path().to_path_buf();
        std::fs::create_dir_all(drive.join("Games").join("SteamLib").join("steamapps")).unwrap();
        std::fs::create_dir_all(drive.join("SteamLibrary").join("steamapps")).unwrap();
        std::fs::create_dir_all(drive.join("Photos").join("Deep").join("steamapps")).unwrap();
        let libs = libraries_on_drives(&[drive]);
        assert_eq!(libs.len(), 2, "{libs:?}");
    }

    #[test]
    fn old_library_format() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("S");
        let other = t.path().join("Other");
        std::fs::create_dir_all(other.join("steamapps")).unwrap();
        let body = format!(
            "\"LibraryFolders\" {{ \"TimeNextStatsReport\" \"1\" \"1\" \"{}\" }}",
            other.to_string_lossy().replace('\\', "\\\\")
        );
        testing::write(&root.join("steamapps").join("libraryfolders.vdf"), &body);
        let libs = listed_libraries(&root);
        assert_eq!(libs, vec![root.clone(), other]);
    }
}

#[cfg(test)]
mod folder_tests {
    use super::*;
    use crate::sys::MemRegistry;

    #[test]
    fn steam_is_found_outside_program_files() {
        let dir = std::env::temp_dir().join(format!("launched-steam-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("steamapps")).unwrap();
        let mut reg = MemRegistry::default();
        reg.set_str(
            Hive::CurrentUser,
            "Software\\Valve\\Steam",
            "SteamPath",
            &dir.to_string_lossy(),
        );
        let env = Env::empty(std::sync::Arc::new(reg));
        let found = steam_folder(&env);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(found, Some(dir));
    }
}
