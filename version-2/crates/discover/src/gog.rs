//! GOG: the public catalogue service at catalog.gog.com that gog.com's own
//! store pages use. No key, no login. Not formally documented by GOG, so it
//! is parsed loosely and a change makes GOG drop out quietly.

use crate::model::{Candidate, Price, Region, Store};
use crate::text::{is_adult_tag, tag_factor, tag_key, url_encode};
use serde_json::Value;
use std::collections::HashMap;

const CATALOG_URL: &str = "https://catalog.gog.com/v1/catalog";

/// Results asked for per query.
pub const QUERY_COUNT: u32 = 40;

fn region_params(region: &Region) -> String {
    format!(
        "countryCode={}&currencyCode={}&locale={}",
        url_encode(&region.country),
        url_encode(&region.currency),
        url_encode(&region.locale)
    )
}

/// One product, asked for only to read GOG's full tag list.
/// Sends: the country, currency and locale.
pub fn tag_list_url(region: &Region) -> String {
    format!(
        "{CATALOG_URL}?limit=1&productType=in:game&{}",
        region_params(region)
    )
}

/// Best-selling games with one tag.
/// Sends: the tag slug, the country, currency and locale.
pub fn query_url(tag_slug: &str, region: &Region) -> String {
    format!(
        "{CATALOG_URL}?limit={QUERY_COUNT}&tags=in:{}&order=desc:bestselling&productType=in:game&{}",
        url_encode(tag_slug),
        region_params(region)
    )
}

/// GOG's tags: tag key to slug.
#[derive(Debug, Clone, Default)]
pub struct TagSlugs(HashMap<String, String>);

impl TagSlugs {
    pub fn parse(body: &str) -> Option<TagSlugs> {
        let root: Value = serde_json::from_str(body).ok()?;
        let list = root["filters"]["fullTagsList"].as_array()?;
        let mut map = HashMap::new();
        for t in list {
            if let (Some(name), Some(slug)) = (t["name"].as_str(), t["slug"].as_str()) {
                map.entry(tag_key(name)).or_insert_with(|| slug.to_string());
            }
        }
        (!map.is_empty()).then_some(TagSlugs(map))
    }

    pub fn slug(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }
}

/// "13.26" as 1326.
fn minor(v: &Value) -> Option<u64> {
    let s = v.as_str()?;
    let (whole, frac) = s.split_once('.').unwrap_or((s, "0"));
    let whole: u64 = whole.parse().ok()?;
    let mut frac = frac.to_string();
    frac.truncate(2);
    while frac.len() < 2 {
        frac.push('0');
    }
    Some(whole * 100 + frac.parse::<u64>().ok()?)
}

pub fn parse_items(body: &str) -> Vec<Candidate> {
    let Ok(root) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let Some(products) = root["products"].as_array() else {
        return Vec::new();
    };
    products.iter().filter_map(parse_item).collect()
}

fn parse_item(p: &Value) -> Option<Candidate> {
    if p["productType"].as_str() != Some("game") {
        return None;
    }
    let id = p["id"].as_str()?.to_string();
    let title = p["title"].as_str()?.trim().to_string();
    let url = p["storeLink"].as_str()?.to_string();
    if title.is_empty() || !url.starts_with("https://www.gog.com/") {
        return None;
    }

    let price = &p["price"];
    let final_minor = minor(&price["finalMoney"]["amount"])?;
    let original_minor = minor(&price["baseMoney"]["amount"]).unwrap_or(final_minor);
    let discount_percent = if original_minor > final_minor {
        (((original_minor - final_minor) as f64 / original_minor as f64) * 100.0).round() as u8
    } else {
        0
    };
    let price = Price {
        final_minor,
        original_minor,
        discount_percent,
        currency: price["finalMoney"]["currency"].as_str().map(str::to_string),
        final_text: if final_minor == 0 {
            "Free".to_string()
        } else {
            price["final"].as_str()?.to_string()
        },
        original_text: price["base"]
            .as_str()
            .filter(|_| discount_percent > 0)
            .map(str::to_string),
    };

    // GOG tags have no weights; earlier tags are taken as more relevant.
    let mut tags = Vec::new();
    let mut adult = false;
    let lists = [p["genres"].as_array(), p["tags"].as_array()];
    for list in lists.into_iter().flatten() {
        for t in list {
            let Some(name) = t["name"].as_str() else {
                continue;
            };
            let key = tag_key(name);
            adult |= is_adult_tag(&key);
            if tags
                .iter()
                .any(|(k, _, _): &(String, String, f32)| *k == key)
            {
                continue;
            }
            let weight = 1.0 / (1.0 + 0.2 * tags.len() as f32);
            let factor = tag_factor(&key);
            tags.push((key, name.to_string(), weight * factor));
        }
    }

    // reviewsRating is out of 50.
    let review_count = p["reviewsCount"].as_u64().unwrap_or(0) as u32;
    let review_percent = p["reviewsRating"]
        .as_f64()
        .filter(|r| *r > 0.0 && review_count > 0)
        .map(|r| (r * 2.0) as f32);

    Some(Candidate {
        store: Store::Gog,
        store_id: id,
        steam_appid: None,
        title,
        tags,
        review_percent,
        review_count,
        price,
        cover_wide: crate::http::cover_url(p["coverHorizontal"].as_str()),
        cover_tall: crate::http::cover_url(p["coverVertical"].as_str()),
        description: None,
        url,
        adult,
        // The catalogue answer has no reliable early-access flag.
        early_access: false,
        free_until: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn money() {
        assert_eq!(minor(&Value::from("13.26")), Some(1326));
        assert_eq!(minor(&Value::from("5")), Some(500));
        assert_eq!(minor(&Value::from("0.5")), Some(50));
    }
}
