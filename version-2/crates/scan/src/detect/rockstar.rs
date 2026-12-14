//! Rockstar Games Launcher: `Rockstar Games\<title>` registry keys with an `InstallFolder`.

use super::Ctx;
use crate::model::{Install, Launch, Platform, Source};
use crate::sys::Hive;
use crate::util;

pub fn detect(cx: &Ctx) -> Vec<Install> {
    let reg = &cx.env.registry;
    let mut out: Vec<Install> = Vec::new();
    for hive in [Hive::LocalMachine32, Hive::LocalMachine] {
        let base = "SOFTWARE\\Rockstar Games";
        for name in reg.subkeys(hive, base) {
            let l = name.to_lowercase();
            if l.contains("launcher")
                || l.contains("social club")
                || out.iter().any(|i| i.external_id.as_deref() == Some(&name))
            {
                continue;
            }
            let Some(dir) = reg
                .string(hive, &format!("{base}\\{name}"), "InstallFolder")
                .and_then(|d| util::path_from_record(&d))
                .filter(|d| d.is_dir())
            else {
                continue;
            };
            let Some(v) = cx.cache.classify(&dir) else {
                continue;
            };
            out.push(
                Install::new(
                    Platform::Rockstar,
                    &name,
                    Launch::exe(&v.exe, ""),
                    Source::RockstarRegistry,
                )
                .with_id(&name)
                .with_dir(&dir)
                .with_exe(Some(v.exe)),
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
    fn reads_install_folders() {
        let t = tempfile::tempdir().unwrap();
        let g = t.path().join("Harbor City");
        testing::unity_game(&g, "HarborCity.exe");
        let mut reg = MemRegistry::new();
        reg.set_str(
            Hive::LocalMachine32,
            "SOFTWARE\\Rockstar Games\\Harbor City",
            "InstallFolder",
            &g.to_string_lossy(),
        );
        reg.set_str(
            Hive::LocalMachine32,
            "SOFTWARE\\Rockstar Games\\Launcher",
            "InstallFolder",
            &g.to_string_lossy(),
        );
        let env = testing::env(t.path(), reg);
        let found = testing::run(&env, &ScanOptions::default(), detect);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].title, "Harbor City");
    }
}
