//! Catalogue caches kept on this PC by the Epic Games Launcher and the Xbox app. They name
//! each game's original store art (on Epic's and Microsoft's CDNs) and carry descriptions.
//!
//! Read-only. Nothing here opens sign-in data, cookies or tokens: only the catalogue
//! files, and the Epic library list to map an app name to its catalogue item.

use crate::found::{https, Found};
use crate::model::Details;
use crate::text::{clip, normalize_title, strip_html, MAX_DESCRIPTION};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Largest cache file parsed.
const MAX_JSON_FILE: u64 = 64 << 20;

fn read_json(path: &Path) -> Option<Value> {
    if std::fs::metadata(path).ok()?.len() > MAX_JSON_FILE {
        return None;
    }
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

fn local_app_data() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
}

fn s(v: &Value) -> Option<String> {
    v.as_str()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(String::from)
}

fn push_url(list: &mut Vec<String>, v: &Value) {
    if let Some(u) = v.as_str().and_then(https) {
        if !list.contains(&u) {
            list.push(u);
        }
    }
}

// ---------------------------------------------------------------- Epic

struct EpicEntry {
    /// Lower-case ids: catalogue item id, `namespace:item`, app names.
    ids: Vec<String>,
    title: String,
    is_main_game: bool,
    found: Found,
}

/// The Epic launcher's catalogue cache, loaded once per run.
#[derive(Default)]
pub struct EpicCatalog {
    entries: Vec<EpicEntry>,
}

impl EpicCatalog {
    /// `%LOCALAPPDATA%\com.epicgames.eglv2`.
    pub fn default_root() -> Option<PathBuf> {
        Some(local_app_data()?.join("com.epicgames.eglv2"))
    }

    pub fn load(root: &Path) -> EpicCatalog {
        let prod = root.join("cache").join("prod");
        let catalog = read_json(&prod.join("catalog-cache.json")).unwrap_or(Value::Null);
        let art_cache = read_json(&prod.join("product-art-cache.json")).unwrap_or(Value::Null);
        let mapping = read_json(&prod.join("product-mapping-cache.json")).unwrap_or(Value::Null);

        // slug -> art block
        let mut art_by_slug: HashMap<String, &Value> = HashMap::new();
        if let Some(entries) = art_cache["entries"].as_object() {
            for e in entries.values() {
                if let Some(slug) = e["art"]["slug"].as_str() {
                    art_by_slug.insert(slug.to_string(), &e["art"]);
                }
            }
        }
        // (namespace, item) -> app names, from every account's library list
        let mut app_names: HashMap<(String, String), Vec<String>> = HashMap::new();
        let accounts = std::fs::read_dir(prod.join("account"))
            .into_iter()
            .flatten()
            .flatten();
        for acc in accounts {
            let Some(lib) = read_json(&acc.path().join("library-cache.json")) else {
                continue;
            };
            for it in lib["items"].as_array().into_iter().flatten() {
                let id = &it["appId"];
                if let (Some(app), Some(item), Some(ns)) = (
                    id["appName"].as_str(),
                    id["itemId"].as_str(),
                    id["namespaceId"].as_str(),
                ) {
                    let names = app_names
                        .entry((ns.to_string(), item.to_string()))
                        .or_default();
                    if !names.iter().any(|n| n == app) {
                        names.push(app.to_string());
                    }
                }
            }
        }

        let mut entries = Vec::new();
        for c in catalog["items"]
            .as_object()
            .into_iter()
            .flat_map(|m| m.values())
        {
            let item = &c["item"];
            let (Some(id), Some(ns)) = (item["id"].as_str(), item["namespace"].as_str()) else {
                continue;
            };
            let names = app_names
                .get(&(ns.to_string(), id.to_string()))
                .cloned()
                .unwrap_or_default();
            let art = names
                .iter()
                .find_map(|n| mapping["mapping"][n].as_str())
                .and_then(|slug| art_by_slug.get(slug).copied());
            let mut found = Found::default();
            if let Some(a) = art {
                push_url(&mut found.cover, &a["portraitUrl"]);
                push_url(&mut found.background, &a["landscapeUrl"]);
                push_url(&mut found.logo, &a["logoUrl"]);
            }
            let images = item["keyImages"].as_array();
            for (kinds, list) in [
                (
                    &["DieselGameBoxTall", "OfferImageTall"][..],
                    &mut found.cover,
                ),
                (
                    &["DieselGameBox", "OfferImageWide"][..],
                    &mut found.background,
                ),
                (&["DieselGameBoxLogo"][..], &mut found.logo),
            ] {
                for kind in kinds {
                    for img in images.into_iter().flatten() {
                        if img["type"].as_str() == Some(kind) {
                            push_url(list, &img["url"]);
                        }
                    }
                }
            }
            let details = Details {
                description: s(&item["description"])
                    .map(|d| strip_html(&d))
                    .filter(|d| !d.is_empty()),
                developer: s(&item["developer"]).or_else(|| art.and_then(|a| s(&a["developer"]))),
                publisher: None,
                release_date: art
                    .and_then(|a| s(&a["releaseDate"]))
                    .map(|d| d.chars().take(10).collect()),
                genres: Vec::new(),
                sources: Vec::new(),
            };
            found.details = (!details.is_empty()).then_some(details);
            let mut ids = vec![
                id.to_ascii_lowercase(),
                format!("{ns}:{id}").to_ascii_lowercase(),
            ];
            ids.extend(names.iter().map(|n| n.to_ascii_lowercase()));
            entries.push(EpicEntry {
                ids,
                title: item["title"]
                    .as_str()
                    .map(normalize_title)
                    .unwrap_or_default(),
                is_main_game: item["mainGameItem"].is_null(),
                found,
            });
        }
        EpicCatalog { entries }
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// By store id first; by exact title only when `title` is given and exactly one
    /// main game has it.
    pub fn find(&self, ids: &[String], title: Option<&str>) -> Option<&Found> {
        let ids: Vec<String> = ids.iter().map(|i| i.trim().to_ascii_lowercase()).collect();
        if let Some(e) = self
            .entries
            .iter()
            .find(|e| e.ids.iter().any(|i| ids.contains(i)))
        {
            return Some(&e.found);
        }
        let title = title.filter(|t| !t.is_empty())?;
        let mut hits = self
            .entries
            .iter()
            .filter(|e| e.is_main_game && e.title == title);
        let first = hits.next()?;
        hits.next().is_none().then_some(&first.found)
    }
}

// ---------------------------------------------------------------- Xbox

/// The Xbox app's catalogue cache (an SQLite file), opened read-only. Product entries
/// are read one at a time, so the 25 MB of JSON it holds is never loaded at once.
pub struct XboxCache {
    conn: Connection,
    /// Normalised title -> store id, built on first title lookup. `None` values mark
    /// titles shared by several products.
    titles: Option<HashMap<String, Option<String>>>,
}

impl XboxCache {
    pub fn default_path() -> Option<PathBuf> {
        Some(
            local_app_data()?
                .join("Packages")
                .join("Microsoft.GamingApp_8wekyb3d8bbwe")
                .join("LocalState")
                .join("AsyncCache.db"),
        )
    }

