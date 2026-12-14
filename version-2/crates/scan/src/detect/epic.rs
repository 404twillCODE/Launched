//! Epic Games Store. Two layouts exist:
//! - the classic launcher's `*.item` manifests under `%ProgramData%\Epic\EpicGamesLauncher\Data\Manifests`;
//! - the newer launcher's `installations.jsonl` journal under `%LOCALAPPDATA%\com.epicgames.eglv2`,
//!   whose titles come from the account's `library-cache.json`.

use super::Ctx;
use crate::model::{Install, Launch, Platform, SizeSource, Source};
use crate::titles;
use crate::util;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

pub fn detect(cx: &Ctx) -> Vec<Install> {
    let mut out = Vec::new();
    if let Some(pd) = &cx.env.program_data {
        out.extend(from_manifests(
            &pd.join("Epic")
                .join("EpicGamesLauncher")
                .join("Data")
                .join("Manifests"),
        ));
    }
    if let Some(la) = &cx.env.local_app_data {
        out.extend(from_journal(&la.join("com.epicgames.eglv2")));
    }
    out
}

fn launch_uri(namespace: &str, item: &str, app: &str) -> String {
    format!(
        "com.epicgames.launcher://apps/{}%3A{}%3A{}?action=launch&silent=true",
        util::url_encode(namespace),
        util::url_encode(item),
        util::url_encode(app)
    )
}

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
    incomplete: bool,
}

pub fn from_manifests(dir: &Path) -> Vec<Install> {
    let mut out = Vec::new();
    for e in util::list_dir(dir) {
        if e.is_dir || !e.name.ends_with(".item") {
            continue;
        }
        let Some(item) =
            util::read_text(&e.path).and_then(|t| serde_json::from_str::<Item>(&t).ok())
        else {
            continue;
        };
        if item.incomplete || item.app_name.is_empty() || item.display_name.trim().is_empty() {
            continue;
        }
        // add-ons point at their base game
        if !item.main_game_app_name.is_empty() && item.main_game_app_name != item.app_name {
            continue;
        }
        // plugins, engine versions and other non-game content
        if !item.app_categories.is_empty()
            && !item
                .app_categories
                .iter()
                .any(|c| c.eq_ignore_ascii_case("games"))
        {
            continue;
        }
        let Some(dir) = util::path_from_record(&item.install_location).filter(|d| d.is_dir())
        else {
            continue;
        };
        let exe = (!item.launch_executable.is_empty())
            .then(|| dir.join(item.launch_executable.replace('/', "\\")));
        out.push(
            Install::new(
                Platform::Epic,
                &item.display_name,
                Launch::uri(launch_uri(
                    &item.catalog_namespace,
                    &item.catalog_item_id,
                    &item.app_name,
                )),
                Source::EpicManifest,
            )
            .with_id(&item.app_name)
            .with_dir(&dir)
            .with_exe(exe)
            .with_size(Some(item.install_size), SizeSource::Manifest),
        );
    }
    out
}

/// Titles by app name from the most recently cached account library.
fn library_titles(root: &Path) -> HashMap<String, String> {
    let accounts = root.join("cache").join("prod").join("account");
    let newest = util::list_dir(&accounts)
        .into_iter()
        .filter(|e| e.is_dir)
        .filter_map(|e| {
            let doc: Value =
                serde_json::from_str(&util::read_text(&e.path.join("library-cache.json"))?).ok()?;
            let at = doc["cachedAt"].as_i64().unwrap_or(0);
            Some((at, doc))
        })
        .max_by_key(|(at, _)| *at);
    let mut out = HashMap::new();
    if let Some((_, doc)) = newest {
        for item in doc["items"].as_array().into_iter().flatten() {
            if let (Some(app), Some(title)) =
                (item["appId"]["appName"].as_str(), item["title"].as_str())
            {
                out.insert(app.to_string(), title.to_string());
            }
        }
    }
    out
}

