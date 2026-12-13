//! Steam: libraryfolders.vdf + appmanifest_*.acf, plus imported playtime from localconfig.vdf.

use crate::model::*;
use crate::vdf;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use winreg::enums::*;
use winreg::RegKey;

pub fn steam_root() -> Option<PathBuf> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(k) = hkcu.open_subkey("Software\\Valve\\Steam") {
        if let Ok(p) = k.get_value::<String, _>("SteamPath") {
            let p = PathBuf::from(p.replace('/', "\\"));
            if p.is_dir() {
                return Some(p);
            }
        }
    }
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    for sub in [
        "SOFTWARE\\WOW6432Node\\Valve\\Steam",
        "SOFTWARE\\Valve\\Steam",
    ] {
        if let Ok(k) = hklm.open_subkey(sub) {
            if let Ok(p) = k.get_value::<String, _>("InstallPath") {
                let p = PathBuf::from(p);
                if p.is_dir() {
                    return Some(p);
                }
            }
        }
    }
    None
}

/// All library folders (each contains a `steamapps` directory).
pub fn library_dirs(root: &Path, extra: &[PathBuf]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = vec![root.to_path_buf()];
    let vdf_path = root.join("steamapps").join("libraryfolders.vdf");
    match std::fs::read_to_string(&vdf_path).map(|t| vdf::parse(&t)) {
        Ok(Ok(v)) => {
            if let Some(lf) = v.get("libraryfolders") {
                for (_, entry) in lf.entries() {
                    if let Some(p) = entry.str_of("path") {
                        out.push(PathBuf::from(p));
                    } else if let Some(p) = entry.as_str() {
                        out.push(PathBuf::from(p)); // very old format
                    }
                }
            }
        }
        Ok(Err(e)) => tracing::warn!("libraryfolders.vdf is corrupt: {e}"),
        Err(_) => {}
    }
    out.extend(extra.iter().cloned());
    let mut seen = std::collections::HashSet::new();
    out.retain(|p| p.join("steamapps").is_dir() && seen.insert(crate::db::dir_key(p)));
    out
}

struct Played {
    last_played: i64,
    minutes: i64,
}

fn playtimes(root: &Path) -> HashMap<u32, Played> {
    let mut map: HashMap<u32, Played> = HashMap::new();
    let Ok(users) = std::fs::read_dir(root.join("userdata")) else {
        return map;
    };
    for u in users.flatten() {
        let cfg = u.path().join("config").join("localconfig.vdf");
        let Ok(text) = std::fs::read_to_string(&cfg) else {
            continue;
        };
        let Ok(v) = vdf::parse(&text) else {
            tracing::warn!("could not parse {}", cfg.display());
            continue;
        };
        let apps = v
            .get("UserLocalConfigStore")
            .and_then(|s| s.path(&["Software", "Valve", "Steam", "apps"]));
        let Some(apps) = apps else { continue };
        for (id, a) in apps.entries() {
            let Ok(id) = id.parse::<u32>() else { continue };
            let lp = a.i64_of("LastPlayed").unwrap_or(0);
            let pt = a.i64_of("Playtime").unwrap_or(0);
            let e = map.entry(id).or_insert(Played {
                last_played: 0,
                minutes: 0,
            });
            e.last_played = e.last_played.max(lp);
            e.minutes = e.minutes.max(pt);
        }
    }
    map
}

const SKIP_NAMES: &[&str] = &[
    "steamworks common",
    "proton",
    "steam linux runtime",
    "steam controller",
    "source sdk base",
];
/// Software that lives in Steam but is not a game: surfaced for review instead of the library.
const NON_GAME_APPIDS: &[u32] = &[250820, 431960, 1493710, 365670, 223850, 1067560];

pub fn parse_manifest(text: &str) -> Option<(u32, String, String, i64, i64, i64, i64)> {
    let v = vdf::parse(text).ok()?;
    let s = v.get("AppState")?;
    let appid = s.i64_of("appid")? as u32;
    let name = s.str_of("name")?.to_string();
    let installdir = s.str_of("installdir")?.to_string();
    let flags = s.i64_of("StateFlags").unwrap_or(0);
    if flags & 4 == 0 {
        return None; // not fully installed
    }
    Some((
        appid,
        name,
        installdir,
        s.i64_of("SizeOnDisk").unwrap_or(0),
        s.i64_of("LastPlayed").unwrap_or(0),
        s.i64_of("LastUpdated").unwrap_or(0),
        flags,
    ))
}

