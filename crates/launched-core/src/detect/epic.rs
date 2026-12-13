//! Epic Games Store: launcher manifests (`*.item` JSON files).

use crate::model::*;
use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "PascalCase")]
struct Item {
    display_name: String,
    install_location: String,
    launch_executable: String,
    app_name: String,
    catalog_namespace: String,
    catalog_item_id: String,
    main_game_app_name: String,
    install_size: u64,
    app_categories: Vec<String>,
    #[serde(rename = "bIsIncompleteInstall")]
    is_incomplete: bool,
}

pub fn manifests_dir() -> PathBuf {
    let base = std::env::var_os("PROGRAMDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:\\ProgramData"));
    base.join("Epic")
        .join("EpicGamesLauncher")
        .join("Data")
        .join("Manifests")
}

pub fn detect() -> Vec<Discovered> {
    let mut found = detect_in(&manifests_dir());
    if let Some(root) = crate::launcher_cache::epic_root() {
        found.extend(detect_v2_in(&root));
    }
    found
}

pub fn detect_v2_in(root: &Path) -> Vec<Discovered> {
    let Ok(journal) = std::fs::read_to_string(root.join("installations.jsonl")) else {
        return vec![];
    };
    let mut latest = std::collections::BTreeMap::new();
    for line in journal.lines() {
        let Ok(item) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if let Some(id) = item["installationId"].as_str() {
            latest.insert(id.to_string(), item);
        }
    }
    let cache = crate::launcher_cache::epic_in(root);
    latest
        .values()
        .filter_map(|item| {
            if item["complete"] != true
                || item["parentInstallationId"]
                    .as_str()
                    .is_some_and(|p| !p.is_empty())
                || item["platform"].as_str().is_some_and(|p| p != "Windows")
            {
                return None;
            }
            let id = item["artifactId"].as_str()?;
            let game = cache.iter().find(|g| g.id == id)?;
            let dir = PathBuf::from(item["dir"].as_str()?);
            if !dir.is_dir() {
                return None;
            }
            let uri = format!(
                "com.epicgames.launcher://apps/{}%3A{}%3A{}?action=launch&silent=true",
                crate::metadata::url_encode(item["namespace"].as_str()?),
                crate::metadata::url_encode(item["itemId"].as_str()?),
                crate::metadata::url_encode(id)
            );
            let mut d = Discovered::new(
                Platform::Epic,
                &game.title,
                Launch::Uri(uri),
                "epic-v2-cache",
            );
            d.external_id = Some(id.to_string());
            d.exe = item["launchExecutable"]
                .as_str()
                .filter(|e| !e.is_empty())
                .map(|e| dir.join(e.replace('/', "\\")));
            d.install_dir = Some(dir);
            d.imported_playtime_secs = game.seconds;
            Some(d)
        })
        .collect()
}

pub fn detect_in(dir: &Path) -> Vec<Discovered> {
    let mut out = Vec::new();
    let Ok(rd) = std::fs::read_dir(dir) else {
        return out;
    };
    for e in rd.flatten() {
        if e.path().extension().and_then(|x| x.to_str()) != Some("item") {
            continue;
        }
        let Ok(bytes) = std::fs::read(e.path()) else {
            continue;
        };
        let item: Item = match serde_json::from_slice(&bytes) {
            Ok(i) => i,
            Err(err) => {
                tracing::warn!("corrupt Epic manifest {}: {err}", e.path().display());
                continue;
            }
        };
        if item.is_incomplete || item.display_name.is_empty() || item.app_name.is_empty() {
            continue;
        }
        if !item.main_game_app_name.is_empty() && item.main_game_app_name != item.app_name {
            continue; // DLC / add-on
        }
        if !item.app_categories.is_empty()
            && !item
                .app_categories
                .iter()
                .any(|c| c.eq_ignore_ascii_case("games"))
        {
            continue; // engine plugins, assets, apps
        }
        let uri = format!(
            "com.epicgames.launcher://apps/{}%3A{}%3A{}?action=launch&silent=true",
            item.catalog_namespace, item.catalog_item_id, item.app_name
        );
        let mut d = Discovered::new(
            Platform::Epic,
            item.display_name,
            Launch::Uri(uri),
            "epic-manifest",
        );
        d.external_id = Some(item.app_name);
        let dir = PathBuf::from(&item.install_location);
        if !item.launch_executable.is_empty() {
            d.exe = Some(dir.join(&item.launch_executable));
        }
        d.install_dir = Some(dir);
        d.size_bytes = (item.install_size > 0).then_some(item.install_size);
        out.push(d);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v2_journal_uses_latest_installation_state_and_skips_child_content() {
        let t = crate::testutil::tmp().unwrap();
        let cache = t.path().join("cache/prod/account/example");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(cache.join("library-cache.json"),r#"{"items":[{"title":"Example","appId":{"appName":"Example","itemId":"item","namespaceId":"ns"}}]}"#).unwrap();
        std::fs::write(
            cache.join("playtime-cache.json"),
            r#"{"items":[{"artifactId":"Example","totalTime":3600}]}"#,
        )
        .unwrap();
        let game = t.path().join("game");
        std::fs::create_dir_all(&game).unwrap();
        let row = serde_json::json!({"installationId":"install","complete":true,"dir":game,"platform":"Windows","namespace":"ns","itemId":"item","artifactId":"Example","launchExecutable":"Game.exe"});
        let child = serde_json::json!({"installationId":"dlc","parentInstallationId":"install","complete":true,"dir":game,"artifactId":"Example"});
        std::fs::write(
            t.path().join("installations.jsonl"),
            format!("{row}\n{child}\n"),
        )
        .unwrap();
        let found = detect_v2_in(t.path());
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].imported_playtime_secs, Some(3600));
        let mut removed = row.clone();
        removed["complete"] = serde_json::Value::Bool(false);
        std::fs::write(
            t.path().join("installations.jsonl"),
            format!("{row}\n{removed}\n"),
        )
        .unwrap();
        assert!(detect_v2_in(t.path()).is_empty());
    }

    #[test]
    fn parses_items_and_skips_dlc_and_broken() {
        let t = crate::testutil::tmp().unwrap();
        std::fs::write(t.path().join("a.item"), r#"{"DisplayName":"Control","InstallLocation":"D:\\Epic\\Control","LaunchExecutable":"Control.exe","AppName":"Calluna","CatalogNamespace":"ns","CatalogItemId":"cid","MainGameAppName":"Calluna","InstallSize":1234,"AppCategories":["public","games","applications"],"bIsIncompleteInstall":false}"#).unwrap();
        std::fs::write(t.path().join("b.item"), r#"{"DisplayName":"DLC","InstallLocation":"D:\\x","AppName":"dlc","MainGameAppName":"Calluna","AppCategories":["games"]}"#).unwrap();
        std::fs::write(t.path().join("c.item"), "{not json").unwrap();
        std::fs::write(t.path().join("d.item"), r#"{"DisplayName":"Plugin","InstallLocation":"x","AppName":"p","AppCategories":["plugins"]}"#).unwrap();
        std::fs::write(t.path().join("e.item"), r#"{"DisplayName":"Half","InstallLocation":"x","AppName":"h","bIsIncompleteInstall":true}"#).unwrap();
        let f = detect_in(t.path());
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].title, "Control");
        match &f[0].launch {
            Launch::Uri(u) => assert!(u.contains("ns%3Acid%3ACalluna")),
            _ => panic!(),
        }
    }
}
