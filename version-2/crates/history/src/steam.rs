//! Steam: `userdata/<account>/config/localconfig.vdf` holds `Playtime` (minutes) and
//! `LastPlayed` (Unix seconds) per app id. App manifests in each library folder supply titles.
//! No login files (`config/config.vdf`, `loginusers.vdf`, `ssfn*`) are opened.

use crate::model::{plausible_time, Observation, Origin, MAX_SECONDS};
use crate::platform::Platform;
use crate::source::{file_time, read_text, ReadError};
use crate::vdf;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Default)]
struct App {
    minutes: Option<u64>,
    last_played: Option<i64>,
    observed_at: i64,
}

/// Reads every account under `root/userdata`. When several accounts have played the same
/// app, the larger total and the later date are kept; totals are never added across accounts.
pub fn read(root: &Path, now: i64) -> Result<Vec<Observation>, ReadError> {
    let users = std::fs::read_dir(root.join("userdata")).map_err(|_| ReadError::NotFound)?;
    let mut apps: BTreeMap<u32, App> = BTreeMap::new();
    let mut parsed_any = false;
    let mut last_error = None;
    for user in users.flatten() {
        let path = user.path().join("config").join("localconfig.vdf");
        let text = match read_text(&path, 64 * 1024 * 1024) {
            Ok(text) => text,
            Err(ReadError::NotFound) => continue,
            Err(e) => {
                last_error = Some(e);
                continue;
            }
        };
        let tree = match vdf::parse(&text) {
            Ok(tree) => tree,
            Err(e) => {
                last_error = Some(ReadError::Unreadable(format!("localconfig.vdf: {e}")));
                continue;
            }
        };
        parsed_any = true;
        let observed_at = file_time(&path).min(now);
        let Some(list) = tree.path(&["UserLocalConfigStore", "Software", "Valve", "Steam", "apps"])
        else {
            continue;
        };
        for (id, node) in list.entries() {
            let Ok(id) = id.parse::<u32>() else { continue };
            let minutes = node
                .int("Playtime")
                .and_then(|m| u64::try_from(m).ok())
                .filter(|m| m.saturating_mul(60) <= MAX_SECONDS);
            let last = node.int("LastPlayed").and_then(|t| plausible_time(t, now));
            if minutes.is_none() && last.is_none() {
                continue;
            }
            let app = apps.entry(id).or_default();
            app.minutes = app.minutes.max(minutes);
            app.last_played = app.last_played.max(last);
            app.observed_at = app.observed_at.max(observed_at);
        }
    }
    if !parsed_any {
        return Err(last_error.unwrap_or(ReadError::NoData));
    }
    let titles = manifest_titles(root, now);
    Ok(apps
        .into_iter()
        .map(|(id, app)| {
            let (title, manifest_last) = titles.get(&id).cloned().unwrap_or_default();
            let mut o = Observation::new(Platform::Steam, Origin::Launcher);
            o.external_id = Some(id.to_string());
            o.title = title;
            o.seconds = app.minutes.map(|m| m * 60);
            o.last_played = app.last_played.max(manifest_last);
            o.observed_at = app.observed_at;
            o
        })
        .collect())
}

/// Steam library folders: the root itself plus each `path` in `libraryfolders.vdf`.
pub fn library_folders(root: &Path) -> Vec<PathBuf> {
    let mut out = vec![root.to_path_buf()];
    let file = root.join("steamapps").join("libraryfolders.vdf");
    if let Ok(tree) = read_text(&file, 4 * 1024 * 1024)
        .ok()
        .map(|t| vdf::parse(&t))
        .transpose()
    {
        if let Some(folders) = tree.as_ref().and_then(|t| t.get("libraryfolders")) {
            for (_, folder) in folders.entries() {
                if let Some(path) = folder.text("path") {
                    let path = PathBuf::from(path);
                    if !out.iter().any(|p| same_dir(p, &path)) {
                        out.push(path);
                    }
                }
            }
        }
    }
    out
}

fn same_dir(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        p.to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_ascii_lowercase()
    };
    norm(a) == norm(b)
}

/// App id → (name, manifest `LastPlayed`) from installed app manifests.
fn manifest_titles(root: &Path, now: i64) -> BTreeMap<u32, (String, Option<i64>)> {
    let mut out = BTreeMap::new();
    for lib in library_folders(root) {
        let Ok(dir) = std::fs::read_dir(lib.join("steamapps")) else {
            continue;
        };
        for entry in dir.flatten() {
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if !(name.starts_with("appmanifest_") && name.ends_with(".acf")) {
                continue;
            }
            let Ok(tree) = read_text(&entry.path(), 1024 * 1024)
                .map_err(|_| ())
                .and_then(|t| vdf::parse(&t).map_err(|_| ()))
            else {
                continue;
            };
            let Some(state) = tree.get("AppState") else {
                continue;
            };
            let Some(id) = state.int("appid").and_then(|n| u32::try_from(n).ok()) else {
                continue;
            };
            let title = state.text("name").unwrap_or_default().to_string();
            let last = state.int("LastPlayed").and_then(|t| plausible_time(t, now));
            out.entry(id).or_insert((title, last));
        }
    }
    out
}
