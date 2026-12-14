//! "Games you might like" for Launched.
//!
//! Suggests games the player does not have, from public store catalogues,
//! ranked on this PC against what the player actually plays.
//!
//! How it keeps the player's data at home:
//! - Off until turned on: with [`Config::enabled`] false nothing is fetched.
//! - No accounts, logins or API keys.
//! - The library never leaves the PC. Stores are asked for popular games
//!   with a few tags (for example "Roguelike" + "Deckbuilding"); ranking,
//!   exclusion of owned games and the reasons are all worked out locally.
//! - Only the hosts in [`http::ALLOWED_HOSTS`] are contacted, at most once
//!   a second each, and answers are cached for [`Config::max_age`].
//! - Offline, cached answers are reused; with nothing cached the result
//!   says so ([`Recommendations::offline`]) instead of failing.
//!
//! [`privacy_disclosure`] lists every host and what is sent to it.

pub mod epic;
pub mod gog;
pub mod http;
pub mod model;
pub mod rank;
pub mod steam;
pub mod text;

pub use http::{FetchError, HttpTransport, Transport};
pub use model::*;
pub use rank::{rank, RankOptions, Taste};

use http::{Fetcher, Freshness};
use std::fmt;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Steam queries per run (tag pairs from the most played games).
const STEAM_QUERIES: usize = 8;
/// GOG queries per run (one tag each).
const GOG_QUERIES: usize = 5;
/// Epic free games looked up on Steam per run.
const EPIC_LOOKUPS: usize = 4;
/// Tag lists change rarely.
const TAG_LIST_AGE: Duration = Duration::from_secs(30 * 24 * 3600);
/// Free games change weekly, so check the feed more often.
const EPIC_FEED_AGE: Duration = Duration::from_secs(6 * 3600);

#[derive(Debug, Clone, PartialEq)]
pub enum DiscoverError {
    /// The player has not turned the feature on. Nothing was sent.
    Disabled,
    /// No played game has any tags, so there is nothing to match against.
    /// Nothing was sent.
    NoTasteData,
}

impl fmt::Display for DiscoverError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DiscoverError::Disabled => f.write_str("game suggestions are turned off"),
            DiscoverError::NoTasteData => f.write_str("not enough play data yet to suggest games"),
        }
    }
}

impl std::error::Error for DiscoverError {}

/// Every host this crate may contact and what it sends there.
pub fn privacy_disclosure() -> &'static [HostDisclosure] {
    &[
        HostDisclosure {
            host: "store.steampowered.com",
            store: "Steam",
            purpose: "Steam's public list of tag names (fetched at most monthly)",
            sent: "Nothing beyond the request itself",
        },
        HostDisclosure {
            host: "api.steampowered.com",
            store: "Steam",
            purpose: "Popular Steam games with given tags; tags for Epic's free games",
            sent: "Up to 8 pairs of tag ids from your most played genres, your country code, \
                   and the titles of Epic's current free games",
        },
        HostDisclosure {
            host: "api.steampowered.com",
            store: "Steam",
            purpose: "Only if you also allow tag lookup: Steam's tags for your own Steam games",
            sent: "The Steam app ids of up to 30 of your most played Steam games",
        },
        HostDisclosure {
            host: "catalog.gog.com",
            store: "GOG",
            purpose: "GOG's tag list and best-selling GOG games with a tag",
            sent: "Up to 5 tag names from your most played genres, your country, \
                   currency and locale",
        },
        HostDisclosure {
            host: "store-site-backend-static.ak.epicgames.com",
            store: "Epic Games Store",
            purpose: "Games Epic is giving away free right now",
            sent: "Your locale and country code",
        },
        HostDisclosure {
            host: "shared.fastly.steamstatic.com, images.gog-statics.com, cdn1.epicgames.com",
            store: "Steam, GOG, Epic",
            purpose: "Cover images, loaded by the app when suggestions are shown",
            sent: "Which cover is wanted, so these hosts can tell which games were suggested",
        },
        HostDisclosure {
            host: "All of the above",
            store: "",
            purpose: "Every request",
            sent: "Your IP address and the app's User-Agent (\"Launched/2 (game launcher)\"); \
                   no cookies, accounts or identifiers",
        },
    ]
}

