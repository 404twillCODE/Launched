//! Epic Games launcher (the newer `com.epicgames.eglv2` app): per-account caches under
//! `cache/prod/account/<account>/`. `playtime-cache.json` lists `artifactId` and
//! `totalTime` in seconds; `library-cache.json` maps `appId.appName` to a title.
//! Only those two files are opened. The cache has no last-played date.

use crate::model::{Observation, Origin, MAX_SECONDS};
use crate::platform::Platform;
use crate::source::{json_int, read_json, ReadError};
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

const LIMIT: u64 = 64 * 1024 * 1024;

struct Account {
    cached_at: i64,
    playtime: Value,
    library: Value,
}

fn cached_at(v: &Value) -> i64 {
    json_int(&v["cachedAt"]).unwrap_or(0)
}

/// Reads the most recently refreshed account cache. Several accounts are never added
/// together: the launcher keeps a folder per account that has ever signed in.
pub fn read(root: &Path, now: i64) -> Result<Vec<Observation>, ReadError> {
    let accounts_dir = root.join("cache").join("prod").join("account");
    let dirs = std::fs::read_dir(&accounts_dir).map_err(|_| ReadError::NotFound)?;
    let mut best: Option<Account> = None;
    let mut last_error = None;
    for dir in dirs.flatten() {
        let path = dir.path();
        if !path.is_dir() {
            continue;
        }
        let playtime = match read_json(&path.join("playtime-cache.json"), LIMIT) {
            Ok(v) => v,
            Err(ReadError::NotFound) => continue,
            Err(e) => {
                last_error = Some(e);
                continue;
            }
        };
        let library = read_json(&path.join("library-cache.json"), LIMIT).unwrap_or(Value::Null);
        let account = Account {
            cached_at: cached_at(&playtime).max(cached_at(&library)),
            playtime,
            library,
        };
        if best
            .as_ref()
            .is_none_or(|b| account.cached_at > b.cached_at)
        {
            best = Some(account);
        }
    }
    let Some(account) = best else {
        return Err(last_error.unwrap_or(ReadError::NoData));
    };
    let titles: HashMap<&str, &str> = account.library["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| Some((item["appId"]["appName"].as_str()?, item["title"].as_str()?)))
        .collect();
    // cachedAt is in milliseconds
    let observed_at = (cached_at(&account.playtime) / 1000).clamp(0, now);
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut out: Vec<Observation> = Vec::new();
    for item in account.playtime["items"].as_array().into_iter().flatten() {
        let Some(id) = item["artifactId"].as_str().filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(seconds) = json_int(&item["totalTime"])
            .map(|n| n as u64)
            .filter(|n| *n <= MAX_SECONDS)
        else {
            continue;
        };
        if let Some(&i) = seen.get(id) {
            out[i].seconds = out[i].seconds.max(Some(seconds));
            continue;
        }
        let mut o = Observation::new(Platform::Epic, Origin::Launcher);
        o.external_id = Some(id.to_string());
        o.title = titles.get(id).copied().unwrap_or_default().to_string();
        o.seconds = Some(seconds);
        o.observed_at = observed_at;
        seen.insert(id.to_string(), out.len());
        out.push(o);
    }
    if out.is_empty() {
        return Err(ReadError::NoData);
    }
    Ok(out)
}
