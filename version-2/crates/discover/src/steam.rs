//! Steam: the public store query service on api.steampowered.com and the
//! public tag list on store.steampowered.com. No key, no login.
//!
//! `IStoreQueryService` answers without a key and is what Steam's own store
//! pages call, but Valve does not list it in its documented Web API. It may
//! change; everything here is parsed loosely and a change makes Steam drop
//! out quietly rather than fail the run.

use crate::model::{Candidate, Price, Region, Store};
use crate::text::{is_adult_tag, tag_factor, tag_key, url_encode};
use serde_json::{json, Value};
use std::collections::HashMap;

pub const TAGS_URL: &str = "https://store.steampowered.com/tagdata/populartags/english";
const QUERY_URL: &str = "https://api.steampowered.com/IStoreQueryService/Query/v1/";
const ITEMS_URL: &str = "https://api.steampowered.com/IStoreBrowseService/GetItems/v1/";
const SUGGEST_URL: &str = "https://api.steampowered.com/IStoreQueryService/SearchSuggestions/v1/";
const ASSET_BASE: &str = "https://shared.fastly.steamstatic.com/store_item_assets/";

/// Results asked for per query.
pub const QUERY_COUNT: u32 = 40;

/// Steam's sort order 12. Not documented; observed to list a tag's best
/// selling games first. Local ranking decides the final order anyway.
const SORT_POPULAR: u32 = 12;

/// Steam's content descriptors for adult-only sexual content (3) and
/// frequent nudity or sexual content (4).
const ADULT_DESCRIPTORS: &[u64] = &[3, 4];

/// Steam's tag list: id to English name.
#[derive(Debug, Clone, Default)]
pub struct TagCatalog {
    by_key: HashMap<String, u32>,
    names: HashMap<u32, String>,
}

impl TagCatalog {
    pub fn parse(body: &str) -> Option<TagCatalog> {
        let list: Vec<Value> = serde_json::from_str(body).ok()?;
        let mut cat = TagCatalog::default();
        for item in list {
            let (Some(id), Some(name)) = (item["tagid"].as_u64(), item["name"].as_str()) else {
                continue;
            };
            let id = id as u32;
            cat.by_key.entry(tag_key(name)).or_insert(id);
            cat.names.insert(id, name.to_string());
        }
        (!cat.names.is_empty()).then_some(cat)
    }

    pub fn id(&self, key: &str) -> Option<u32> {
        self.by_key.get(key).copied()
    }

    pub fn name(&self, id: u32) -> Option<&str> {
        self.names.get(&id).map(String::as_str)
    }
}

fn context(region: &Region) -> Value {
    json!({ "language": "english", "country_code": region.country })
}

fn data_request() -> Value {
    json!({
        "include_basic_info": true,
        "include_tag_count": 20,
        "include_reviews": true,
        "include_assets": true,
        "include_all_purchase_options": true
    })
}

/// A query for released games that carry every tag in `tag_ids`.
/// Sends: the tag ids, the country code, the language and the page size.
pub fn query_url(tag_ids: &[u32], region: &Region) -> String {
    let groups: Vec<Value> = tag_ids.iter().map(|id| json!({ "tagids": [id] })).collect();
    let input = json!({
        "query": {
            "start": 0,
            "count": QUERY_COUNT,
            "sort": SORT_POPULAR,
            "filters": {
                "released_only": true,
                "type_filters": { "include_games": true },
                "tagids_must_match": groups
            }
        },
        "context": context(region),
        "data_request": data_request()
    });
    format!("{QUERY_URL}?input_json={}", url_encode(&input.to_string()))
}

/// A title search, used only to look up tags for Epic's free games.
/// Sends: that public title, the country code and the language.
pub fn suggest_url(title: &str, region: &Region) -> String {
    let input = json!({
        "search_term": title,
        "max_results": 5,
        "context": context(region),
        "data_request": data_request()
    });
    format!(
        "{SUGGEST_URL}?input_json={}",
        url_encode(&input.to_string())
    )
}

/// Tags of the given apps. Used only by the separately allowed tag lookup.
/// Sends: the app ids, the country code and the language.
pub fn items_url(appids: &[u32], region: &Region) -> String {
    let ids: Vec<Value> = appids.iter().map(|id| json!({ "appid": id })).collect();
    let input = json!({
        "ids": ids,
        "context": context(region),
        "data_request": { "include_tag_count": 20 }
    });
    format!("{ITEMS_URL}?input_json={}", url_encode(&input.to_string()))
}

