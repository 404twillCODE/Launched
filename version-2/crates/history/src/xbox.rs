//! Xbox app: `LocalState/AsyncCache.db` of the `Microsoft.GamingApp` package, one SQLite
//! table `AsyncCache(scope, scopeVersion, key, value)` holding JSON values.
//!
//! - scope `achievements`, key `userStats_<user>_<titleId>`: a list of stats; `MinutesPlayed`
//!   is the total, as a string of minutes. Many titles do not publish it, and the app only
//!   caches it after the game's page or statistics have been opened.
//! - scope `achievements`, key `titleInfo_<user>_<titleId>`: `name` of the title.
//! - scope `product_summary`: store listing with `alternateIds` (`XBOXTITLEID`,
//!   `PACKAGEFAMILYNAME`) used to match installed packages.
//! - scope `user_profile`: the signed-in user's id, used only to pick that user's rows.
//!
//! The cache holds no last-played date. The database is read from a private copy.

use crate::model::{Observation, Origin, MAX_SECONDS};
use crate::platform::Platform;
use crate::source::{file_time, json_int, ReadError, Snapshot};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

fn rows(snap: &Snapshot, scope: &str) -> Vec<(String, Value)> {
    let Ok(mut stmt) = snap
        .conn()
        .prepare("SELECT key, value FROM AsyncCache WHERE scope = ?1")
    else {
        return Vec::new();
    };
    stmt.query_map([scope], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
    })
    .map(|rows| {
        rows.flatten()
            .filter_map(|(k, v)| Some((k, serde_json::from_str(&v?).ok()?)))
            .collect()
    })
    .unwrap_or_default()
}

/// Splits `prefix_<user>_<titleId>` into (user, titleId).
fn user_and_title<'a>(key: &'a str, prefix: &str) -> Option<(&'a str, &'a str)> {
    let rest = key.strip_prefix(prefix)?;
    let (user, title) = rest.rsplit_once('_')?;
    (!user.is_empty() && !title.is_empty()).then_some((user, title))
}

#[derive(Default)]
struct Title {
    name: String,
    aliases: Vec<String>,
}

pub fn read(db: &Path, now: i64) -> Result<Vec<Observation>, ReadError> {
    let snap = Snapshot::open(db, 1024 * 1024 * 1024)?;
    if !snap.has_table("AsyncCache") {
        return Err(ReadError::Unreadable("AsyncCache table is missing".into()));
    }
    let active_user = rows(&snap, "user_profile")
        .into_iter()
        .find_map(|(_, p)| p["xuid"].as_str().map(str::to_string));
    let mine = |user: &str| active_user.as_deref().is_none_or(|a| a == user);

    let achievements = rows(&snap, "achievements");
    let mut minutes: BTreeMap<String, u64> = BTreeMap::new();
    let mut titles: BTreeMap<String, Title> = BTreeMap::new();
    for (key, value) in &achievements {
        if let Some((user, title_id)) = user_and_title(key, "userStats_") {
            if !mine(user) {
                continue;
            }
            let Some(m) = value.as_array().and_then(|stats| {
                stats
                    .iter()
                    .find(|s| s["name"] == "MinutesPlayed")
                    .and_then(|s| json_int(&s["value"]))
            }) else {
                continue;
            };
            let m = m as u64;
            if m.saturating_mul(60) > MAX_SECONDS {
                continue;
            }
            let e = minutes.entry(title_id.to_string()).or_insert(0);
            *e = (*e).max(m);
        } else if let Some((user, title_id)) = user_and_title(key, "titleInfo_") {
            if !mine(user) {
                continue;
            }
            if let Some(name) = value["name"].as_str() {
                titles.entry(title_id.to_string()).or_default().name = name.to_string();
            }
        }
    }
    if minutes.is_empty() {
        return Err(ReadError::NoData);
    }
    for (store_key, value) in rows(&snap, "product_summary") {
        let data = &value["data"];
        let Some(ids) = data["alternateIds"].as_array() else {
            continue;
        };
        let Some(title_id) = ids
            .iter()
            .find(|a| a["idType"] == "XBOXTITLEID")
            .and_then(|a| a["id"].as_str())
        else {
            continue;
        };
        if !minutes.contains_key(title_id) {
            continue;
        }
        let entry = titles.entry(title_id.to_string()).or_default();
        if entry.name.is_empty() {
            entry.name = data["title"].as_str().unwrap_or_default().to_string();
        }
        let store_id = data["StoreId"].as_str().unwrap_or(&store_key).to_string();
        let pfns = ids
            .iter()
            .filter(|a| a["idType"] == "PACKAGEFAMILYNAME")
            .filter_map(|a| a["id"].as_str().map(str::to_string));
        for alias in pfns.chain(std::iter::once(store_id)) {
            if !alias.is_empty() && !entry.aliases.contains(&alias) {
                entry.aliases.push(alias);
            }
        }
    }
    let observed_at = file_time(db).min(now);
    Ok(minutes
        .into_iter()
        .map(|(title_id, m)| {
            let info = titles.remove(&title_id).unwrap_or_default();
            let mut o = Observation::new(Platform::Xbox, Origin::Launcher);
            o.external_id = Some(title_id);
            o.aliases = info.aliases;
            o.title = info.name;
            o.seconds = Some(m * 60);
            o.observed_at = observed_at;
            o
        })
        .collect())
}