pub fn from_journal(root: &Path) -> Vec<Install> {
    let Some(text) = util::read_text(&root.join("installations.jsonl")) else {
        return Vec::new();
    };
    // the journal appends a line per change: the last line of an installation wins
    let mut latest: BTreeMap<String, Value> = BTreeMap::new();
    for line in text.lines() {
        let Ok(v) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        if let Some(id) = v["installationId"].as_str() {
            latest.insert(id.to_string(), v);
        }
    }
    let titles = library_titles(root);
    let mut out = Vec::new();
    for v in latest.values() {
        let s = |k: &str| v[k].as_str().unwrap_or("").trim().to_string();
        if v["complete"] != Value::Bool(true)
            || !s("parentInstallationId").is_empty()
            || !matches!(s("platform").as_str(), "" | "Windows" | "Win32")
        {
            continue;
        }
        let app = s("artifactId");
        let Some(dir) = util::path_from_record(&s("dir")).filter(|d| d.is_dir()) else {
            continue;
        };
        if app.is_empty() {
            continue;
        }
        let exe_rel = s("launchExecutable");
        let exe = (!exe_rel.is_empty()).then(|| dir.join(exe_rel.replace('/', "\\")));
        let title = titles.get(&app).cloned().unwrap_or_else(|| {
            titles::pretty(&titles::strip_version(
                &dir.file_name().unwrap_or_default().to_string_lossy(),
            ))
        });
        out.push(
            Install::new(
                Platform::Epic,
                title,
                Launch::uri(launch_uri(&s("namespace"), &s("itemId"), &app)),
                Source::EpicJournal,
            )
            .with_id(app)
            .with_dir(&dir)
            .with_exe(exe),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::detect::testing;

    fn esc(p: &Path) -> String {
        p.to_string_lossy().replace('\\', "\\\\")
    }

    #[test]
    fn journal_keeps_last_state_and_skips_children() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("eglv2");
        let text = include_str!("../../tests/fixtures/epic/installations.jsonl")
            .replace("{ROOT}", &esc(t.path()));
        testing::write(&root.join("installations.jsonl"), &text);
        testing::write(
            &root
                .join("cache")
                .join("prod")
                .join("account")
                .join("abc")
                .join("library-cache.json"),
            include_str!("../../tests/fixtures/epic/library-cache.json"),
        );
        std::fs::create_dir_all(t.path().join("Paper Crane")).unwrap();
        std::fs::create_dir_all(t.path().join("Orbit Rush")).unwrap();
        let mut found = from_journal(&root);
        found.sort_by(|a, b| a.title.cmp(&b.title));
        assert_eq!(found.len(), 2, "{found:?}");
        assert_eq!(found[0].title, "Orbit Rush\u{2122}");
        assert_eq!(
            found[0].exe.as_deref(),
            Some(
                t.path()
                    .join("Orbit Rush")
                    .join("Bin")
                    .join("Orbit.exe")
                    .as_path()
            )
        );
        assert_eq!(found[1].title, "Paper Crane");
        assert_eq!(found[1].external_id.as_deref(), Some("art1"));
        assert_eq!(
            found[1].launch.target,
            "com.epicgames.launcher://apps/ns1%3Aitem1%3Aart1?action=launch&silent=true"
        );
    }

    #[test]
    fn journal_without_titles_uses_folder_name() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("eglv2");
        let text = include_str!("../../tests/fixtures/epic/installations.jsonl")
            .replace("{ROOT}", &esc(t.path()));
        testing::write(&root.join("installations.jsonl"), &text);
        std::fs::create_dir_all(t.path().join("Paper Crane")).unwrap();
        let found = from_journal(&root);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].title, "Paper Crane");
    }

    #[test]
    fn classic_manifests() {
        let t = tempfile::tempdir().unwrap();
        let m = t.path().join("Manifests");
        let text =
            include_str!("../../tests/fixtures/epic/legacy.item").replace("{ROOT}", &esc(t.path()));
        testing::write(&m.join("ABC.item"), &text);
        testing::write(
            &m.join("DLC.item"),
            &text.replace("\"AppName\": \"Tidewater\"", "\"AppName\": \"TideDlc\""),
        );
        testing::write(
            &m.join("Plugin.item"),
            &text
                .replace("\"AppName\": \"Tidewater\"", "\"AppName\": \"Plug\"")
                .replace(
                    "\"MainGameAppName\": \"Tidewater\"",
                    "\"MainGameAppName\": \"\"",
                )
                .replace("\"games\", ", ""),
        );
        testing::write(&m.join("Broken.item"), "{ nope");
        std::fs::create_dir_all(t.path().join("Tidewater")).unwrap();
        let found = from_manifests(&m);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].size_bytes, Some(1234567));
        assert_eq!(
            found[0].launch.target,
            "com.epicgames.launcher://apps/tidens%3Atideitem%3ATidewater?action=launch&silent=true"
        );
    }
}
