//! Riot Games: `ProgramData\Riot Games\Metadata\<product>.<patchline>\*.product_settings.yaml`
//! for the install folder, `RiotClientInstalls.json` for the client that launches it, and the
//! `Riot Game <product>.<patchline>` uninstall entry for the title.

use super::{Ctx, UNINSTALL};
use crate::model::{Install, Launch, Platform, Source};
use crate::sys::Hive;
use crate::{titles, util};
use std::path::PathBuf;

fn client(cx: &Ctx) -> Option<PathBuf> {
    let root = cx.env.program_data.as_ref()?.join("Riot Games");
    let v: serde_json::Value =
        serde_json::from_str(&util::read_text(&root.join("RiotClientInstalls.json"))?).ok()?;
    ["rc_default", "rc_live", "rc_beta"]
        .iter()
        .filter_map(|k| v[*k].as_str())
        .filter_map(util::path_from_record)
        .find(|p| p.is_file())
}

/// `key: value` from a flat YAML line (quotes removed).
fn yaml_value(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let v = l.trim().strip_prefix(key)?.strip_prefix(':')?;
        let v = v.trim().trim_matches('"').trim_matches('\'').trim();
        (!v.is_empty()).then(|| v.to_string())
    })
}

pub fn detect(cx: &Ctx) -> Vec<Install> {
    let Some(meta) = cx
        .env
        .program_data
        .as_ref()
        .map(|p| p.join("Riot Games").join("Metadata"))
    else {
        return Vec::new();
    };
    let Some(client) = client(cx) else {
        return Vec::new();
    };
    let reg = &cx.env.registry;
    let mut out = Vec::new();
    for dir in util::subdirs(&meta) {
        let folder = dir
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_string();
        let Some((product, patchline)) = folder.split_once('.') else {
            continue;
        };
        let uninstall_key = format!("{UNINSTALL}\\Riot Game {folder}");
        let text = util::read_text(&dir.join(format!("{folder}.product_settings.yaml")))
            .unwrap_or_default();
        let install = yaml_value(&text, "product_install_full_path")
            .or_else(|| reg.string(Hive::CurrentUser, &uninstall_key, "InstallLocation"))
            .and_then(|d| util::path_from_record(&d))
            .filter(|d| d.is_dir());
        let Some(install) = install else { continue };
        let title = reg
            .string(Hive::CurrentUser, &uninstall_key, "DisplayName")
            .filter(|t| !t.trim().is_empty())
            .unwrap_or_else(|| titles::pretty(&product.replace('_', " ")));
        let args = format!("--launch-product={product} --launch-patchline={patchline}");
        out.push(
            Install::new(
                Platform::Riot,
                title,
                Launch::exe(&client, args),
                Source::RiotMetadata,
            )
            .with_id(&folder)
            .with_dir(&install)
            .with_exe(cx.cache.classify(&install).map(|v| v.exe)),
        );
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
    fn reads_products() {
        let t = tempfile::tempdir().unwrap();
        let env_root = t.path();
        let rg = env_root.join("ProgramData").join("Riot Games");
        let client = env_root
            .join("RG")
            .join("Riot Client")
            .join("RiotClientServices.exe");
        testing::write(&client, "x");
        let game = env_root.join("RG").join("Arena Clash").join("live");
        std::fs::create_dir_all(&game).unwrap();
        let fwd = |p: &std::path::Path| p.to_string_lossy().replace('\\', "/");
        testing::write(
            &rg.join("RiotClientInstalls.json"),
            &format!("{{\"rc_default\": \"{}\"}}", fwd(&client)),
        );
        testing::write(
            &rg.join("Metadata")
                .join("arena_clash.live")
                .join("arena_clash.live.product_settings.yaml"),
            &format!(
                "locale_data:\n    default_locale: \"en_US\"\nproduct_install_full_path: \"{}/\"\n",
                fwd(&game)
            ),
        );
        // a product whose folder is gone
        testing::write(
            &rg.join("Metadata")
                .join("old_one.live")
                .join("old_one.live.product_settings.yaml"),
            "product_install_full_path: \"Z:/nope\"\n",
        );
        let mut reg = MemRegistry::new();
        reg.set_str(
            Hive::CurrentUser,
            &format!("{UNINSTALL}\\Riot Game arena_clash.live"),
            "DisplayName",
            "ARENA CLASH",
        );
        let env = testing::env(env_root, reg);
        let found = testing::run(&env, &ScanOptions::default(), detect);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].title, "ARENA CLASH");
        assert_eq!(
            found[0].launch.args,
            "--launch-product=arena_clash --launch-patchline=live"
        );
        assert_eq!(found[0].launch.target, client.to_string_lossy());
        assert_eq!(found[0].install_dir.as_deref(), Some(game.as_path()));
    }

    #[test]
    fn yaml_lines() {
        assert_eq!(
            yaml_value(
                "a: 1\nproduct_install_full_path: 'C:/x'\n",
                "product_install_full_path"
            )
            .as_deref(),
            Some("C:/x")
        );
        assert_eq!(
            yaml_value(
                "product_install_full_path_x: 1",
                "product_install_full_path"
            ),
            None
        );
    }
}
