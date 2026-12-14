//! Battle.net: the uninstall entries its agent writes (`Blizzard Uninstaller.exe --uid=<product>`).
//! Known product ids launch through `battlenet://<code>`; others start their executable.

use super::{Ctx, UNINSTALL};
use crate::model::{Install, Launch, Platform, Source};
use crate::sys::Hive;
use crate::util;

/// Agent product uid -> launch code accepted by `battlenet://`.
const CODES: &[(&str, &str)] = &[
    ("wow", "WoW"),
    ("wow_classic", "WoWC"),
    ("diablo3", "D3"),
    ("fenris", "Fen"),
    ("osi", "OSI"),
    ("prometheus", "Pro"),
    ("hs_beta", "WTCG"),
    ("heroes", "Hero"),
    ("s1", "S1"),
    ("s2", "S2"),
    ("w3", "W3"),
    ("odin", "ODIN"),
    ("viper", "VIPR"),
    ("zeus", "ZEUS"),
    ("fore", "FORE"),
    ("auks", "AUKS"),
    ("lazarus", "LAZR"),
    ("rtro", "RTRO"),
    ("anbs", "ANBS"),
    ("wlby", "WLBY"),
    ("gryphon", "GRY"),
];

/// The product uid from an agent uninstall command line.
pub fn product_uid(uninstall: &str) -> Option<String> {
    let l = uninstall.to_lowercase();
    if !l.contains("blizzard uninstaller") && !l.contains("battle.net") {
        return None;
    }
    let i = l.find("--uid=")? + 6;
    let uid: String = l[i..]
        .trim_start_matches('"')
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    (!uid.is_empty()).then_some(uid)
}

pub fn detect(cx: &Ctx) -> Vec<Install> {
    let reg = &cx.env.registry;
    let mut out: Vec<Install> = Vec::new();
    for hive in [Hive::LocalMachine32, Hive::LocalMachine, Hive::CurrentUser] {
        for name in reg.subkeys(hive, UNINSTALL) {
            let key = format!("{UNINSTALL}\\{name}");
            let get = |v: &str| reg.string(hive, &key, v).unwrap_or_default();
            let publisher = get("Publisher").to_lowercase();
            let uid = product_uid(&get("UninstallString"));
            if uid.is_none() && !publisher.contains("blizzard entertainment") {
                continue;
            }
            let title = get("DisplayName");
            if title.trim().is_empty() || title.to_lowercase().starts_with("battle.net") {
                continue;
            }
            let Some(dir) = util::path_from_record(&get("InstallLocation")).filter(|d| d.is_dir())
            else {
                continue;
            };
            let id = uid.clone().unwrap_or_else(|| name.clone());
            if out.iter().any(|i| i.external_id.as_deref() == Some(&id)) {
                continue;
            }
            let exe = cx.cache.classify(&dir).map(|v| v.exe);
            let code = uid
                .as_deref()
                .and_then(|u| CODES.iter().find(|(k, _)| *k == u))
                .map(|(_, c)| *c);
            let launch = match (code, &exe) {
                (Some(c), _) => Launch::uri(format!("battlenet://{c}")),
                (None, Some(e)) => Launch::exe(e, ""),
                (None, None) => continue,
            };
            out.push(
                Install::new(
                    Platform::BattleNet,
                    title,
                    launch,
                    Source::BattleNetRegistry,
                )
                .with_id(id)
                .with_dir(&dir)
                .with_exe(exe),
            );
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
    fn uid_parsing() {
        let s = "\"C:\\ProgramData\\Battle.net\\Agent\\Blizzard Uninstaller.exe\" --lang=enUS --uid=s2 --displayname=\"X\"";
        assert_eq!(product_uid(s).as_deref(), Some("s2"));
        assert_eq!(product_uid("C:\\x\\unins000.exe --uid=s2"), None);
    }

    #[test]
    fn reads_agent_entries() {
        let t = tempfile::tempdir().unwrap();
        let known = t.path().join("Star Duel");
        let unknown = t.path().join("New Thing");
        testing::unity_game(&known, "StarDuel.exe");
        testing::unity_game(&unknown, "NewThing.exe");
        let mut reg = MemRegistry::new();
        let agent = "\"C:\\ProgramData\\Battle.net\\Agent\\Blizzard Uninstaller.exe\" --lang=enUS";
        for (k, title, dir, uid) in [
            ("StarDuel", "Star Duel", &known, "s2"),
            ("NewThing", "New Thing", &unknown, "brandnew"),
        ] {
            let key = format!("{UNINSTALL}\\{k}");
            reg.set_str(Hive::LocalMachine32, &key, "DisplayName", title);
            reg.set_str(
                Hive::LocalMachine32,
                &key,
                "InstallLocation",
                &dir.to_string_lossy(),
            );
            reg.set_str(
                Hive::LocalMachine32,
                &key,
                "UninstallString",
                &format!("{agent} --uid={uid}"),
            );
        }
        reg.set_str(
            Hive::LocalMachine32,
            &format!("{UNINSTALL}\\Battle.net"),
            "DisplayName",
            "Battle.net",
        );
        let env = testing::env(t.path(), reg);
        let mut found = testing::run(&env, &ScanOptions::default(), detect);
        found.sort_by(|a, b| a.title.cmp(&b.title));
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].launch.kind, crate::LaunchKind::Exe);
        assert_eq!(found[1].launch.target, "battlenet://S2");
    }
}
