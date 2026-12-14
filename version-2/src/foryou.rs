//! "Games you might like": off until the user turns it on.

use crate::{now, settings_of, Shared};
use serde::Serialize;
use std::sync::atomic::Ordering;

#[derive(Serialize)]
pub struct Disclosure {
    host: &'static str,
    store: &'static str,
    purpose: &'static str,
    sent: &'static str,
}

#[derive(Serialize)]
pub struct ForYou {
    on: bool,
    tag_lookup: bool,
    disclosure: Vec<Disclosure>,
    /// Where prices are for, from Windows' region setting.
    region: String,
    recs: Option<discover::Recommendations>,
    /// When the suggestions were worked out.
    at: Option<i64>,
    /// Why there is nothing to show, in plain words.
    note: Option<String>,
    /// A way to get closer suggestions, when there is one.
    hint: Option<String>,
    /// The stored suggestions were worked out differently or with other choices, so they
    /// should be worked out again.
    stale: bool,
}

/// Bumped when suggestions are worked out differently, so ones stored by an older
/// version are replaced on the next visit instead of waiting out the day.
const FORMAT: i64 = 2;

fn flags(prefs: &serde_json::Value) -> (bool, bool) {
    let on = prefs
        .get("recs_on")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let tags = prefs
        .get("recs_tags")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    (on, on && tags)
}

/// Country, currency and store locale from Windows' own region setting.
pub fn region() -> discover::Region {
    let locale = crate::user::locale().unwrap_or_default();
    let country = locale
        .rsplit('-')
        .next()
        .filter(|c| c.len() == 2 && c.chars().all(|c| c.is_ascii_alphabetic()))
        .map(|c| c.to_ascii_uppercase());
    let Some(country) = country else {
        return discover::Region::default();
    };
    const EURO: &[&str] = &[
        "AT", "BE", "CY", "DE", "EE", "ES", "FI", "FR", "GR", "HR", "IE", "IT", "LT", "LU", "LV",
        "MT", "NL", "PT", "SI", "SK",
    ];
    let currency = match country.as_str() {
        c if EURO.contains(&c) => "EUR",
        "GB" => "GBP",
        "US" => "USD",
        "CA" => "CAD",
        "AU" => "AUD",
        "NZ" => "NZD",
        "JP" => "JPY",
        "CH" => "CHF",
        "SE" => "SEK",
        "NO" => "NOK",
        "DK" => "DKK",
        "PL" => "PLN",
        "BR" => "BRL",
        "MX" => "MXN",
        "IN" => "INR",
        "KR" => "KRW",
        "CN" => "CNY",
        "TR" => "TRY",
        "ZA" => "ZAR",
        _ => "USD",
    };
    discover::Region {
        country,
        currency: currency.into(),
        locale: if locale.contains('-') {
            locale
        } else {
            "en-US".into()
        },
    }
}

fn config(shared: &Shared, on: bool, tags: bool) -> discover::Config {
    discover::Config {
        enabled: on,
        allow_tag_lookup: tags,
        region: region(),
        cache_dir: Some(shared.paths.root.join("cache").join("discover")),
        ..Default::default()
    }
}