/// Fetches and ranks suggestions over HTTPS. Blocks; run it off the UI
/// thread. Returns [`DiscoverError::Disabled`] before anything else when
/// the feature is off.
pub fn recommend(
    config: &Config,
    profile: &TasteProfile,
    exclusions: &Exclusions,
) -> Result<Recommendations, DiscoverError> {
    if !config.enabled {
        return Err(DiscoverError::Disabled);
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let transport = HttpTransport::new(&config.user_agent);
    recommend_with(&transport, config, profile, exclusions, now)
}

/// [`recommend`] with a chosen transport and clock, for tests and for
/// callers that bring their own HTTP stack.
pub fn recommend_with(
    transport: &dyn Transport,
    config: &Config,
    profile: &TasteProfile,
    exclusions: &Exclusions,
    now_unix: u64,
) -> Result<Recommendations, DiscoverError> {
    if !config.enabled {
        return Err(DiscoverError::Disabled);
    }
    let taste = Taste::from_profile(profile);
    if taste.is_empty() {
        return Err(DiscoverError::NoTasteData);
    }
    let fetcher = Fetcher::new(transport, config.cache_dir.clone(), now_unix);

    // Steam's tag list is needed by both Steam and the Epic lookups.
    let mut tag_state = SourceTracker::default();
    let steam_tags = if config.use_steam || config.use_epic_free {
        tag_state
            .track(fetcher.get(steam::TAGS_URL, TAG_LIST_AGE))
            .and_then(|body| steam::TagCatalog::parse(&body))
    } else {
        None
    };

    let (steam, gog, epic) = std::thread::scope(|s| {
        let steam = s.spawn(|| {
            if !config.use_steam {
                return (Vec::new(), SourceState::Off);
            }
            gather_steam(
                &fetcher,
                config,
                &taste,
                steam_tags.as_ref(),
                tag_state.clone(),
            )
        });
        let gog = s.spawn(|| {
            if !config.use_gog {
                return (Vec::new(), SourceState::Off);
            }
            gather_gog(&fetcher, config, &taste)
        });
        let epic = s.spawn(|| {
            if !config.use_epic_free {
                return (Vec::new(), SourceState::Off);
            }
            gather_epic(
                &fetcher,
                config,
                steam_tags.as_ref(),
                tag_state.clone(),
                now_unix,
            )
        });
        (
            steam
                .join()
                .unwrap_or_else(|_| (Vec::new(), failed("internal error"))),
            gog.join()
                .unwrap_or_else(|_| (Vec::new(), failed("internal error"))),
            epic.join()
                .unwrap_or_else(|_| (Vec::new(), failed("internal error"))),
        )
    });

    let mut candidates = steam.0;
    candidates.extend(gog.0);
    candidates.extend(epic.0);
    let suggestions = rank(profile, candidates, exclusions, &RankOptions::from(config));
    let (requests, data_as_of) = fetcher.finish();

    Ok(Recommendations {
        suggestions,
        sources: vec![
            SourceStatus {
                store: Store::Steam,
                state: steam.1,
            },
            SourceStatus {
                store: Store::Gog,
                state: gog.1,
            },
            SourceStatus {
                store: Store::Epic,
                state: epic.1,
            },
        ],
        requests,
        data_as_of,
    })
}

/// Most played games whose tags [`lookup_steam_tags`] asks for at once.
pub const MAX_TAG_LOOKUP: usize = 30;

/// Steam's tags for the player's own Steam games.
#[derive(Debug, Clone)]
pub struct SteamTags {
    /// App id to tag names, most relevant first.
    pub tags: std::collections::HashMap<u32, Vec<String>>,
    pub state: SourceState,
    pub requests: Vec<RequestRecord>,
}

/// Looks up Steam's tags for the player's own Steam games, for building a
/// [`TasteProfile`] when the launcher has no tags of its own.
///
/// Unlike [`recommend`], this sends app ids of the player's games to Steam
/// (the first [`MAX_TAG_LOOKUP`] given, so pass the most played first). It
/// needs its own consent: it returns [`DiscoverError::Disabled`] without
/// sending anything unless both `enabled` and `allow_tag_lookup` are set.
/// Answers are cached for 30 days.
pub fn lookup_steam_tags(config: &Config, appids: &[u32]) -> Result<SteamTags, DiscoverError> {
    if !config.enabled || !config.allow_tag_lookup {
        return Err(DiscoverError::Disabled);
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let transport = HttpTransport::new(&config.user_agent);
    lookup_steam_tags_with(&transport, config, appids, now)
}

/// [`lookup_steam_tags`] with a chosen transport and clock.
pub fn lookup_steam_tags_with(
    transport: &dyn Transport,
    config: &Config,
    appids: &[u32],
    now_unix: u64,
) -> Result<SteamTags, DiscoverError> {
    if !config.enabled || !config.allow_tag_lookup {
        return Err(DiscoverError::Disabled);
    }
    let mut ids: Vec<u32> = Vec::new();
    for id in appids {
        if !ids.contains(id) {
            ids.push(*id);
        }
        if ids.len() == MAX_TAG_LOOKUP {
            break;
        }
    }
    if ids.is_empty() {
        return Err(DiscoverError::NoTasteData);
    }
    // Sorted so the cache key does not depend on play order.
    ids.sort_unstable();
    let fetcher = Fetcher::new(transport, config.cache_dir.clone(), now_unix);
    let mut state = SourceTracker::default();
    let mut tags = std::collections::HashMap::new();
    let catalog = state
        .track(fetcher.get(steam::TAGS_URL, TAG_LIST_AGE))
        .and_then(|body| steam::TagCatalog::parse(&body));
    if let Some(catalog) = catalog {
        let url = steam::items_url(&ids, &config.region);
        if let Some(body) = state.track(fetcher.get(&url, TAG_LIST_AGE)) {
            tags = steam::parse_tag_names(&body, &catalog);
        }
    }
    Ok(SteamTags {
        tags,
        state: state.state(),
        requests: fetcher.finish().0,
    })
}

fn failed(why: &str) -> SourceState {
    SourceState::Failed(why.to_string())
}

/// Sums up how a store's requests went.
#[derive(Debug, Clone, Default)]
struct SourceTracker {
    ok: usize,
    fresh: bool,
    stale: Option<String>,
    error: Option<String>,
}

impl SourceTracker {
    fn track(&mut self, result: Result<(String, Freshness), FetchError>) -> Option<String> {
        match result {
            Ok((body, freshness)) => {
                self.ok += 1;
                match freshness {
                    Freshness::Fresh => self.fresh = true,
                    Freshness::Cached => {}
                    Freshness::Stale(why) => self.stale = Some(why),
                }
                Some(body)
            }
            Err(e) => {
                self.error = Some(e.to_string());
                None
            }
        }
    }

    fn state(&self) -> SourceState {
        if self.ok == 0 {
            return SourceState::Failed(self.error.clone().unwrap_or_else(|| "no data".into()));
        }
        if let Some(why) = self.stale.clone().or_else(|| self.error.clone()) {
            return SourceState::Stale(why);
        }
        if self.fresh {
            SourceState::Fresh
        } else {
            SourceState::Cached
        }
    }
}

fn gather_steam(
    fetcher: &Fetcher<'_>,
    config: &Config,
    taste: &Taste,
    tags: Option<&steam::TagCatalog>,
    mut state: SourceTracker,
) -> (Vec<Candidate>, SourceState) {
    let Some(tags) = tags else {
        return (Vec::new(), state.state());
    };
    let mut out: Vec<Candidate> = Vec::new();
    for pair in taste.tag_pairs(STEAM_QUERIES, |k| tags.id(k).is_some()) {
        let ids: Vec<u32> = pair.iter().filter_map(|k| tags.id(k)).collect();
        let url = steam::query_url(&ids, &config.region);
        if let Some(body) = state.track(fetcher.get(&url, config.max_age)) {
            for c in steam::parse_items(&body, tags) {
                if !out.iter().any(|o| o.store_id == c.store_id) {
                    out.push(c);
                }
            }
        }
    }
    (out, state.state())
}

fn gather_gog(
    fetcher: &Fetcher<'_>,
    config: &Config,
    taste: &Taste,
) -> (Vec<Candidate>, SourceState) {
    let mut state = SourceTracker::default();
    let list = state.track(fetcher.get(&gog::tag_list_url(&config.region), TAG_LIST_AGE));
    let Some(slugs) = list.as_deref().and_then(gog::TagSlugs::parse) else {
        return (Vec::new(), state.state());
    };
    let mut out: Vec<Candidate> = Vec::new();
    for key in taste.top_tags(GOG_QUERIES, |k| slugs.slug(k).is_some()) {
        let Some(slug) = slugs.slug(&key) else {
            continue;
        };
        let url = gog::query_url(slug, &config.region);
        if let Some(body) = state.track(fetcher.get(&url, config.max_age)) {
            for c in gog::parse_items(&body) {
                if !out.iter().any(|o| o.store_id == c.store_id) {
                    out.push(c);
                }
            }
        }
    }
    (out, state.state())
}

fn gather_epic(
    fetcher: &Fetcher<'_>,
    config: &Config,
    steam_tags: Option<&steam::TagCatalog>,
    mut state: SourceTracker,
    now_unix: u64,
) -> (Vec<Candidate>, SourceState) {
    let Some(tags) = steam_tags else {
        return (Vec::new(), state.state());
    };
    let Some(feed) = state.track(fetcher.get(&epic::feed_url(&config.region), EPIC_FEED_AGE))
    else {
        return (Vec::new(), state.state());
    };
    let now_iso = text::iso_utc(now_unix);
    let mut out = Vec::new();
    for free in epic::parse_free(&feed, &config.region, &now_iso)
        .into_iter()
        .take(EPIC_LOOKUPS)
    {
        let url = steam::suggest_url(&text::base_title(&free.title), &config.region);
        let Some(body) = state.track(fetcher.get(&url, config.max_age)) else {
            continue;
        };
        let key = text::title_key(&free.title);
        let Some(on_steam) = steam::parse_items(&body, tags)
            .into_iter()
            .find(|c| text::title_key(&c.title) == key)
        else {
            continue;
        };
        out.push(Candidate {
            store: Store::Epic,
            store_id: free.url.clone(),
            steam_appid: on_steam.steam_appid,
            title: free.title,
            tags: on_steam.tags,
            review_percent: on_steam.review_percent,
            review_count: on_steam.review_count,
            price: free.price,
            cover_wide: free.cover_wide.or(on_steam.cover_wide),
            cover_tall: free.cover_tall.or(on_steam.cover_tall),
            description: on_steam.description,
            url: free.url,
            adult: on_steam.adult,
            early_access: on_steam.early_access,
            free_until: Some(free.ends),
        });
    }
    (out, state.state())
}
