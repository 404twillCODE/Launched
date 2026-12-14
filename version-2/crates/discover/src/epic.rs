//! Epic Games Store: only the public free-games feed that the store's own
//! free-games page reads. Epic publishes no catalogue source: its store
//! search is an undocumented GraphQL service (a plain request is refused
//! with HTTP 400) and its store pages refuse non-browser clients (HTTP 403),
//! so the full catalogue is not used.
//!
//! The feed carries no usable tags, so each free game's tags are looked up
//! by title on Steam, and a free game is suggested only when it matches the
//! player's taste like any other suggestion. `isCodeRedemptionOnly` is not
//! used as a filter: it is set on real, claimable free games too.

use crate::model::{Price, Region};
use crate::text::url_encode;
use serde_json::Value;

const FEED_URL: &str = "https://store-site-backend-static.ak.epicgames.com/freeGamesPromotions";

/// Sends: the locale and the country code.
pub fn feed_url(region: &Region) -> String {
    format!(
        "{FEED_URL}?locale={}&country={c}&allowCountries={c}",
        url_encode(&region.locale),
        c = url_encode(&region.country)
    )
}

/// A game that is free to keep on Epic right now.
#[derive(Debug, Clone, PartialEq)]
pub struct FreeGame {
    pub title: String,
    pub url: String,
    pub price: Price,
    /// ISO end time of the free offer.
    pub ends: String,
    pub cover_wide: Option<String>,
    pub cover_tall: Option<String>,
}

fn image(el: &Value, kinds: &[&str]) -> Option<String> {
    let images = el["keyImages"].as_array()?;
    kinds.iter().find_map(|kind| {
        images
            .iter()
            .find(|i| i["type"].as_str() == Some(kind))
            .and_then(|i| crate::http::cover_url(i["url"].as_str()))
    })
}

fn usable_slug(s: Option<&str>) -> Option<String> {
    let s = s?.trim();
    let ok = !s.is_empty()
        && s != "[]"
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '/');
    ok.then(|| s.to_string())
}

/// Games whose free offer is running at `now_iso` (see
/// [`crate::text::iso_utc`]). Mystery placeholders, upcoming offers and
/// anything without a store page are skipped.
pub fn parse_free(body: &str, region: &Region, now_iso: &str) -> Vec<FreeGame> {
    let Ok(root) = serde_json::from_str::<Value>(body) else {
        return Vec::new();
    };
    let Some(elements) = root["data"]["Catalog"]["searchStore"]["elements"].as_array() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for el in elements {
        let Some(title) = el["title"].as_str().map(str::trim) else {
            continue;
        };
        if title.is_empty() || title.to_lowercase().starts_with("mystery game") {
            continue;
        }
        let total = &el["price"]["totalPrice"];
        if total["discountPrice"].as_u64() != Some(0) {
            continue;
        }
        let running = el["promotions"]["promotionalOffers"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|group| group["promotionalOffers"].as_array())
            .flatten()
            .find(|offer| {
                let start = offer["startDate"].as_str().unwrap_or("");
                let end = offer["endDate"].as_str().unwrap_or("");
                start.get(..19).is_some_and(|s| s <= now_iso)
                    && end.get(..19).is_some_and(|e| e > now_iso)
            });
        let Some(offer) = running else {
            continue;
        };
        let slug = usable_slug(el["productSlug"].as_str())
            .or_else(|| usable_slug(el["offerMappings"][0]["pageSlug"].as_str()))
            .or_else(|| usable_slug(el["catalogNs"]["mappings"][0]["pageSlug"].as_str()));
        let Some(slug) = slug else {
            continue;
        };
        let original_minor = total["originalPrice"].as_u64().unwrap_or(0);
        let original_text = total["fmtPrice"]["originalPrice"]
            .as_str()
            .filter(|t| original_minor > 0 && *t != "0")
            .map(str::to_string);
        out.push(FreeGame {
            title: title.to_string(),
            url: format!("https://store.epicgames.com/{}/p/{slug}", region.locale),
            price: Price {
                final_minor: 0,
                original_minor,
                discount_percent: if original_minor > 0 { 100 } else { 0 },
                currency: total["currencyCode"].as_str().map(str::to_string),
                final_text: "Free".into(),
                original_text,
            },
            ends: offer["endDate"].as_str().unwrap_or("").to_string(),
            cover_wide: image(el, &["OfferImageWide", "DieselStoreFrontWide"]),
            cover_tall: image(el, &["OfferImageTall", "Thumbnail"]),
        });
    }
    out
}