/// The page's state. With `refresh`, suggestions older than a day are worked out again
/// (this is the only place anything is sent, and only when the user turned it on).
pub fn for_you(shared: &Shared, refresh: bool) -> Result<ForYou, String> {
    let (prefs, stored) = {
        let store = shared.store()?;
        (settings_of(&store), store.meta("for_you").ok().flatten())
    };
    let (on, tag_lookup) = flags(&prefs);
    let stored = stored.and_then(|s| Stored::read(&s, tag_lookup));
    let r = region();
    let mut view = ForYou {
        on,
        tag_lookup,
        disclosure: discover::privacy_disclosure()
            .iter()
            .map(|d| Disclosure {
                host: d.host,
                store: d.store,
                purpose: d.purpose,
                sent: d.sent,
            })
            .collect(),
        region: format!("{} ({})", r.country, r.currency),
        recs: None,
        at: None,
        note: None,
        hint: None,
        stale: false,
    };
    if !on {
        return Ok(view);
    }
    let due = stored
        .as_ref()
        .is_none_or(|s| !s.current || now() - s.at >= 86_400);
    if refresh && due && !shared.foryou_busy.swap(true, Ordering::SeqCst) {
        let result = work_out(shared, tag_lookup);
        shared.foryou_busy.store(false, Ordering::SeqCst);
        match result {
            Ok((recs, hint)) => {
                let at = now();
                if let Ok(store) = shared.store() {
                    let _ = store.set_meta(
                        "for_you",
                        &serde_json::json!({
                            "at": at,
                            "v": FORMAT,
                            "tags": tag_lookup,
                            "hint": hint,
                            "recs": recs,
                        })
                        .to_string(),
                    );
                }
                view.at = Some(at);
                view.recs = Some(recs);
                view.hint = hint;
                return Ok(view);
            }
            Err(e) => view.note = Some(e),
        }
    }
    if let Some(s) = stored {
        view.stale = !s.current;
        view.at = Some(s.at);
        view.recs = Some(s.recs);
        view.hint = s.hint;
    }
    Ok(view)
}

struct Stored {
    at: i64,
    recs: discover::Recommendations,
    /// Worked out by this version, with the tag lookup choice that stands now.
    current: bool,
    hint: Option<String>,
}

impl Stored {
    fn read(text: &str, tag_lookup: bool) -> Option<Stored> {
        let v = serde_json::from_str::<serde_json::Value>(text).ok()?;
        Some(Stored {
            at: v.get("at")?.as_i64()?,
            recs: serde_json::from_value(v.get("recs")?.clone()).ok()?,
            current: v.get("v").and_then(|f| f.as_i64()) == Some(FORMAT)
                && v.get("tags").and_then(|t| t.as_bool()) == Some(tag_lookup),
            hint: v.get("hint").and_then(|h| h.as_str()).map(str::to_string),
        })
    }
}

/// Of the 20 most played games, how many are known by at least two tags that say what
/// kind of game they are, and how many were looked at.
fn well_described(profile: &discover::TasteProfile) -> (usize, usize) {
    let top = &profile.games[..profile.games.len().min(20)];
    let n = top
        .iter()
        .filter(|g| {
            g.tags
                .iter()
                .filter(|t| !discover::text::is_generic(&discover::text::tag_key(t)))
                .count()
                >= 2
        })
        .count();
    (n, top.len())
}