    pub fn open(path: &Path) -> Option<XboxCache> {
        if !path.is_file() {
            return None;
        }
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .ok()?;
        let _ = conn.busy_timeout(std::time::Duration::from_millis(500));
        // Fail now rather than on every lookup if the file is not what we expect.
        conn.prepare("SELECT scope,scopeVersion,key,value FROM AsyncCache LIMIT 0")
            .ok()?;
        Some(XboxCache { conn, titles: None })
    }

    fn data(&self, scope: &str, key: &str) -> Option<Value> {
        let text: String = self
            .conn
            .query_row(
                "SELECT value FROM AsyncCache WHERE scope=?1 AND key=?2 COLLATE NOCASE
                 ORDER BY scopeVersion DESC LIMIT 1",
                [scope, key],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()?;
        if text.len() > 4 << 20 {
            return None;
        }
        let v: Value = serde_json::from_str(&text).ok()?;
        Some(v["data"].clone())
    }

    fn store_id_for(&self, id: &str) -> Option<String> {
        let id = id.trim();
        if id.is_empty() {
            return None;
        }
        if let Some(sid) = self.data("product_altid_pfn", id).and_then(|d| s(&d)) {
            return Some(sid);
        }
        if let Some(sid) = self.data("product_altid_titleid", id).and_then(|d| s(&d)) {
            return Some(sid);
        }
        is_store_id(id).then(|| id.to_ascii_uppercase())
    }

    fn title_index(&mut self) -> &HashMap<String, Option<String>> {
        if self.titles.is_none() {
            let mut map: HashMap<String, Option<String>> = HashMap::new();
            if let Ok(mut st) = self.conn.prepare(
                "SELECT key, json_extract(value,'$.data.title') FROM AsyncCache
                 WHERE scope='product_summary'
                   AND json_valid(value)
                   AND upper(json_extract(value,'$.data.productKind'))='GAME'",
            ) {
                let rows = st.query_map([], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?))
                });
                for (key, title) in rows.into_iter().flatten().flatten() {
                    let Some(title) = title.map(|t| normalize_title(&t)) else {
                        continue;
                    };
                    map.entry(title)
                        .and_modify(|v| {
                            if v.as_deref() != Some(key.as_str()) {
                                *v = None
                            }
                        })
                        .or_insert(Some(key));
                }
            }
            self.titles = Some(map);
        }
        self.titles.get_or_insert_with(HashMap::new)
    }

    /// By package family name, Xbox title id or store id first; by exact title only when
    /// `title` is given and exactly one game has it.
    pub fn find(&mut self, ids: &[String], title: Option<&str>) -> Option<Found> {
        for id in ids {
            if let Some(found) = self
                .store_id_for(id)
                .and_then(|sid| self.data("product_summary", &sid))
                .map(|d| summary(&d))
            {
                return Some(found);
            }
        }
        let title = title.filter(|t| !t.is_empty())?;
        let sid = self.title_index().get(title).cloned().flatten()?;
        self.data("product_summary", &sid).map(|d| summary(&d))
    }
}

