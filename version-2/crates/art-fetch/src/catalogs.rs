//! Other public catalogues, each looked up by a store id the game already has:
//! Microsoft's store catalogue (Xbox and Microsoft Store games) and GOG's game database
//! (GOG and Epic games). And SteamGridDB, only with the user's own key.

use crate::found::{https, Found};
use crate::launchers::is_store_id;
use crate::model::Details;
use crate::text::{clip, normalize_title, strip_html, url_encode, MAX_DESCRIPTION};
use serde_json::Value;

fn text(v: &Value) -> Option<String> {
    v.as_str()
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(String::from)
}

// ---------------------------------------------------------------- Microsoft Store

const MS: &str = "https://displaycatalog.mp.microsoft.com/v7.0/products";

/// The catalogue request for one id: a 12-character store id, or a package family name
/// (`Publisher.Name_hash`). Other ids have no public lookup.
pub fn ms_url(id: &str) -> Option<String> {
    let id = id.trim();
    if is_store_id(id) {
        Some(format!(
            "{MS}?bigIds={}&market=US&languages=en-us",
            id.to_ascii_uppercase()
        ))
    } else if is_package_family(id) {
        Some(format!(
            "{MS}/lookup?alternateId=PackageFamilyName&value={}&market=US&languages=en-us&fieldsTemplate=details",
            url_encode(id)
        ))
    } else {
        None
    }
}

fn is_package_family(id: &str) -> bool {
    let Some((name, publisher)) = id.rsplit_once('_') else {
        return false;
    };
    publisher.len() == 13
        && publisher.bytes().all(|b| b.is_ascii_alphanumeric())
        && !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-')
}

pub fn parse_ms(v: &Value) -> Option<Found> {
    let p = v["Products"].as_array()?.first()?;
    let lp = &p["LocalizedProperties"].as_array()?.first()?;
    let images = lp["Images"].as_array();
    let mut found = Found::default();
    for (purposes, list) in [
        (&["Poster", "BrandedKeyArt"][..], &mut found.cover),
        (
            &["SuperHeroArt", "TitledHeroArt"][..],
            &mut found.background,
        ),
        (&["Logo"][..], &mut found.logo),
    ] {
        for purpose in purposes {
            let mut matching: Vec<&Value> = images
                .into_iter()
                .flatten()
                .filter(|i| i["ImagePurpose"].as_str() == Some(purpose))
                .collect();
            matching.sort_by_key(|i| {
                std::cmp::Reverse(
                    i["Width"].as_u64().unwrap_or(0) * i["Height"].as_u64().unwrap_or(0),
                )
            });
            for i in matching {
                if let Some(u) = i["Uri"].as_str().and_then(https) {
                    if !list.contains(&u) {
                        list.push(u);
                    }
                }
            }
        }
    }
    let props = &p["Properties"];
    let details = Details {
        description: text(&lp["ShortDescription"])
            .or_else(|| text(&lp["ProductDescription"]))
            .map(|t| {
                clip(
                    &t.split_whitespace().collect::<Vec<_>>().join(" "),
                    MAX_DESCRIPTION,
                )
            }),
        developer: text(&lp["DeveloperName"]),
        publisher: text(&lp["PublisherName"]),
        release_date: p["MarketProperties"]
            .as_array()
            .and_then(|m| m.first())
            .and_then(|m| text(&m["OriginalReleaseDate"]))
            .filter(|d| !d.starts_with("0001") && !d.starts_with("1753"))
            .map(|d| d.chars().take(10).collect()),
        genres: props["Categories"]
            .as_array()
            .map(|a| a.iter().filter_map(text).collect())
            .filter(|g: &Vec<String>| !g.is_empty())
            .or_else(|| text(&props["Category"]).map(|c| vec![c]))
            .unwrap_or_default(),
        sources: Vec::new(),
    };
    found.details = (!details.is_empty()).then_some(details);
    Some(found)
}

// ---------------------------------------------------------------- GOG game database

/// `platform` is `gog` or `epic`; `id` is the GOG product id or the Epic app name.
pub fn gamesdb_url(platform: &str, id: &str) -> Option<String> {
    let id = id.trim();
    let ok = match platform {
        "gog" => !id.is_empty() && id.len() <= 20 && id.bytes().all(|b| b.is_ascii_digit()),
        "epic" => !id.is_empty() && id.len() <= 128,
        _ => false,
    };
    ok.then(|| {
        format!(
            "https://gamesdb.gog.com/platforms/{platform}/external_releases/{}",
            url_encode(id)
        )
    })
}