/// Works out suggestions, and a hint when the library says too little about the games.
fn work_out(
    shared: &Shared,
    tag_lookup: bool,
) -> Result<(discover::Recommendations, Option<String>), String> {
    let (games, steam_ids, original_titles) = {
        let store = shared.store()?;
        // a game the user renamed is still known to the stores by its own name
        let originals: Vec<String> = store
            .conn
            .prepare("SELECT title FROM games WHERE removed=0 AND user_title IS NOT NULL")
            .and_then(|mut st| {
                st.query_map([], |r| r.get::<_, String>(0))?
                    .collect::<rusqlite::Result<_>>()
            })
            .map_err(|e| e.to_string())?;
        let mut rows = store.games(false).map_err(|e| e.to_string())?;
        rows.extend(store.games(true).map_err(|e| e.to_string())?);
        let ids: Vec<(i64, Option<u32>)> = store
            .installs()
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|i| (i.game_id, i.game.steam_id()))
            .collect();
        (rows, ids, originals)
    };
    let appid = |id: i64| {
        steam_ids
            .iter()
            .find(|(g, a)| *g == id && a.is_some())
            .and_then(|(_, a)| *a)
    };
    let config = config(shared, true, tag_lookup);
    let mut played: Vec<&crate::store::GameRow> = games.iter().filter(|g| g.secs > 0).collect();
    played.sort_by_key(|g| std::cmp::Reverse(g.secs));
    let looked_up = if tag_lookup {
        let ids: Vec<u32> = played
            .iter()
            .filter_map(|g| appid(g.id))
            .take(discover::MAX_TAG_LOOKUP)
            .collect();
        discover::lookup_steam_tags(&config, &ids)
            .ok()
            .map(|t| t.tags)
    } else {
        None
    };
    let profile = discover::TasteProfile {
        games: played
            .iter()
            .map(|g| {
                // Steam's own tags first: they are ordered by relevance and say far more
                // than the few broad genres kept by Launched 1
                let mut tags: Vec<String> = appid(g.id)
                    .and_then(|a| looked_up.as_ref()?.get(&a))
                    .cloned()
                    .unwrap_or_default();
                for genre in g.genres.split(['|', ',']).map(str::trim) {
                    if !genre.is_empty() && !tags.iter().any(|t| t == genre) {
                        tags.push(genre.to_string());
                    }
                }
                discover::PlayedGame {
                    title: g.title.clone(),
                    steam_appid: appid(g.id),
                    hours: g.secs as f32 / 3600.0,
                    favourite: g.fav,
                    tags,
                }
            })
            .collect(),
    };
    let exclusions = discover::Exclusions {
        steam_appids: steam_ids.iter().filter_map(|(_, a)| *a).collect(),
        titles: games
            .iter()
            .map(|g| g.title.clone())
            .chain(original_titles)
            .collect(),
    };
    // most played games known only by a genre or two: say how to do better
    let (described, looked_at) = well_described(&profile);
    let hint = (!tag_lookup && described * 2 < looked_at).then(|| {
        "Most of your games are known here only by a broad genre, so suggestions stay close to those. Ask Steam for tags below for closer matches.".to_string()
    });
    let recs = discover::recommend(&config, &profile, &exclusions).map_err(|e| match e {
        discover::DiscoverError::NoTasteData => {
            "Not enough to go on yet: none of your played games has genres. Turning on tag lookup lets Launched ask Steam for your Steam games' tags.".into()
        }
        other => other.to_string(),
    })?;
    Ok((recs, hint))
}

/// Opens a suggestion's store page in the browser; only pages from the stored suggestions.
#[cfg(windows)]
pub fn open_offer(shared: &Shared, url: &str) -> Result<(), String> {
    let stored = shared
        .store()?
        .meta("for_you")
        .ok()
        .flatten()
        .unwrap_or_default();
    let known = serde_json::from_str::<serde_json::Value>(&stored)
        .ok()
        .and_then(|v| {
            serde_json::from_value::<discover::Recommendations>(v.get("recs")?.clone()).ok()
        })
        .is_some_and(|r| {
            r.suggestions
                .iter()
                .any(|s| s.offers.iter().any(|o| o.url == url))
        });
    if !known {
        return Err("That page is not one of your suggestions.".into());
    }
    crate::launch::open_store_page(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RECS: &str = r#"{"suggestions":[],"sources":[],"requests":[],"data_as_of":null}"#;

    #[test]
    fn suggestions_stored_by_an_older_version_are_worked_out_again() {
        // as stored before this version: no format, no tag lookup choice
        let old = format!(r#"{{"at":100,"recs":{RECS}}}"#);
        let s = Stored::read(&old, false).unwrap();
        assert_eq!(s.at, 100);
        assert!(!s.current);

        let now = format!(r#"{{"at":100,"v":{FORMAT},"tags":false,"hint":"h","recs":{RECS}}}"#);
        let s = Stored::read(&now, false).unwrap();
        assert!(s.current);
        assert_eq!(s.hint.as_deref(), Some("h"));
        // switching tag lookup on asks for new suggestions straight away
        assert!(!Stored::read(&now, true).unwrap().current);

        assert!(Stored::read("not json", false).is_none());
    }

    #[test]
    fn hint_counts_only_games_with_telling_tags() {
        let game = |tags: &[&str]| discover::PlayedGame {
            tags: tags.iter().map(|t| t.to_string()).collect(),
            ..Default::default()
        };
        let profile = discover::TasteProfile {
            games: vec![
                game(&["Action", "Adventure"]),
                game(&["Indie", "Casual", "Strategy"]),
                game(&["Roguelike", "Deckbuilding", "Indie"]),
            ],
        };
        assert_eq!(well_described(&profile), (1, 3));
    }
}