pub fn detect(extra_libraries: &[PathBuf]) -> Vec<Discovered> {
    let Some(root) = steam_root() else {
        // Steam may be uninstalled while libraries remain on another drive.
        return detect_in(extra_libraries.iter().map(|p| p.as_path()), &HashMap::new());
    };
    let libs = library_dirs(&root, extra_libraries);
    let played = playtimes(&root);
    detect_in(libs.iter().map(|p| p.as_path()), &played)
}

fn detect_in<'a>(
    libs: impl Iterator<Item = &'a Path>,
    played: &HashMap<u32, Played>,
) -> Vec<Discovered> {
    let mut out = Vec::new();
    for lib in libs {
        let apps = lib.join("steamapps");
        let Ok(rd) = std::fs::read_dir(&apps) else {
            continue;
        };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_lowercase();
            if !(name.starts_with("appmanifest_") && name.ends_with(".acf")) {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(e.path()) else {
                continue;
            };
            let Some((appid, title, dir, size, last_played, updated, _)) = parse_manifest(&text)
            else {
                tracing::debug!("skipping {} (corrupt or not installed)", name);
                continue;
            };
            let lname = title.to_lowercase();
            if SKIP_NAMES.iter().any(|s| lname.starts_with(s)) {
                continue;
            }
            let install_dir = apps.join("common").join(&dir);
            let mut d = Discovered::new(
                Platform::Steam,
                title,
                Launch::Uri(format!("steam://rungameid/{appid}")),
                "steam-manifest",
            );
            d.external_id = Some(appid.to_string());
            d.steam_appid = Some(appid);
            d.install_dir = Some(install_dir);
            d.size_bytes = (size > 0).then_some(size as u64);
            d.installed_at = (updated > 0).then_some(updated);
            let p = played.get(&appid);
            let lp = last_played.max(p.map_or(0, |p| p.last_played));
            d.last_played = (lp > 0).then_some(lp);
            d.imported_playtime_secs = p.filter(|p| p.minutes > 0).map(|p| p.minutes * 60);
            if NON_GAME_APPIDS.contains(&appid) {
                d.confidence = 0.5;
            }
            out.push(d);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_requires_full_install() {
        let ok = "\"AppState\" { \"appid\" \"10\" \"name\" \"CS\" \"installdir\" \"cs\" \"StateFlags\" \"4\" \"SizeOnDisk\" \"99\" }";
        let partial = ok.replace("\"4\"", "\"1026\"");
        assert!(parse_manifest(ok).is_some());
        assert!(parse_manifest(&partial).is_none());
        assert!(parse_manifest("garbage {").is_none());
    }

    #[test]
    fn detects_games_from_fake_library() {
        let t = crate::testutil::tmp().unwrap();
        let apps = t.path().join("steamapps");
        std::fs::create_dir_all(apps.join("common").join("hades")).unwrap();
        std::fs::write(
            apps.join("appmanifest_1145360.acf"),
            "\"AppState\" { \"appid\" \"1145360\" \"name\" \"Hades\" \"installdir\" \"hades\" \"StateFlags\" \"4\" \"SizeOnDisk\" \"1000\" \"LastPlayed\" \"1700000000\" }",
        )
        .unwrap();
        std::fs::write(apps.join("appmanifest_228980.acf"), "\"AppState\" { \"appid\" \"228980\" \"name\" \"Steamworks Common Redistributables\" \"installdir\" \"x\" \"StateFlags\" \"4\" }").unwrap();
        std::fs::write(apps.join("appmanifest_bad.acf"), "\"AppState\" { oops").unwrap();
        let mut played = HashMap::new();
        played.insert(
            1145360,
            Played {
                last_played: 1800000000,
                minutes: 120,
            },
        );
        let found = detect_in(std::iter::once(t.path()), &played);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].title, "Hades");
        assert_eq!(found[0].imported_playtime_secs, Some(7200));
        assert_eq!(found[0].last_played, Some(1800000000));
        assert_eq!(
            found[0].launch,
            Launch::Uri("steam://rungameid/1145360".into())
        );
    }
}
