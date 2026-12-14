//! Read-only adapters for first-party launcher caches. Authentication stays in
//! the official launchers: this module never opens cookies, tokens or auth stores.

use crate::model::{normalize_title, Platform};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct CachedGame {
    pub platform: Platform,
    pub id: String,
    pub title: String,
    pub aliases: Vec<String>,
    pub seconds: Option<i64>,
    pub observed_at: i64,
    pub cover: Option<String>,
    pub background: Option<String>,
    pub logo: Option<String>,
}

fn json(path: &Path) -> Option<Value> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > 64 * 1024 * 1024 {
        return None;
    }
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

pub fn epic_root() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("com.epicgames.eglv2"))
}

pub fn xbox_cache_path() -> Option<PathBuf> {
    Some(
        PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
            .join("Packages/Microsoft.GamingApp_8wekyb3d8bbwe/LocalState/AsyncCache.db"),
    )
}

fn text(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_string()
}

fn number(v: &Value) -> Option<i64> {
    v.as_i64()
        .or_else(|| v.as_str()?.parse().ok())
        .filter(|n| *n >= 0)
}

fn timestamp(ms: Option<i64>) -> i64 {
    ms.map(|n| n / 1000)
        .unwrap_or(0)
        .clamp(0, crate::model::now_ts())
}

pub fn trusted_art_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    let host = rest.split('/').next().unwrap_or("");
    matches!(
        host,
        "cdn1.epicgames.com"
            | "cdn2.epicgames.com"
            | "cdn2.unrealengine.com"
            | "cdn1.unrealengine.com"
            | "store-images.s-microsoft.com"
    )
}

fn art_url(v: &Value, key: &str) -> Option<String> {
    v[key]
        .as_str()
        .filter(|u| trusted_art_url(u))
        .map(|s| s.replace(' ', "%20"))
}

/// The new Epic launcher caches cloud totals in seconds and original CDN art.
/// Choose the most recently refreshed account cache; never add multiple accounts.
pub fn epic_in(root: &Path) -> Vec<CachedGame> {
    let prod = root.join("cache/prod");
    let catalog = json(&prod.join("catalog-cache.json")).unwrap_or(Value::Null);
    let product_art = json(&prod.join("product-art-cache.json")).unwrap_or(Value::Null);
    let mapping = json(&prod.join("product-mapping-cache.json")).unwrap_or(Value::Null);
    let accounts = std::fs::read_dir(prod.join("account"))
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| {
            let library = json(&e.path().join("library-cache.json"))?;
            let played = json(&e.path().join("playtime-cache.json")).unwrap_or(Value::Null);
            let at = number(&played["cachedAt"])
                .unwrap_or(0)
                .max(number(&library["cachedAt"]).unwrap_or(0));
            Some((at, library, played))
        })
        .max_by_key(|(at, _, _)| *at);
    let Some((_, library, played)) = accounts else {
        return Vec::new();
    };
    let seconds: HashMap<String, i64> = played["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| {
            Some((
                p["artifactId"].as_str()?.to_string(),
                number(&p["totalTime"])?,
            ))
        })
        .collect();
    let observed_at = timestamp(number(&played["cachedAt"]));
    let empty = Vec::new();
    library["items"]
        .as_array()
        .unwrap_or(&empty)
        .iter()
        .filter_map(|item| {
            let id = item["appId"]["appName"].as_str()?.to_string();
            let title = item["title"].as_str()?.to_string();
            let cat = catalog["items"]
                .as_object()
                .and_then(|items| {
                    items.values().find(|c| {
                        c["item"]["id"] == item["appId"]["itemId"]
                            && c["item"]["namespace"] == item["appId"]["namespaceId"]
                    })
                })
                .map(|c| &c["item"]);
            let slug = mapping["mapping"][&id].as_str();
            let product = slug
                .and_then(|slug| {
                    product_art["entries"]
                        .as_object()?
                        .values()
                        .find(|p| p["art"]["slug"].as_str() == Some(slug))
                })
                .map(|p| &p["art"]);
            let key_image = |portrait: bool| -> Option<String> {
                cat?["keyImages"]
                    .as_array()?
                    .iter()
                    .filter(|a| {
                        let w = a["width"].as_u64().unwrap_or(0);
                        let h = a["height"].as_u64().unwrap_or(0);
                        w > 0 && h > 0 && (h > w) == portrait
                    })
                    .max_by_key(|a| {
                        a["width"].as_u64().unwrap_or(0) * a["height"].as_u64().unwrap_or(0)
                    })
                    .and_then(|a| art_url(a, "url"))
            };
            Some(CachedGame {
                platform: Platform::Epic,
                seconds: seconds.get(&id).copied(),
                id,
                title,
                aliases: vec![],
                observed_at,
                cover: product
                    .and_then(|p| art_url(p, "portraitUrl"))
                    .or_else(|| key_image(true)),
                background: product
                    .and_then(|p| art_url(p, "landscapeUrl"))
                    .or_else(|| key_image(false)),
                logo: product.and_then(|p| art_url(p, "logoUrl")),
            })
        })
        .collect()
}