fn gamesdb_image(v: &Value, ext: &str) -> Option<String> {
    let f = v["url_format"].as_str()?;
    https(&f.replace("{formatter}", "").replace("{ext}", ext))
}

fn localized(v: &Value) -> Option<String> {
    text(&v["en-US"])
        .or_else(|| text(&v["*"]))
        .or_else(|| text(v))
}

pub fn parse_gamesdb(v: &Value) -> Option<Found> {
    let g = &v["game"];
    if !g.is_object() {
        return None;
    }
    let mut found = Found::default();
    let cover = gamesdb_image(&g["vertical_cover"], "jpg");
    if let Some(c) = &cover {
        found.cover.push(c.clone());
    }
    if let Some(b) = gamesdb_image(&g["background"], "jpg") {
        found.background.push(b);
    }
    // Some entries name the cover as their logo; a poster is not a logo.
    let cover_id = g["vertical_cover"]["url_format"].as_str();
    if g["logo"]["url_format"].as_str() != cover_id || cover_id.is_none() {
        if let Some(l) = gamesdb_image(&g["logo"], "png") {
            found.logo.push(l);
        }
    }
    let names = |k: &str| -> Vec<String> {
        g[k].as_array()
            .into_iter()
            .flatten()
            .filter_map(|x| localized(&x["name"]))
            .collect()
    };
    let join = |list: Vec<String>| (!list.is_empty()).then(|| list.join(", "));
    let details = Details {
        description: localized(&g["summary"])
            .or_else(|| localized(&v["summary"]))
            .map(|t| strip_html(&t))
            .filter(|t| !t.is_empty()),
        developer: join(names("developers")),
        publisher: join(names("publishers")),
        release_date: text(&g["first_release_date"])
            .or_else(|| text(&v["first_release_date"]))
            .map(|d| d.chars().take(10).collect()),
        genres: names("genres"),
        sources: Vec::new(),
    };
    found.details = (!details.is_empty()).then_some(details);
    Some(found)
}

// ---------------------------------------------------------------- SteamGridDB

const SGDB: &str = "https://www.steamgriddb.com/api/v2";

pub fn sgdb_search_url(title: &str) -> String {
    format!("{SGDB}/search/autocomplete/{}", url_encode(title))
}

