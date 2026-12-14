//! EA app / Origin: install records under the `EA Games` and `Electronic Arts` registry keys
//! and the default EA library folders. Titles come from `__Installer\installerdata.xml`.

use super::{Ctx, UNINSTALL};
use crate::model::{dir_key, Install, Launch, Platform, Source};
use crate::sys::Hive;
use crate::util;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// The English title from an EA installer manifest (either manifest generation).
pub fn installer_title(xml: &str) -> Option<String> {
    let mut first = None;
    let mut rest = xml;
    while let Some(i) = rest.find("<gameTitle") {
        let tail = &rest[i..];
        // `<gameTitle ...>` itself, not the `<gameTitles>` list around it
        if !tail[10..].starts_with(['>', ' ', '\t', '\r', '\n']) {
            rest = &tail[10..];
            continue;
        }
        let Some(gt) = tail.find('>') else { break };
        let locale = util::xml_attr(&tail[..gt], "locale").unwrap_or_default();
        let body = &tail[gt + 1..];
        let Some(end) = body.find("</gameTitle>") else {
            break;
        };
        let t = util::xml_unescape(body[..end].trim());
        if !t.is_empty() {
            if locale.eq_ignore_ascii_case("en_US") {
                return Some(t);
            }
            first.get_or_insert(t);
        }
        rest = &body[end..];
    }
    first.or_else(|| util::xml_text(xml, "title"))
}

/// The install folder of an uninstall entry written by the EA app's installer.
pub fn ea_uninstall_dir(uninstaller: Option<&str>, location: Option<&str>) -> Option<PathBuf> {
    if !uninstaller?.to_lowercase().contains("\\eainstaller\\") {
        return None;
    }
    util::path_from_record(location?)
}

fn title_of(dir: &Path) -> Option<String> {
    installer_title(&util::read_text(
        &dir.join("__Installer").join("installerdata.xml"),
    )?)
}

pub fn detect(cx: &Ctx) -> Vec<Install> {
    let reg = &cx.env.registry;
    let mut dirs: Vec<(PathBuf, Option<String>, Source)> = Vec::new();
    for (hive, base) in [
        (Hive::LocalMachine32, "SOFTWARE\\EA Games"),
        (Hive::LocalMachine, "SOFTWARE\\EA Games"),
        (Hive::LocalMachine32, "SOFTWARE\\Electronic Arts"),
        (Hive::LocalMachine, "SOFTWARE\\Electronic Arts"),
    ] {
        for name in reg.subkeys(hive, base) {
            let key = format!("{base}\\{name}");
            let dir = ["Install Dir", "InstallDir", "Install Location"]
                .iter()
                .find_map(|v| reg.string(hive, &key, v))
                .and_then(|d| util::path_from_record(&d));
            if let Some(d) = dir {
                dirs.push((d, Some(name), Source::EaRegistry));
            }
        }
    }
    // the EA app registers each game it installs with an uninstaller under Common Files\EAInstaller
    for hive in [Hive::LocalMachine, Hive::LocalMachine32, Hive::CurrentUser] {
        for k in reg.subkeys(hive, UNINSTALL) {
            let key = format!("{UNINSTALL}\\{k}");
            if let Some(d) = ea_uninstall_dir(
                reg.string(hive, &key, "UninstallString").as_deref(),
                reg.string(hive, &key, "InstallLocation").as_deref(),
            ) {
                dirs.push((d, reg.string(hive, &key, "DisplayName"), Source::EaRegistry));
            }
        }
    }
    for drive in &cx.env.drives {
        for lib in [
            "Program Files\\EA Games",
            "Program Files (x86)\\Origin Games",
            "EA Games",
        ] {
            for d in util::subdirs(&drive.join(lib)) {
                dirs.push((d, None, Source::EaFolder));
            }
        }
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (dir, reg_name, source) in dirs {
        if cx.cancelled() {
            break;
        }
        if !dir.is_dir() || !seen.insert(dir_key(&dir)) {
            continue;
        }
        let Some(v) = cx.cache.classify(&dir) else {
            continue;
        };
        let manifest_title = title_of(&dir);
        // a bare folder under an EA library needs some sign it is a game
        if source == Source::EaFolder
            && manifest_title.is_none()
            && v.score < crate::REVIEW_THRESHOLD
        {
            continue;
        }
        let has_manifest = manifest_title.is_some();
        let score = v.score;
        let title = manifest_title.or(reg_name).unwrap_or(v.title);
        let mut i = Install::new(Platform::Ea, title, Launch::exe(&v.exe, ""), source)
            .with_dir(&dir)
            .with_exe(Some(v.exe));
        if source == Source::EaFolder && !has_manifest {
            i.confidence = score;
        }
        out.push(i);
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
    fn manifest_titles() {
        assert_eq!(
            installer_title(include_str!("../../tests/fixtures/ea/installerdata.xml")).as_deref(),
            Some("Stormfront")
        );
        assert_eq!(
            installer_title(include_str!(
                "../../tests/fixtures/ea/installerdata_old.xml"
            ))
            .as_deref(),
            Some("Old Rally")
        );
        assert_eq!(installer_title("<x/>"), None);
        let one = "<gameTitles><gameTitle locale=\"fr_FR\">Course</gameTitle></gameTitles>";
        assert_eq!(installer_title(one).as_deref(), Some("Course"));
    }

    #[test]
    fn registry_and_library_folders() {
        let t = tempfile::tempdir().unwrap();
        let drive = t.path().join("drive");
        let a = drive
            .join("Program Files")
            .join("EA Games")
            .join("Stormfront");
        testing::unity_game(&a, "Stormfront.exe");
        testing::write(
            &a.join("__Installer").join("installerdata.xml"),
            include_str!("../../tests/fixtures/ea/installerdata.xml"),
        );
        let b = t.path().join("Elsewhere").join("Kart Rivals");
        testing::unity_game(&b, "KartRivals.exe");
        let mut reg = MemRegistry::new();
        reg.set_str(
            Hive::LocalMachine32,
            "SOFTWARE\\EA Games\\Kart Rivals",
            "Install Dir",
            &format!("{}\\", b.to_string_lossy()),
        );
        reg.set_str(
            Hive::LocalMachine32,
            "SOFTWARE\\EA Games\\Stormfront",
            "Install Dir",
            &a.to_string_lossy(),
        );
        let c = t.path().join("Other").join("Moto Cup");
        testing::unity_game(&c, "MotoCup.exe");
        let k = format!("{UNINSTALL}\\{{AAAA-BBBB}}");
        reg.set_str(Hive::LocalMachine, &k, "DisplayName", "Moto Cup");
        reg.set_str(
            Hive::LocalMachine,
            &k,
            "InstallLocation",
            &c.to_string_lossy(),
        );
        reg.set_str(Hive::LocalMachine, &k, "UninstallString", "\"C:\\Program Files\\Common Files\\EAInstaller\\Moto Cup\\Cleanup.exe\" uninstall_game");
        let mut env = testing::env(t.path(), reg);
        env.drives = vec![drive];
        let mut found = testing::run(&env, &ScanOptions::default(), detect);
        found.sort_by(|a, b| a.title.cmp(&b.title));
        assert_eq!(found.len(), 3, "{found:?}");
        assert_eq!(found[0].title, "Kart Rivals");
        assert_eq!(found[1].title, "Moto Cup");
        assert_eq!(found[2].title, "Stormfront");
        assert_eq!(found[2].source, Source::EaRegistry);
        assert!(found[2].launch.target.ends_with("Stormfront.exe"));
    }
}