/// A Microsoft Store product id: 12 letters and digits, such as `9NBLGGH4R315`.
pub fn is_store_id(id: &str) -> bool {
    id.len() == 12 && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

fn summary(d: &Value) -> Found {
    let art = d["artwork"].as_array();
    let mut found = Found::default();
    for (purposes, list) in [
        (&["POSTER", "BRANDEDKEYART"][..], &mut found.cover),
        (
            &["SUPERHEROART", "TITLEDHEROART"][..],
            &mut found.background,
        ),
        (&["LOGO"][..], &mut found.logo),
    ] {
        for p in purposes {
            let mut matching: Vec<&Value> = art
                .into_iter()
                .flatten()
                .filter(|a| {
                    a["purpose"]
                        .as_str()
                        .is_some_and(|x| x.eq_ignore_ascii_case(p))
                })
                .collect();
            matching.sort_by_key(|a| {
                std::cmp::Reverse(
                    a["width"].as_u64().unwrap_or(0) * a["height"].as_u64().unwrap_or(0),
                )
            });
            for a in matching {
                push_url(
                    list,
                    if a["uri"].is_string() {
                        &a["uri"]
                    } else {
                        &a["url"]
                    },
                );
            }
        }
    }
    let details = Details {
        description: s(&d["shortDescription"])
            .or_else(|| s(&d["description"]))
            .map(|t| clip(&t, MAX_DESCRIPTION)),
        developer: s(&d["developer"]),
        publisher: s(&d["publisher"]),
        release_date: s(&d["releaseDate"]).map(|t| t.chars().take(10).collect()),
        genres: d["categories"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(s)
            .collect(),
        sources: Vec::new(),
    };
    found.details = (!details.is_empty()).then_some(details);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epic_cache_by_app_name_and_by_title() {
        let tmp = tempfile::tempdir().unwrap();
        let prod = tmp.path().join("cache/prod");
        let acc = prod.join("account/a1");
        std::fs::create_dir_all(&acc).unwrap();
        std::fs::write(
            acc.join("library-cache.json"),
            r#"{"items":[{"title":"Sample Quest","appId":{"appName":"SampleApp","itemId":"item1","namespaceId":"ns1"}}]}"#,
        )
        .unwrap();
        std::fs::write(
            prod.join("catalog-cache.json"),
            r#"{"items":{"x":{"item":{"id":"item1","namespace":"ns1","title":"Sample Quest","mainGameItem":null,
               "description":"A <b>sample</b> game.","developer":"Sample Studio",
               "keyImages":[{"type":"DieselGameBoxTall","url":"https://cdn1.epicgames.com/tall.jpg","width":1200,"height":1600},
                            {"type":"DieselGameBox","url":"https://cdn1.epicgames.com/wide.jpg","width":2560,"height":1440},
                            {"type":"Screenshot","url":"https://cdn1.epicgames.com/shot.jpg"},
                            {"type":"DieselGameBoxLogo","url":"https://evil.test/logo.png"}]}}}}"#,
        )
        .unwrap();
        std::fs::write(
            prod.join("product-mapping-cache.json"),
            r#"{"mapping":{"SampleApp":"sample-quest"}}"#,
        )
        .unwrap();
        std::fs::write(
            prod.join("product-art-cache.json"),
            r#"{"entries":{"e":{"art":{"slug":"sample-quest","portraitUrl":"https://cdn1.epicgames.com/portrait.jpg","logoUrl":"https://cdn1.epicgames.com/logo.png","releaseDate":"2020-05-01T00:00:00.000Z"}}}}"#,
        )
        .unwrap();
        let cat = EpicCatalog::load(tmp.path());
        assert_eq!(cat.len(), 1);
        let f = cat.find(&["sampleapp".into()], None).unwrap();
        assert_eq!(
            f.cover,
            vec![
                "https://cdn1.epicgames.com/portrait.jpg",
                "https://cdn1.epicgames.com/tall.jpg"
            ]
        );
        assert_eq!(f.background, vec!["https://cdn1.epicgames.com/wide.jpg"]);
        assert_eq!(
            f.logo,
            vec!["https://cdn1.epicgames.com/logo.png"],
            "untrusted hosts dropped"
        );
        let d = f.details.as_ref().unwrap();
        assert_eq!(d.description.as_deref(), Some("A sample game."));
        assert_eq!(d.developer.as_deref(), Some("Sample Studio"));
        assert_eq!(d.release_date.as_deref(), Some("2020-05-01"));
        assert!(cat.find(&[], Some("sample quest")).is_some());
        assert!(cat.find(&[], Some("sample quest 2")).is_none());
        assert!(cat.find(&["other".into()], None).is_none());
        assert!(EpicCatalog::load(&tmp.path().join("missing")).is_empty());
    }

    fn xbox_fixture(path: &Path) {
        let c = Connection::open(path).unwrap();
        c.execute_batch(
            "CREATE TABLE AsyncCache(scope TEXT NOT NULL, scopeVersion INTEGER NOT NULL, key TEXT NOT NULL,
             value TEXT NOT NULL, PRIMARY KEY(scope, scopeVersion, key));",
        )
        .unwrap();
        let summary = |id: &str, title: &str| {
            format!(
                r#"{{"type":2,"data":{{"StoreId":"{id}","title":"{title}","productKind":"Game",
                "shortDescription":"Drive things.","developer":"Dev A","publisher":"Pub B",
                "releaseDate":"2021-11-09T00:00:00Z","categories":["Racing & flying"],
                "artwork":[{{"purpose":"BOXART","uri":"https://store-images.s-microsoft.com/box","width":2160,"height":2160}},
                           {{"purpose":"POSTER","uri":"https://store-images.s-microsoft.com/poster","width":1440,"height":2160}},
                           {{"purpose":"SUPERHEROART","uri":"https://store-images.s-microsoft.com/hero","width":3840,"height":2160}}]}}}}"#
            )
        };
        for (scope, key, value) in [
            (
                "product_summary",
                "9AAAAAAAAAA1".to_string(),
                summary("9AAAAAAAAAA1", "Road Sample"),
            ),
            (
                "product_summary",
                "9AAAAAAAAAA2".to_string(),
                summary("9AAAAAAAAAA2", "Twin"),
            ),
            (
                "product_summary",
                "9AAAAAAAAAA3".to_string(),
                summary("9AAAAAAAAAA3", "Twin"),
            ),
            (
                "product_altid_pfn",
                "Sample.RoadSample_8wekyb3d8bbwe".to_string(),
                r#"{"type":2,"data":"9AAAAAAAAAA1"}"#.to_string(),
            ),
        ] {
            c.execute(
                "INSERT INTO AsyncCache VALUES(?1,1,?2,?3)",
                rusqlite::params![scope, key, value],
            )
            .unwrap();
        }
    }

    #[test]
    fn xbox_cache_by_package_name_store_id_and_unique_title() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("AsyncCache.db");
        xbox_fixture(&path);
        let mut x = XboxCache::open(&path).unwrap();
        let f = x
            .find(&["sample.roadsample_8wekyb3d8bbwe".into()], None)
            .unwrap();
        assert_eq!(f.cover, vec!["https://store-images.s-microsoft.com/poster"]);
        assert_eq!(
            f.background,
            vec!["https://store-images.s-microsoft.com/hero"]
        );
        assert!(f.logo.is_empty());
        let d = f.details.unwrap();
        assert_eq!(d.genres, vec!["Racing & flying"]);
        assert_eq!(d.release_date.as_deref(), Some("2021-11-09"));
        assert!(x.find(&["9AAAAAAAAAA1".into()], None).is_some());
        assert!(x.find(&[], Some("road sample")).is_some());
        assert!(
            x.find(&[], Some("twin")).is_none(),
            "ambiguous titles are not guessed"
        );
        assert!(x.find(&["nothing".into()], Some("nothing")).is_none());
        assert!(XboxCache::open(&tmp.path().join("none.db")).is_none());
    }
}