/// SteamGridDB's id for the game whose name matches `title` exactly (after normalising),
/// when exactly one does.
pub fn sgdb_pick(v: &Value, title: &str) -> Option<u64> {
    let want = normalize_title(title);
    let mut hits = v["data"]
        .as_array()?
        .iter()
        .filter(|g| g["name"].as_str().map(normalize_title).as_deref() == Some(want.as_str()))
        .filter_map(|g| g["id"].as_u64());
    let first = hits.next()?;
    hits.next().is_none().then_some(first)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SgdbGame {
    Steam(u32),
    Id(u64),
}

/// The image list request for a slot: grids (600x900 covers), heroes or logos.
pub fn sgdb_art_url(kind: crate::model::Slot, game: SgdbGame) -> Option<String> {
    use crate::model::Slot;
    let (path, query) = match kind {
        Slot::Cover => (
            "grids",
            "dimensions=600x900&types=static&nsfw=false&humor=false",
        ),
        Slot::Background => ("heroes", "types=static&nsfw=false&humor=false"),
        Slot::Logo => ("logos", "types=static&nsfw=false&humor=false"),
        Slot::Icon => return None,
    };
    let target = match game {
        SgdbGame::Steam(id) => format!("steam/{id}"),
        SgdbGame::Id(id) => format!("game/{id}"),
    };
    Some(format!("{SGDB}/{path}/{target}?{query}"))
}

/// The first few image URLs, in SteamGridDB's own order (best scored first).
pub fn sgdb_images(v: &Value) -> Vec<String> {
    v["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|i| i["nsfw"].as_bool() != Some(true))
        .filter_map(|i| i["url"].as_str().and_then(https))
        .take(3)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Slot;
    use serde_json::json;

    #[test]
    fn ms_ids_and_answer() {
        assert!(ms_url("9NKX70BBCDRN")
            .unwrap()
            .contains("bigIds=9NKX70BBCDRN"));
        assert!(ms_url("Microsoft.624F8B84B80_8wekyb3d8bbwe")
            .unwrap()
            .contains("alternateId=PackageFamilyName&value=Microsoft.624F8B84B80_8wekyb3d8bbwe"));
        assert_eq!(ms_url("1234567890"), None);
        assert_eq!(ms_url("../x"), None);
        let v = json!({"Products":[{"LocalizedProperties":[{
            "DeveloperName":"Dev","PublisherName":"Pub","ShortDescription":"Short  text.",
            "Images":[{"ImagePurpose":"BoxArt","Uri":"//store-images.s-microsoft.com/image/box","Width":2160,"Height":2160},
                      {"ImagePurpose":"Poster","Uri":"//store-images.s-microsoft.com/image/poster","Width":1440,"Height":2160},
                      {"ImagePurpose":"TitledHeroArt","Uri":"//store-images.s-microsoft.com/image/titled","Width":1920,"Height":1080},
                      {"ImagePurpose":"SuperHeroArt","Uri":"//store-images.s-microsoft.com/image/hero","Width":3840,"Height":2160},
                      {"ImagePurpose":"Logo","Uri":"//elsewhere.test/logo","Width":300,"Height":300}]}],
            "Properties":{"Category":"Racing & flying"},
            "MarketProperties":[{"OriginalReleaseDate":"2021-11-09T05:00:00.0000000Z"}]}]});
        let f = parse_ms(&v).unwrap();
        assert_eq!(
            f.cover,
            vec!["https://store-images.s-microsoft.com/image/poster"]
        );
        assert_eq!(
            f.background,
            vec![
                "https://store-images.s-microsoft.com/image/hero",
                "https://store-images.s-microsoft.com/image/titled"
            ]
        );
        assert!(f.logo.is_empty());
        let d = f.details.unwrap();
        assert_eq!(d.description.as_deref(), Some("Short text."));
        assert_eq!(d.genres, vec!["Racing & flying"]);
        assert_eq!(d.release_date.as_deref(), Some("2021-11-09"));
        assert!(parse_ms(&json!({"Products":[]})).is_none());
    }

    #[test]
    fn gamesdb_answer() {
        assert_eq!(
            gamesdb_url("gog", "1495134320").as_deref(),
            Some("https://gamesdb.gog.com/platforms/gog/external_releases/1495134320")
        );
        assert_eq!(gamesdb_url("gog", "abc"), None);
        assert_eq!(gamesdb_url("steam", "620"), None);
        assert!(gamesdb_url("epic", "Some App")
            .unwrap()
            .ends_with("Some%20App"));
        let fmt =
            |h: &str| format!("https://images.gog.com/{h}{{formatter}}.{{ext}}?namespace=gamesdb");
        let v = json!({"game":{
            "vertical_cover":{"url_format":fmt("aa")},
            "background":{"url_format":fmt("bb")},
            "logo":{"url_format":fmt("aa")},
            "summary":{"*":"<p>A game.</p>"},
            "genres":[{"name":{"*":"Shooter","en-US":"Shooter"}}],
            "developers":[{"name":"Studio"}],
            "first_release_date":"2020-06-29T00:00:00+0000"}});
        let f = parse_gamesdb(&v).unwrap();
        assert_eq!(
            f.cover,
            vec!["https://images.gog.com/aa.jpg?namespace=gamesdb"]
        );
        assert_eq!(
            f.background,
            vec!["https://images.gog.com/bb.jpg?namespace=gamesdb"]
        );
        assert!(f.logo.is_empty(), "a logo that is the cover is dropped");
        let d = f.details.unwrap();
        assert_eq!(d.description.as_deref(), Some("A game."));
        assert_eq!(d.developer.as_deref(), Some("Studio"));
        assert_eq!(d.genres, vec!["Shooter"]);
        assert_eq!(d.release_date.as_deref(), Some("2020-06-29"));
        assert!(parse_gamesdb(&json!({"error":"x"})).is_none());
    }

    #[test]
    fn sgdb_requests_and_answers() {
        assert_eq!(
            sgdb_art_url(Slot::Cover, SgdbGame::Steam(620)).unwrap(),
            "https://www.steamgriddb.com/api/v2/grids/steam/620?dimensions=600x900&types=static&nsfw=false&humor=false"
        );
        assert!(sgdb_art_url(Slot::Logo, SgdbGame::Id(5))
            .unwrap()
            .contains("/logos/game/5?"));
        let s = json!({"data":[{"id":1,"name":"Portal 2"},{"id":2,"name":"Portal"}]});
        assert_eq!(sgdb_pick(&s, "Portal"), Some(2));
        assert_eq!(sgdb_pick(&s, "Portal 3"), None);
        let imgs = json!({"data":[
            {"url":"https://cdn2.steamgriddb.com/grid/a.png","nsfw":false},
            {"url":"https://cdn2.steamgriddb.com/grid/b.png","nsfw":true},
            {"url":"https://evil.test/c.png"}]});
        assert_eq!(
            sgdb_images(&imgs),
            vec!["https://cdn2.steamgriddb.com/grid/a.png"]
        );
    }
}
