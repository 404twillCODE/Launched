//! Public data types: what the caller passes in and what comes back.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

/// One game the player has, with what the launcher knows about it locally.
/// Nothing here is sent anywhere; only tag names derived from it are.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlayedGame {
    pub title: String,
    /// Steam app id, when the game is a Steam game. Used only to exclude it.
    pub steam_appid: Option<u32>,
    /// Hours played, as tracked by the launcher.
    pub hours: f32,
    pub favourite: bool,
    /// Genre and tag names, most relevant first (Steam tag names work best,
    /// for example "Roguelike", "Deckbuilding", "Metroidvania").
    pub tags: Vec<String>,
}

/// What the player plays. Built by the caller from local data.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TasteProfile {
    pub games: Vec<PlayedGame>,
}

/// Games never to suggest, typically everything the launcher found
/// installed or in a connected library. Games in the profile are always
/// excluded too. Owned games that are not installed cannot be known
/// without the player's store account, so they may still appear.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Exclusions {
    pub steam_appids: Vec<u32>,
    pub titles: Vec<String>,
}

/// Where prices are looked up for. Chosen by the player or taken from app
/// settings; this crate never detects it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Region {
    /// ISO 3166-1 alpha-2 country code, for example "GB".
    pub country: String,
    /// ISO 4217 currency code for that country, for example "GBP" (GOG).
    pub currency: String,
    /// Store page locale, for example "en-US".
    pub locale: String,
}

impl Default for Region {
    fn default() -> Self {
        Region {
            country: "US".into(),
            currency: "USD".into(),
            locale: "en-US".into(),
        }
    }
}

/// Settings for one recommendation run.
#[derive(Debug, Clone)]
pub struct Config {
    /// The feature is off until the player turns it on. While this is
    /// false nothing is fetched and [`crate::DiscoverError::Disabled`] is
    /// returned.
    pub enabled: bool,
    pub region: Region,
    pub use_steam: bool,
    pub use_gog: bool,
    /// Games Epic gives away for free right now. Epic has no public
    /// catalogue source, so this is the only Epic content.
    pub use_epic_free: bool,
    /// Folder for cached responses. `None` keeps nothing on disk.
    pub cache_dir: Option<PathBuf>,
    /// How long catalogue answers are reused before asking again.
    pub max_age: Duration,
    pub max_results: usize,
    /// Leave out adult-only games (the default).
    pub hide_adult: bool,
    /// Separately allows [`crate::lookup_steam_tags`], which sends the app
    /// ids of the player's own Steam games to Steam. Off by default.
    pub allow_tag_lookup: bool,
    /// Fewest user reviews for a Steam game to be suggested.
    pub min_reviews_steam: u32,
    /// Fewest user ratings for a GOG game to be suggested.
    pub min_reviews_gog: u32,
    /// Sent as the User-Agent header. Should name the app, nothing personal.
    pub user_agent: String,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            enabled: false,
            region: Region::default(),
            use_steam: true,
            use_gog: true,
            use_epic_free: true,
            cache_dir: None,
            max_age: Duration::from_secs(24 * 3600),
            max_results: 60,
            hide_adult: true,
            allow_tag_lookup: false,
            min_reviews_steam: 200,
            min_reviews_gog: 20,
            user_agent: "Launched/2 (game launcher)".into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Store {
    Steam,
    Gog,
    Epic,
}

impl Store {
    pub fn name(self) -> &'static str {
        match self {
            Store::Steam => "Steam",
            Store::Gog => "GOG",
            Store::Epic => "Epic Games Store",
        }
    }
}

impl fmt::Display for Store {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// A price in the region's currency. Amounts are in minor units (cents).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Price {
    pub final_minor: u64,
    pub original_minor: u64,
    pub discount_percent: u8,
    /// Currency code when the store says it (GOG, Epic). Steam only sends
    /// formatted text, so this is `None` there.
    pub currency: Option<String>,
    /// Ready to show, as the store formats it ("£4.99", "Free").
    pub final_text: String,
    /// The price before the discount, when there is one.
    pub original_text: Option<String>,
}

