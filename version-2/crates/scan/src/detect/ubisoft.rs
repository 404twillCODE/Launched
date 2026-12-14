//! Ubisoft Connect: `Ubisoft\Launcher\Installs\<id>` registry keys; titles from the matching
//! `Uplay Install <id>` uninstall entry.

use super::{Ctx, UNINSTALL};
use crate::model::{Install, Launch, Platform, Source};
use crate::sys::Hive;
use crate::{titles, util};

pub fn detect(cx: &Ctx) -> Vec<Install> {
    let reg = &cx.env.registry;
    let mut out = Vec::new();
    for (hive, base) in [
        (
            Hive::LocalMachine32,
            "SOFTWARE\\Ubisoft\\Launcher\\Installs",
        ),
        (
            Hive::LocalMachine,
            "SOFTWARE\\WOW6432Node\\Ubisoft\\Launcher\\Installs",
        ),
    ] {
        for id in reg.subkeys(hive, base) {
            if !id.chars().all(|c| c.is_ascii_digit())
                || out
                    .iter()
                    .any(|i: &Install| i.external_id.as_deref() == Some(&id))
            {
                continue;
            }
            let Some(dir) = reg
                .string(hive, &format!("{base}\\{id}"), "InstallDir")
                .and_then(|d| util::path_from_record(&d))
                .filter(|d| d.is_dir())
            else {
                continue;
            };
            let key = format!("{UNINSTALL}\\Uplay Install {id}");
            let title = [Hive::LocalMachine32, Hive::LocalMachine]
                .iter()
                .find_map(|h| reg.string(*h, &key, "DisplayName"))
                .filter(|t| !t.trim().is_empty())
                .unwrap_or_else(|| {
                    titles::pretty(&dir.file_name().unwrap_or_default().to_string_lossy())
                });
            out.push(
                Install::new(
                    Platform::Ubisoft,
                    title,
                    Launch::uri(format!("uplay://launch/{id}/0")),
                    Source::UbisoftRegistry,
                )
                .with_id(&id)
                .with_dir(&dir),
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
    fn reads_installs_and_titles() {
        let t = tempfile::tempdir().unwrap();
        let a = t.path().join("Sky Rally");
        let b = t.path().join("Deep_Current");
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        let mut reg = MemRegistry::new();
        let base = "SOFTWARE\\Ubisoft\\Launcher\\Installs";
        reg.set_str(
            Hive::LocalMachine32,
            &format!("{base}\\101"),
            "InstallDir",
            &format!("{}/", a.to_string_lossy().replace('\\', "/")),
        );
        reg.set_str(
            Hive::LocalMachine32,
            &format!("{base}\\202"),
            "InstallDir",
            &b.to_string_lossy(),
        );
        reg.set_str(
            Hive::LocalMachine32,
            &format!("{base}\\303"),
            "InstallDir",
            "Z:\\missing",
        );
        reg.set_str(
            Hive::LocalMachine32,
            &format!("{UNINSTALL}\\Uplay Install 101"),
            "DisplayName",
            "Sky Rally Deluxe",
        );
        let env = testing::env(t.path(), reg);
        let mut found = testing::run(&env, &ScanOptions::default(), detect);
        found.sort_by(|a, b| a.title.cmp(&b.title));
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].title, "Deep Current");
        assert_eq!(found[1].title, "Sky Rally Deluxe");
        assert_eq!(found[1].launch.target, "uplay://launch/101/0");
        assert_eq!(found[1].install_dir.as_deref(), Some(a.as_path()));
    }
}