fn cache_rows(conn: &Connection, scope: &str) -> Vec<(String, Value)> {
    let Ok(mut stmt) = conn.prepare("SELECT key,value FROM AsyncCache WHERE scope=?1") else {
        return vec![];
    };
    let Ok(rows) = stmt.query_map([scope], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
    }) else {
        return vec![];
    };
    rows.flatten()
        .filter_map(|(k, v)| Some((k, serde_json::from_str(&v).ok()?)))
        .collect()
}

/// Xbox's own cached MinutesPlayed values. Missing values mean unavailable,
/// including titles which do not publish that stat; they are never fabricated.
pub fn xbox_in(path: &Path) -> Vec<CachedGame> {
    let Ok(conn) = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    ) else {
        return vec![];
    };
    let active_user = cache_rows(&conn, "user_profile")
        .into_iter()
        .find_map(|(_, p)| p["xuid"].as_str().map(str::to_string));
    let mut totals: HashMap<String, i64> = HashMap::new();
    for (key, value) in cache_rows(&conn, "achievements") {
        if !key.starts_with("userStats_") {
            continue;
        }
        if let Some(user) = &active_user {
            if !key.starts_with(&format!("userStats_{user}_")) {
                continue;
            }
        }
        let Some(title_id) = key.rsplit('_').next() else {
            continue;
        };
        let Some(minutes) = value.as_array().and_then(|stats| {
            stats
                .iter()
                .find(|s| s["name"] == "MinutesPlayed")
                .and_then(|s| number(&s["value"]))
        }) else {
            continue;
        };
        if let Some(seconds) = minutes.checked_mul(60) {
            totals
                .entry(title_id.to_string())
                .and_modify(|n| *n = (*n).max(seconds))
                .or_insert(seconds);
        }
    }
    let observed_at = crate::util::mtime_secs(path).min(crate::model::now_ts());
    cache_rows(&conn, "product_summary")
        .into_iter()
        .filter_map(|(id, value)| {
            let data = &value["data"];
            let title = data["title"].as_str()?.to_string();
            let mut aliases = vec![];
            let mut seconds = None;
            if let Some(ids) = data["alternateIds"].as_array() {
                for alt in ids {
                    if alt["idType"] == "PACKAGEFAMILYNAME" {
                        aliases.push(text(alt, "id"));
                    }
                    if alt["idType"] == "XBOXTITLEID" {
                        seconds = totals.get(&text(alt, "id")).copied().or(seconds);
                    }
                }
            }
            let best = |purposes: &[&str]| -> Option<String> {
                let art = data["artwork"].as_array()?;
                purposes.iter().find_map(|purpose| {
                    art.iter()
                        .filter(|a| a["purpose"].as_str() == Some(purpose))
                        .max_by_key(|a| {
                            a["width"].as_u64().unwrap_or(0) * a["height"].as_u64().unwrap_or(0)
                        })
                        .and_then(|a| art_url(a, "uri"))
                })
            };
            Some(CachedGame {
                platform: Platform::Xbox,
                id: data["StoreId"].as_str().unwrap_or(&id).to_string(),
                title,
                aliases,
                seconds,
                observed_at,
                cover: best(&["POSTER", "BRANDEDKEYART", "BOXART"]),
                background: best(&["TITLEDHEROART", "SUPERHEROART"]),
                logo: best(&["LOGO"]),
            })
        })
        .collect()
}