/// App id to tag names, most relevant first, from a GetItems answer.
pub fn parse_tag_names(body: &str, tags: &TagCatalog) -> HashMap<u32, Vec<String>> {
    let mut out = HashMap::new();
    let Ok(root) = serde_json::from_str::<Value>(body) else {
        return out;
    };
    for it in root["response"]["store_items"]
        .as_array()
        .into_iter()
        .flatten()
    {
        let Some(appid) = it["appid"].as_u64() else {
            continue;
        };
        let mut list: Vec<(f64, &str)> = it["tags"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| {
                let name = tags.name(t["tagid"].as_u64()? as u32)?;
                Some((t["weight"].as_f64().unwrap_or(0.0), name))
            })
            .collect();
        list.sort_by(|a, b| b.0.total_cmp(&a.0));
        if !list.is_empty() {
            out.insert(
                appid as u32,
                list.into_iter().map(|(_, n)| n.to_string()).collect(),
            );
        }
    }
    out
}

/// Reads the store items of a Query or SearchSuggestions answer.
pub fn parse_items(body: &str, tags: &TagCatalog) -> Vec<Candidate> {
    let Ok(root) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let Some(items) = root["response"]["store_items"].as_array() else {
        return Vec::new();
    };
    items.iter().filter_map(|it| parse_item(it, tags)).collect()
}

fn cents(v: &Value) -> Option<u64> {
    v.as_str()
        .and_then(|s| s.parse().ok())
        .or_else(|| v.as_u64())
}

fn parse_item(it: &Value, tags: &TagCatalog) -> Option<Candidate> {
    if it["success"].as_u64() != Some(1) || it["visible"].as_bool() == Some(false) {
        return None;
    }
    // type 0 is a game; anything else (DLC, software, video) is skipped.
    if it["type"].as_u64().unwrap_or(0) != 0 {
        return None;
    }
    let appid = it["appid"].as_u64()? as u32;
    let title = it["name"].as_str()?.trim().to_string();
    if title.is_empty() {
        return None;
    }

    let price = if it["is_free"].as_bool() == Some(true) {
        Price::free()
    } else {
        let opt = &it["best_purchase_option"];
        let final_minor = cents(&opt["final_price_in_cents"])?;
        let original_minor = cents(&opt["original_price_in_cents"]).unwrap_or(final_minor);
        let discount = opt["discount_pct"].as_u64().unwrap_or(0).min(100) as u8;
        let final_text = opt["formatted_final_price"]
            .as_str()
            .map(str::to_string)
            .unwrap_or_else(|| format!("{:.2}", final_minor as f64 / 100.0));
        Price {
            final_minor,
            original_minor,
            discount_percent: if original_minor > final_minor {
                discount
            } else {
                0
            },
            currency: None,
            final_text,
            original_text: opt["formatted_original_price"]
                .as_str()
                .filter(|_| original_minor > final_minor)
                .map(str::to_string),
        }
    };

    let mut tag_list = Vec::new();
    if let Some(arr) = it["tags"].as_array() {
        let max = arr
            .iter()
            .filter_map(|t| t["weight"].as_f64())
            .fold(0.0_f64, f64::max)
            .max(1.0);
        for t in arr {
            let Some(id) = t["tagid"].as_u64() else {
                continue;
            };
            let Some(name) = tags.name(id as u32) else {
                continue;
            };
            let weight = (t["weight"].as_f64().unwrap_or(0.0) / max) as f32;
            let key = tag_key(name);
            let factor = tag_factor(&key);
            tag_list.push((key, name.to_string(), weight * factor));
        }
    }

    let descriptors: Vec<u64> = it["content_descriptorids"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_u64).collect())
        .unwrap_or_default();
    let adult = descriptors.iter().any(|d| ADULT_DESCRIPTORS.contains(d))
        || tag_list.iter().any(|(k, _, _)| is_adult_tag(k));

    let reviews = &it["reviews"]["summary_filtered"];
    let review_count = reviews["review_count"].as_u64().unwrap_or(0) as u32;
    let review_percent = reviews["percent_positive"]
        .as_f64()
        .filter(|_| review_count > 0)
        .map(|p| p as f32);

    let assets = &it["assets"];
    let asset = |field: &str| -> Option<String> {
        let file = assets[field].as_str()?;
        let format = assets["asset_url_format"].as_str()?;
        let url = format!("{ASSET_BASE}{}", format.replace("${FILENAME}", file));
        crate::http::cover_url(Some(&url))
    };

    let path = it["store_url_path"]
        .as_str()
        .map(str::to_string)
        .unwrap_or_else(|| format!("app/{appid}"));

    Some(Candidate {
        store: Store::Steam,
        store_id: appid.to_string(),
        steam_appid: Some(appid),
        title,
        tags: tag_list,
        review_percent,
        review_count,
        price,
        cover_wide: asset("header").or_else(|| asset("main_capsule")),
        cover_tall: asset("library_capsule"),
        description: it["basic_info"]["short_description"]
            .as_str()
            .map(str::to_string),
        url: format!("https://store.steampowered.com/{path}/"),
        adult,
        early_access: it["is_early_access"].as_bool().unwrap_or(false),
        free_until: None,
    })
}
