//! GOG: the per-game registry keys GOG installers write (with or without Galaxy).

use super::Ctx;
use crate::model::{Install, Launch, Platform, Source};
use crate::sys::Hive;
use crate::util;

pub fn detect(cx: &Ctx) -> Vec<Install> {
    let reg = &cx.env.registry;
    let mut out: Vec<Install> = Vec::new();
    for (hive, base) in [
        (Hive::LocalMachine32, "SOFTWARE\\GOG.com\\Games"),
        (Hive::LocalMachine, "SOFTWARE\\GOG.com\\Games"),
    ] {
        for id in reg.subkeys(hive, base) {
            let key = format!("{base}\\{id}");
            let get = |name: &str| reg.string(hive, &key, name).unwrap_or_default();
            // add-ons name the game they belong to
            if !get("dependsOn").trim().is_empty()
                || out.iter().any(|i| i.external_id.as_deref() == Some(&id))
            {
                continue;
            }
            let title = get("gameName");
            let Some(dir) = util::path_from_record(&get("path")).filter(|d| d.is_dir()) else {
                continue;
            };
            if title.trim().is_empty() {
                continue;
            }
            let exe = util::path_from_record(&get("exe"))
                .map(|e| if e.is_absolute() { e } else { dir.join(e) })
                .filter(|e| e.is_file())
                .or_else(|| cx.cache.classify(&dir).map(|v| v.exe));
            let Some(exe) = exe else { continue };
            let args = get("launchParam");
            out.push(
                Install::new(
                    Platform::Gog,
                    title,
                    Launch::exe(&exe, args.trim()),
                    Source::GogRegistry,
                )
                .with_id(&id)
                .with_dir(&dir)
                .with_exe(Some(exe)),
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
    fn reads_games_and_skips_addons() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("GOG Games").join("Moss Keep");
        testing::write(&dir.join("mosskeep.exe"), "x");
        let mut reg = MemRegistry::new();
        let base = "SOFTWARE\\GOG.com\\Games";
        let g = format!("{base}\\1207000001");
        reg.set_str(Hive::LocalMachine32, &g, "gameName", "Moss Keep");
        reg.set_str(Hive::LocalMachine32, &g, "path", &dir.to_string_lossy());
        reg.set_str(
            Hive::LocalMachine32,
            &g,
            "exe",
            &dir.join("mosskeep.exe").to_string_lossy(),
        );
        reg.set_str(Hive::LocalMachine32, &g, "launchParam", "-nolauncher");
        let d = format!("{base}\\1207000002");
        reg.set_str(Hive::LocalMachine32, &d, "gameName", "Moss Keep Soundtrack");
        reg.set_str(Hive::LocalMachine32, &d, "path", &dir.to_string_lossy());
        reg.set_str(Hive::LocalMachine32, &d, "dependsOn", "1207000001");
        let env = testing::env(t.path(), reg);
        let found = testing::run(&env, &ScanOptions::default(), detect);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].external_id.as_deref(), Some("1207000001"));
        assert_eq!(found[0].launch.args, "-nolauncher");
        assert_eq!(
            found[0].launch.target,
            dir.join("mosskeep.exe").to_string_lossy()
        );
    }
}