pub fn load() -> Vec<CachedGame> {
    let mut games = epic_root().map(|r| epic_in(&r)).unwrap_or_default();
    games.extend(xbox_cache_path().map(|p| xbox_in(&p)).unwrap_or_default());
    // Arena has no Steam capsule. Its publisher-supplied Epic poster is a
    // verified 1200x1600 asset, also used on the game's Epic store listing.
    games.push(CachedGame {
        platform: Platform::Standalone, id:"bsg:arena".into(),
        title:"Escape from Tarkov: Arena".into(),aliases:vec![],seconds:None,observed_at:0,
        cover:Some("https://cdn1.epicgames.com/spt-assets/eb7eff84d8ba4b3e8d512589c5048187/escape-from-tarkov-arena-1v9vu.jpg".into()),
        background:None,logo:None,
    });
    games
}

pub fn find_art<'a>(
    games: &'a [CachedGame],
    title: &str,
    identifiers: &[(crate::model::Platform, String)],
) -> impl Iterator<Item = &'a CachedGame> {
    let title = normalize_title(title);
    let identifiers = identifiers.to_vec();
    games.iter().filter(move |g| {
        normalize_title(&g.title) == title
            || identifiers.iter().any(|(platform, id)| {
                (*platform == g.platform
                    || (*platform == Platform::MsStore && g.platform == Platform::Xbox))
                    && (&g.id == id || g.aliases.contains(id))
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn xbox_minutes_are_converted_and_missing_values_remain_unknown() {
        let temp = crate::testutil::tmp().unwrap();
        let path = temp.path().join("cache.db");
        let c = Connection::open(&path).unwrap();
        c.execute_batch(
            "CREATE TABLE AsyncCache(scope TEXT,scopeVersion INTEGER,key TEXT,value TEXT);",
        )
        .unwrap();
        for (scope, key, value) in [
            (
                "achievements",
                "userStats_user_123",
                r#"[{"name":"MinutesPlayed","value":"90"}]"#,
            ),
            (
                "achievements",
                "userStats_user_456",
                r#"[{"name":"MinutesPlayed"}]"#,
            ),
            (
                "product_summary",
                "A",
                r#"{"data":{"title":"Known","alternateIds":[{"idType":"XBOXTITLEID","id":"123"}]}}"#,
            ),
            (
                "product_summary",
                "B",
                r#"{"data":{"title":"Unknown","alternateIds":[{"idType":"XBOXTITLEID","id":"456"}]}}"#,
            ),
        ] {
            c.execute(
                "INSERT INTO AsyncCache VALUES(?1,1,?2,?3)",
                rusqlite::params![scope, key, value],
            )
            .unwrap();
        }
        drop(c);
        let games = xbox_in(&path);
        assert_eq!(
            games.iter().find(|g| g.title == "Known").unwrap().seconds,
            Some(5400)
        );
        assert_eq!(
            games.iter().find(|g| g.title == "Unknown").unwrap().seconds,
            None
        );
        assert!(!trusted_art_url(
            "https://cdn1.epicgames.com.evil.invalid/image.jpg"
        ));
        assert!(!trusted_art_url("file:///C:/secret"));
    }
    #[test]
    fn epic_reads_seconds_and_portrait_without_opening_auth_storage() {
        let temp = crate::testutil::tmp().unwrap();
        let account = temp.path().join("cache/prod/account/test-account");
        std::fs::create_dir_all(&account).unwrap();
        std::fs::write(account.join("library-cache.json"),r#"{"items":[{"title":"Example","appId":{"appName":"Example","itemId":"item","namespaceId":"ns"}}],"cachedAt":100000}"#).unwrap();
        std::fs::write(
            account.join("playtime-cache.json"),
            r#"{"items":[{"artifactId":"Example","totalTime":7200}],"cachedAt":100000}"#,
        )
        .unwrap();
        std::fs::write(temp.path().join("cache/prod/catalog-cache.json"),r#"{"items":{"x":{"item":{"id":"item","namespace":"ns","keyImages":[{"url":"https://cdn1.epicgames.com/portrait.jpg","width":1200,"height":1600}]}}}}"#).unwrap();
        let games = epic_in(temp.path());
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].seconds, Some(7200));
        assert_eq!(
            games[0].cover.as_deref(),
            Some("https://cdn1.epicgames.com/portrait.jpg")
        );
    }
}
