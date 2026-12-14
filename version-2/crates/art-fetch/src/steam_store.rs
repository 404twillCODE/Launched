//! Steam's public store: title search, app details and the store asset list. No key, no
//! account. Requests carry an app id, or a title when searching.

use crate::found::Found;
use crate::model::Details;
use crate::text::{base_title, normalize_title, strip_html, url_encode};
use serde_json::Value;

const IMAGES: &str = "https://shared.steamstatic.com/store_item_assets";

pub fn search_url(title: &str) -> String {
    format!(
        "https://store.steampowered.com/api/storesearch/?term={}&l=english&cc=US",
        url_encode(title)
    )
}

pub fn details_url(appid: u32) -> String {
    format!("https://store.steampowered.com/api/appdetails?appids={appid}&l=english")
}

pub fn assets_url(appid: u32) -> String {
    let input = serde_json::json!({
        "ids": [{ "appid": appid }],
        "context": { "language": "english", "country_code": "US" },
        "data_request": { "include_assets": true }
    });
    format!(
        "https://api.steampowered.com/IStoreBrowseService/GetItems/v1/?input_json={}",
        url_encode(&input.to_string())
    )
}

/// The app id whose name matches `title`: exactly after normalising, or else equal once
/// edition words are dropped from both, and then only when one result qualifies. A
/// sequel or a longer name never matches ("Portal" is not "Portal 2").
pub fn pick_search(v: &Value, title: &str) -> Option<u32> {
    let want = normalize_title(title);
    if want.is_empty() {
        return None;
    }
    let items: Vec<(String, u32)> = v["items"]
        .as_array()?
        .iter()
        .filter(|it| it["type"].as_str().is_none_or(|t| t == "app"))
        .filter_map(|it| {
            let name = normalize_title(it["name"].as_str()?);
            let id = u32::try_from(it["id"].as_u64()?).ok()?;
            Some((name, id))
        })
        .collect();
    if let Some((_, id)) = items.iter().find(|(n, _)| *n == want) {
        return Some(*id);
    }
    let base = base_title(&want);
    let mut near = items.iter().filter(|(n, _)| base_title(n) == base);
    let first = near.next()?;
    near.next().is_none().then_some(first.1)
}

/// What appdetails says about an app.
#[derive(Debug, Clone, PartialEq)]
pub struct AppDetails {
    pub details: Details,
    /// For a demo: the full game.
    pub fullgame: Option<u32>,
    /// "game", "demo", "dlc", ...
    pub kind: Option<String>,
}

pub fn parse_details(v: &Value, appid: u32) -> Option<AppDetails> {
    let entry = &v[appid.to_string()];
    if entry["success"].as_bool() != Some(true) {
        return None;
    }
    let d = &entry["data"];
    let text = |k: &str| {
        d[k].as_str()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(String::from)
    };
    let list = |k: &str| {
        let j = d[k]
            .as_array()?
            .iter()
            .filter_map(|x| x.as_str())
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .collect::<Vec<_>>()
            .join(", ");
        (!j.is_empty()).then_some(j)
    };
    let details = Details {
        description: text("short_description")
            .map(|t| strip_html(&t))
            .filter(|t| !t.is_empty()),
        developer: list("developers"),
        publisher: list("publishers"),
        release_date: (d["release_date"]["coming_soon"].as_bool() != Some(true))
            .then(|| d["release_date"]["date"].as_str())
            .flatten()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(String::from),
        genres: d["genres"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|g| g["description"].as_str())
            .map(String::from)
            .collect(),
        sources: Vec::new(),
    };
    let fullgame = &d["fullgame"]["appid"];
    Some(AppDetails {
        details,
        fullgame: fullgame
            .as_str()
            .and_then(|s| s.parse().ok())
            .or_else(|| fullgame.as_u64().and_then(|n| u32::try_from(n).ok()))
            .filter(|&id| id != appid),
        kind: text("type"),
    })
}

/// A file name from the asset list: plain characters, no climbing out of the folder.
fn safe_file(f: &str) -> bool {
    !f.is_empty()
        && !f.contains("..")
        && !f.starts_with('/')
        && f.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/_-.".contains(&b))
}

/// Image URLs for an app: the current (often content-hashed) names from the asset list
/// first, then the long-standing fixed names. `assets` may be `Null`.
pub fn image_urls(appid: u32, assets: &Value) -> Found {
    let base = format!("steam/apps/{appid}/");
    // "steam/apps/<id>/${FILENAME}?t=<digits>" is the only format trusted.
    let version = assets["asset_url_format"].as_str().and_then(|f| {
        let tail = f.strip_prefix(&base)?.strip_prefix("${FILENAME}")?;
        if tail.is_empty() {
            Some(String::new())
        } else {
            let t = tail.strip_prefix("?t=")?;
            t.bytes()
                .all(|b| b.is_ascii_digit())
                .then(|| tail.to_string())
        }
    });
    let listed = |keys: &[&str]| -> Vec<String> {
        let Some(v) = &version else { return vec![] };
        keys.iter()
            .filter_map(|k| assets[*k].as_str())
            .filter(|f| safe_file(f))
            .map(|f| format!("{IMAGES}/{base}{f}{v}"))
            .collect()
    };
    let fixed = |files: &[&str]| -> Vec<String> {
        files
            .iter()
            .map(|f| format!("{IMAGES}/{base}{f}"))
            .collect()
    };
    let mut found = Found {
        cover: listed(&["library_capsule_2x", "library_capsule"]),
        background: listed(&["library_hero", "library_hero_2x"]),
        logo: Vec::new(),
        details: None,
    };
    found
        .cover
        .extend(fixed(&["library_600x900_2x.jpg", "library_600x900.jpg"]));
    found.background.extend(fixed(&["library_hero.jpg"]));
    found.logo.extend(fixed(&["logo.png", "logo_2x.png"]));
    for list in [&mut found.cover, &mut found.background, &mut found.logo] {
        let mut seen = std::collections::HashSet::new();
        list.retain(|u| seen.insert(u.split('?').next().unwrap_or(u).to_string()));
    }
    found
}