impl Price {
    pub fn free() -> Self {
        Price {
            final_minor: 0,
            original_minor: 0,
            discount_percent: 0,
            currency: None,
            final_text: "Free".into(),
            original_text: None,
        }
    }

    pub fn is_free(&self) -> bool {
        self.final_minor == 0
    }

    pub fn on_sale(&self) -> bool {
        self.discount_percent > 0 && self.final_minor < self.original_minor
    }
}

/// Where a suggested game can be bought.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Offer {
    pub store: Store,
    pub price: Price,
    /// Store page link.
    pub url: String,
    /// For Epic's free games: when the free offer ends, "17 Dec".
    pub free_until: Option<String>,
}

/// Why a game is suggested. Never invented: `because_of` is set only when
/// that game really shares at least two specific tags with the suggestion (or, for a
/// game known only by broad genres, two genres that lead the suggestion's own tags).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Reason {
    /// One line, ready to show.
    pub text: String,
    pub because_of: Option<String>,
    pub shared_tags: Vec<String>,
}

/// One "game you might like".
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Suggestion {
    pub title: String,
    /// Landscape cover (about 460x215).
    pub cover_wide: Option<String>,
    /// Portrait cover (about 600x900), when the store has one.
    pub cover_tall: Option<String>,
    pub description: Option<String>,
    pub reason: Reason,
    /// Cheapest first.
    pub offers: Vec<Offer>,
    /// Share of positive user reviews, 0 to 100.
    pub review_percent: Option<u8>,
    pub review_count: u32,
    pub early_access: bool,
    /// Ranking score, for ordering and debugging only.
    pub score: f32,
}

impl Suggestion {
    /// The cheapest offer. Every suggestion has at least one.
    pub fn best_offer(&self) -> &Offer {
        &self.offers[0]
    }
}

/// How one store's data was obtained this run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SourceState {
    /// Fetched now.
    Fresh,
    /// Reused from the cache, within `max_age`.
    Cached,
    /// The store could not be reached; older cached data was used.
    Stale(String),
    /// The store could not be reached and nothing was cached.
    Failed(String),
    /// Turned off in the config.
    Off,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceStatus {
    pub store: Store,
    pub state: SourceState,
}

/// A request made, or answered from the cache, during the run.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RequestRecord {
    pub url: String,
    /// False when the answer came from the cache and nothing was sent.
    pub sent: bool,
    pub ok: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Recommendations {
    pub suggestions: Vec<Suggestion>,
    pub sources: Vec<SourceStatus>,
    /// Every URL involved, for a "what was sent" view.
    pub requests: Vec<RequestRecord>,
    /// Unix time of the oldest store answer used. Prices and sales are as of
    /// this time; show it when it is not recent (for example when offline).
    pub data_as_of: Option<u64>,
}

impl Recommendations {
    /// True when no store could be reached and nothing was cached: the
    /// screen should say it is offline rather than "no suggestions".
    pub fn offline(&self) -> bool {
        let used: Vec<_> = self
            .sources
            .iter()
            .filter(|s| s.state != SourceState::Off)
            .collect();
        !used.is_empty()
            && used
                .iter()
                .all(|s| matches!(s.state, SourceState::Failed(_)))
    }
}

/// A game found in a store catalogue, before ranking.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub store: Store,
    pub store_id: String,
    pub steam_appid: Option<u32>,
    pub title: String,
    /// (tag key, display name, weight 0..=1), most relevant first.
    pub tags: Vec<(String, String, f32)>,
    pub review_percent: Option<f32>,
    pub review_count: u32,
    pub price: Price,
    pub cover_wide: Option<String>,
    pub cover_tall: Option<String>,
    pub description: Option<String>,
    pub url: String,
    pub adult: bool,
    pub early_access: bool,
    pub free_until: Option<String>,
}

/// One host this crate may contact, for the privacy screen.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct HostDisclosure {
    pub host: &'static str,
    pub store: &'static str,
    pub purpose: &'static str,
    pub sent: &'static str,
}