/// The asset block for `appid` in a GetItems answer, or `Null`.
pub fn assets_of(v: &Value, appid: u32) -> Value {
    v["response"]["store_items"]
        .as_array()
        .and_then(|items| {
            items
                .iter()
                .find(|i| i["appid"].as_u64() == Some(appid as u64) && i["success"] == 1)
        })
        .map(|i| i["assets"].clone())
        .unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn search_matches_exactly_or_by_edition_only() {
        let v = json!({"items":[
            {"type":"app","name":"Portal 2","id":620},
            {"type":"app","name":"Portal","id":400},
            {"type":"app","name":"Some Game: Definitive Edition","id":7},
            {"type":"app","name":"Twin GOTY","id":8},
            {"type":"app","name":"Twin Gold Edition","id":9}
        ]});
        assert_eq!(pick_search(&v, "Portal 2"), Some(620));
        assert_eq!(pick_search(&v, "portal"), Some(400));
        assert_eq!(pick_search(&v, "Some Game"), Some(7));
        assert_eq!(pick_search(&v, "Twin"), None, "two candidates: no guess");
        assert_eq!(pick_search(&v, "Portal 3"), None);
        let only_sequel = json!({"items":[{"type":"app","name":"Portal 2","id":620}]});
        assert_eq!(pick_search(&only_sequel, "Portal"), None);
        assert_eq!(pick_search(&json!({}), "Portal"), None);
    }

    #[test]
    fn details_are_parsed_and_nothing_is_filled_in() {
        let v = json!({"620":{"success":true,"data":{
            "type":"game","short_description":"The &quot;Perpetual&quot; <i>test</i>.",
            "developers":["Valve"],"publishers":["Valve"],
            "genres":[{"id":"1","description":"Action"},{"id":"25","description":"Adventure"}],
            "release_date":{"coming_soon":false,"date":"18 Apr, 2011"}}}});
        let d = parse_details(&v, 620).unwrap();
        assert_eq!(
            d.details.description.as_deref(),
            Some("The \"Perpetual\" test .")
        );
        assert_eq!(d.details.genres, vec!["Action", "Adventure"]);
        assert_eq!(d.details.release_date.as_deref(), Some("18 Apr, 2011"));
        assert_eq!(d.kind.as_deref(), Some("game"));
        assert_eq!(d.fullgame, None);

        let demo = json!({"5":{"success":true,"data":{"type":"demo","fullgame":{"appid":"4","name":"X"},
            "release_date":{"coming_soon":true,"date":"Coming soon"}}}});
        let d = parse_details(&demo, 5).unwrap();
        assert_eq!(d.fullgame, Some(4));
        assert_eq!(d.details.release_date, None);
        assert!(d.details.developer.is_none() && d.details.genres.is_empty());
        assert!(parse_details(&json!({"9":{"success":false}}), 9).is_none());
    }

    #[test]
    fn asset_names_are_trusted_only_in_the_expected_form() {
        let assets = json!({"asset_url_format":"steam/apps/123/${FILENAME}?t=42",
            "library_capsule_2x":"abc/library_capsule_2x.jpg",
            "library_capsule":"../other.jpg",
            "library_hero":"def/library_hero.jpg"});
        let f = image_urls(123, &assets);
        assert_eq!(
            f.cover,
            vec![
                "https://shared.steamstatic.com/store_item_assets/steam/apps/123/abc/library_capsule_2x.jpg?t=42",
                "https://shared.steamstatic.com/store_item_assets/steam/apps/123/library_600x900_2x.jpg",
                "https://shared.steamstatic.com/store_item_assets/steam/apps/123/library_600x900.jpg",
            ]
        );
        assert_eq!(f.background.len(), 2);
        assert_eq!(f.logo.len(), 2);
        // a format for another app, or with anything odd after the name, is ignored
        assert_eq!(image_urls(124, &assets).cover.len(), 2);
        let odd = json!({"asset_url_format":"steam/apps/123/${FILENAME}?t=1&x=y","library_capsule":"a.jpg"});
        assert_eq!(image_urls(123, &odd).cover.len(), 2);
        // without an asset list only the fixed names remain
        assert_eq!(image_urls(123, &Value::Null).cover.len(), 2);
        for u in f.cover.iter().chain(&f.background).chain(&f.logo) {
            assert!(crate::http::allowed_host(u).is_some(), "{u}");
        }
    }

    #[test]
    fn asset_block_is_found_by_app_id() {
        let v = json!({"response":{"store_items":[{"appid":1,"success":1,"assets":{"a":1}},{"appid":2,"success":2}]}});
        assert_eq!(assets_of(&v, 1), json!({"a":1}));
        assert_eq!(assets_of(&v, 2), Value::Null);
    }
}
