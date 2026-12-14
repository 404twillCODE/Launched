//! Local ranking: the taste profile, which tags to ask stores about, and
//! scoring, merging and explaining candidates. No network here.

use crate::model::{Candidate, Config, Exclusions, Offer, Reason, Store, Suggestion, TasteProfile};
use crate::text::{is_broad_genre, is_generic, short_date, tag_factor, tag_key, title_key};
use std::collections::{HashMap, HashSet};

/// Tags per played game that count, most relevant first.
const TAGS_PER_GAME: usize = 15;
/// Specific tags a played game must share with a suggestion to be named
/// as the reason for it.
const MIN_SHARED: usize = 2;
/// Suggestions per played game in each round of the list: the best three for every
/// played game come before the fourth for any of them.
const PER_ANCHOR: usize = 3;
/// A broad genre counts as shared only when it is among this many of the suggestion's
/// leading tags, so "Action" on a puzzle game with a little action does not count.
const BROAD_LEAD: usize = 6;
/// Weakest tag match that can be suggested at all.
const MIN_SIMILARITY: f32 = 0.15;
/// Reviews a game is assumed to have at the prior, when shrinking ratings.
const PRIOR_REVIEWS: f32 = 50.0;
const PRIOR_SHARE: f32 = 0.7;

#[derive(Debug, Clone)]
struct Seed {
    title: String,
    favourite: bool,
    weight: f32,
    /// Known only by broad genres (fewer than two specific tags), as Launched 1 often
    /// kept games: its broad genres are then used for searching and explaining.
    coarse: bool,
    /// (tag key, weight), most relevant first.
    tags: Vec<(String, f32)>,
}

impl Seed {
    /// Whether a tag of this game says enough about it to search for or to name as a reason.
    fn counts(&self, key: &str) -> bool {
        !is_generic(key) || (self.coarse && is_broad_genre(key))
    }
}

/// The player's taste as weighted tags, built only from local data.
#[derive(Debug, Clone, Default)]
pub struct Taste {
    tags: HashMap<String, f32>,
    norm: f32,
    seeds: Vec<Seed>,
}

impl Taste {
    pub fn from_profile(profile: &TasteProfile) -> Taste {
        let mut taste = Taste::default();
        for game in &profile.games {
            let hours = if game.hours.is_finite() {
                game.hours.clamp(0.0, 5000.0)
            } else {
                0.0
            };
            let mut weight = (1.0 + hours).ln() + if game.favourite { 1.5 } else { 0.0 };
            // Installed but never played: a faint hint, not a signal.
            weight = weight.max(0.2);
            let mut tags: Vec<(String, f32)> = Vec::new();
            for name in &game.tags {
                let key = tag_key(name);
                if key.is_empty() || tags.iter().any(|(k, _)| *k == key) {
                    continue;
                }
                let w = tag_factor(&key) / (1.0 + 0.25 * tags.len() as f32);
                tags.push((key, w));
                if tags.len() == TAGS_PER_GAME {
                    break;
                }
            }
            if tags.is_empty() {
                continue;
            }
            for (key, w) in &tags {
                *taste.tags.entry(key.clone()).or_default() += weight * w;
            }
            let specific = tags.iter().filter(|(k, _)| !is_generic(k)).count();
            taste.seeds.push(Seed {
                coarse: specific < MIN_SHARED,
                title: game.title.clone(),
                favourite: game.favourite,
                weight,
                tags,
            });
        }
        taste.norm = taste.tags.values().map(|w| w * w).sum::<f32>().sqrt();
        taste
            .seeds
            .sort_by(|a, b| b.weight.total_cmp(&a.weight).then(a.title.cmp(&b.title)));
        taste
    }

    pub fn is_empty(&self) -> bool {
        self.seeds.is_empty()
    }

    /// The most weighted specific tags that `known` accepts.
    pub fn top_tags(&self, n: usize, known: impl Fn(&str) -> bool) -> Vec<String> {
        let mut all: Vec<(&String, &f32)> = self
            .tags
            .iter()
            .filter(|(k, _)| !is_generic(k) && known(k))
            .collect();
        all.sort_by(|a, b| b.1.total_cmp(a.1).then(a.0.cmp(b.0)));
        all.into_iter().take(n).map(|(k, _)| k.clone()).collect()
    }

    /// Tag pairs to search for: the two leading specific tags of each of
    /// the most played games, without repeats. Pairs keep results close to
    /// what the player actually plays instead of a whole broad genre.
    pub fn tag_pairs(&self, n: usize, known: impl Fn(&str) -> bool) -> Vec<Vec<String>> {
        let mut out: Vec<Vec<String>> = Vec::new();
        for seed in &self.seeds {
            let pair: Vec<String> = seed
                .tags
                .iter()
                .map(|(k, _)| k)
                .filter(|k| seed.counts(k) && known(k))
                .take(2)
                .cloned()
                .collect();
            if pair.is_empty() {
                continue;
            }
            let mut sorted = pair.clone();
            sorted.sort();
            if out.iter().any(|p| {
                let mut q = p.clone();
                q.sort();
                q == sorted
            }) {
                continue;
            }
            out.push(pair);
            if out.len() == n {
                break;
            }
        }
        out
    }
}

/// Settings that affect ranking.
#[derive(Debug, Clone)]
pub struct RankOptions {
    pub max_results: usize,
    pub hide_adult: bool,
    pub min_reviews_steam: u32,
    pub min_reviews_gog: u32,
}

impl From<&Config> for RankOptions {
    fn from(c: &Config) -> Self {
        RankOptions {
            max_results: c.max_results,
            hide_adult: c.hide_adult,
            min_reviews_steam: c.min_reviews_steam,
            min_reviews_gog: c.min_reviews_gog,
        }
    }
}

impl Default for RankOptions {
    fn default() -> Self {
        RankOptions::from(&Config::default())
    }
}

/// The same game from one or more stores.
struct Group {
    main: Candidate,
    offers: Vec<Offer>,
    appids: Vec<u32>,
}

fn offer_of(c: &Candidate) -> Offer {
    Offer {
        store: c.store,
        price: c.price.clone(),
        url: c.url.clone(),
        free_until: c.free_until.as_deref().map(short_date),
    }
}

/// Ranks candidates against the taste profile. Drops games the player has
/// (from `profile` and `exclusions`), adult-only games when asked, games
/// with too few reviews, and anything that cannot be honestly explained.
pub fn rank(
    profile: &TasteProfile,
    candidates: Vec<Candidate>,
    exclusions: &Exclusions,
    options: &RankOptions,
) -> Vec<Suggestion> {
    let taste = Taste::from_profile(profile);
    if taste.is_empty() {
        return Vec::new();
    }

    let mut owned_ids: HashSet<u32> = exclusions.steam_appids.iter().copied().collect();
    let mut owned_titles: HashSet<String> =
        exclusions.titles.iter().map(|t| title_key(t)).collect();
    for g in &profile.games {
        owned_ids.extend(g.steam_appid);
        owned_titles.insert(title_key(&g.title));
    }

    // Merge by title; the richest record (Steam, then GOG, then Epic) leads.
    let mut sorted = candidates;
    sorted.sort_by_key(|c| c.store);
    let mut groups: Vec<Group> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for c in sorted {
        let key = title_key(&c.title);
        if key.is_empty() {
            continue;
        }
        match index.get(&key) {
            Some(&i) => {
                let g = &mut groups[i];
                g.appids.extend(c.steam_appid);
                if !g.offers.iter().any(|o| o.store == c.store) {
                    g.offers.push(offer_of(&c));
                }
                g.main.adult |= c.adult;
                if g.main.cover_tall.is_none() {
                    g.main.cover_tall = c.cover_tall.clone();
                }
            }
            None => {
                index.insert(key, groups.len());
                groups.push(Group {
                    offers: vec![offer_of(&c)],
                    appids: c.steam_appid.into_iter().collect(),
                    main: c,
                });
            }
        }
    }

    let mut scored: Vec<(Suggestion, Option<String>)> = Vec::new();
    for mut g in groups {
        let c = &g.main;
        if options.hide_adult && c.adult {
            continue;
        }
        if g.appids.iter().any(|id| owned_ids.contains(id))
            || owned_titles.contains(&title_key(&c.title))
        {
            continue;
        }
        let min_reviews = match c.store {
            Store::Steam => options.min_reviews_steam,
            Store::Gog | Store::Epic => options.min_reviews_gog,
        };
        if c.review_count < min_reviews {
            continue;
        }

        let similarity = similarity(&taste, c);
        if similarity < MIN_SIMILARITY {
            continue;
        }
        // GOG tags carry no weights, so naming a single game as the reason
        // needs more shared tags there.
        let min_shared = if c.store == Store::Gog {
            MIN_SHARED + 1
        } else {
            MIN_SHARED
        };
        let Some(reason) = explain(&taste, c, min_shared) else {
            continue;
        };

        let share = c.review_percent.map(|p| (p / 100.0).clamp(0.0, 1.0));
        let quality = match share {
            Some(p) => {
                let n = c.review_count as f32;
                (p * n + PRIOR_SHARE * PRIOR_REVIEWS) / (n + PRIOR_REVIEWS)
            }
            None => 0.6,
        };
        let score = similarity * quality * quality;

        g.offers.sort_by(|a, b| {
            a.price
                .final_minor
                .cmp(&b.price.final_minor)
                .then(a.store.cmp(&b.store))
        });
        let anchor = reason.because_of.clone();
        scored.push((
            Suggestion {
                title: c.title.clone(),
                cover_wide: c.cover_wide.clone(),
                cover_tall: c.cover_tall.clone(),
                description: c.description.clone(),
                reason,
                offers: g.offers,
                review_percent: c.review_percent.map(|p| p.round().clamp(0.0, 100.0) as u8),
                review_count: c.review_count,
                early_access: c.early_access,
                score,
            },
            anchor,
        ));
    }

    scored.sort_by(|a, b| {
        b.0.score
            .total_cmp(&a.0.score)
            .then(a.0.title.cmp(&b.0.title))
    });
    // Spread the list over the games that explain it: the best few for every played game
    // come first, then the next few, and so on. One favourite never fills the whole page.
    let mut per_anchor: HashMap<String, usize> = HashMap::new();
    let mut tiered: Vec<(usize, Suggestion)> = Vec::new();
    for (s, anchor) in scored {
        let n = per_anchor.entry(anchor.unwrap_or_default()).or_default();
        tiered.push((*n / PER_ANCHOR, s));
        *n += 1;
    }
    // stable, so within a tier the order stays by score
    tiered.sort_by_key(|(tier, _)| *tier);
    tiered
        .into_iter()
        .map(|(_, s)| s)
        .take(options.max_results)
        .collect()
}

/// Cosine similarity between the taste and a candidate's tags.
fn similarity(taste: &Taste, c: &Candidate) -> f32 {
    let mut dot = 0.0;
    let mut norm = 0.0;
    for (key, _, w) in &c.tags {
        norm += w * w;
        if let Some(t) = taste.tags.get(key) {
            dot += t * w;
        }
    }
    if dot <= 0.0 || norm <= 0.0 || taste.norm <= 0.0 {
        return 0.0;
    }
    dot / (norm.sqrt() * taste.norm)
}

/// Finds the played game that best explains a candidate. Returns `None`
/// when nothing explains it well enough to say so.
fn explain(taste: &Taste, c: &Candidate, min_shared: usize) -> Option<Reason> {
    /// (weight, tag display name)
    type Shared<'a> = Vec<(f32, &'a str)>;
    let mut best: Option<(f32, &Seed, Shared)> = None;
    for seed in &taste.seeds {
        let mut shared: Shared = Vec::new();
        for (key, sw) in &seed.tags {
            if !seed.counts(key) {
                continue;
            }
            let Some(at) = c.tags.iter().position(|(k, _, _)| k == key) else {
                continue;
            };
            if is_generic(key) && at >= BROAD_LEAD {
                continue;
            }
            let (_, name, cw) = &c.tags[at];
            // broad genres carry the low weight of generic tags; count them fully here
            let w = if is_generic(key) { 1.0 } else { *cw };
            shared.push((sw * w, name.as_str()));
        }
        if shared.len() < min_shared {
            continue;
        }
        let overlap: f32 = shared.iter().map(|(w, _)| w).sum::<f32>() * seed.weight.sqrt();
        if best.as_ref().is_none_or(|(b, _, _)| overlap > *b) {
            best = Some((overlap, seed, shared));
        }
    }

    if let Some((_, seed, mut shared)) = best {
        shared.sort_by(|a, b| b.0.total_cmp(&a.0));
        let tags: Vec<String> = shared.iter().take(3).map(|(_, n)| n.to_string()).collect();
        let lead = if seed.favourite {
            format!("Because {} is one of your favourites", seed.title)
        } else {
            format!("Because you play {}", seed.title)
        };
        return Some(Reason {
            text: format!("{lead} · {}", tags.join(", ")),
            because_of: Some(seed.title.clone()),
            shared_tags: tags,
        });
    }

    // No single game explains it: fall back to the player's leading tags,
    // and only when it has at least two of them.
    let top = taste.top_tags(8, |_| true);
    let tags: Vec<String> = c
        .tags
        .iter()
        .filter(|(k, _, _)| top.contains(k))
        .take(3)
        .map(|(_, n, _)| n.clone())
        .collect();
    (tags.len() >= MIN_SHARED).then(|| Reason {
        text: format!("Matches what you play most · {}", tags.join(", ")),
        because_of: None,
        shared_tags: tags,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{PlayedGame, Price};

    fn profile() -> TasteProfile {
        TasteProfile {
            games: vec![PlayedGame {
                title: "Made-Up Dungeon".into(),
                steam_appid: Some(1),
                hours: 50.0,
                favourite: false,
                tags: vec![
                    "Roguelike".into(),
                    "Deckbuilding".into(),
                    "Turn-Based".into(),
                    "Indie".into(),
                ],
            }],
        }
    }

    fn cand(store: Store, title: &str, appid: Option<u32>, tags: &[&str], cents: u64) -> Candidate {
        Candidate {
            store,
            store_id: title.into(),
            steam_appid: appid,
            title: title.into(),
            tags: tags
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    let key = tag_key(t);
                    let w = tag_factor(&key) / (1.0 + 0.2 * i as f32);
                    (key, t.to_string(), w)
                })
                .collect(),
            review_percent: Some(90.0),
            review_count: 5000,
            price: Price {
                final_minor: cents,
                original_minor: cents,
                discount_percent: 0,
                currency: None,
                final_text: format!("{cents}"),
                original_text: None,
            },
            cover_wide: Some("https://example.invalid/c.jpg".into()),
            cover_tall: None,
            description: None,
            url: format!("https://store/{title}"),
            adult: false,
            early_access: false,
            free_until: None,
        }
    }

    const FIT: &[&str] = &["Roguelike", "Deckbuilding", "Card Game", "Indie"];

    #[test]
    fn explains_with_the_played_game_and_shared_tags() {
        let out = rank(
            &profile(),
            vec![cand(Store::Steam, "Card Crawl", Some(10), FIT, 999)],
            &Exclusions::default(),
            &RankOptions::default(),
        );
        assert_eq!(out.len(), 1);
        let r = &out[0].reason;
        assert_eq!(r.because_of.as_deref(), Some("Made-Up Dungeon"));
        assert_eq!(r.shared_tags, vec!["Roguelike", "Deckbuilding"]);
        assert_eq!(
            r.text,
            "Because you play Made-Up Dungeon · Roguelike, Deckbuilding"
        );
    }

    #[test]
    fn drops_owned_played_adult_and_unexplainable_games() {
        let mut adult = cand(Store::Steam, "Adult Cards", Some(11), FIT, 999);
        adult.adult = true;
        let mut few_reviews = cand(Store::Steam, "Tiny Cards", Some(12), FIT, 999);
        few_reviews.review_count = 10;
        let candidates = vec![
            cand(Store::Steam, "Made-Up Dungeon™", Some(99), FIT, 999),
            cand(Store::Steam, "Owned By Id", Some(42), FIT, 999),
            cand(Store::Gog, "Owned By Title: Deluxe Edition", None, FIT, 999),
            adult,
            few_reviews,
            // Shares only one specific tag: no honest reason, so left out.
            cand(
                Store::Steam,
                "Racing Thing",
                Some(13),
                &["Racing", "Roguelike", "Indie"],
                999,
            ),
        ];
        let exclusions = Exclusions {
            steam_appids: vec![42],
            titles: vec!["Owned By Title".into()],
        };
        let out = rank(&profile(), candidates, &exclusions, &RankOptions::default());
        assert!(
            out.is_empty(),
            "{:?}",
            out.iter().map(|s| &s.title).collect::<Vec<_>>()
        );
    }

    #[test]
    fn merges_stores_cheapest_first() {
        let out = rank(
            &profile(),
            vec![
                cand(Store::Steam, "Card Crawl", Some(10), FIT, 1999),
                cand(Store::Gog, "CARD CRAWL", None, FIT, 799),
            ],
            &Exclusions::default(),
            &RankOptions::default(),
        );
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].title, "Card Crawl");
        let stores: Vec<Store> = out[0].offers.iter().map(|o| o.store).collect();
        assert_eq!(stores, vec![Store::Gog, Store::Steam]);
    }

    #[test]
    fn better_match_and_better_reviews_rank_higher() {
        let mut worse_reviews = cand(Store::Steam, "B Cards", Some(21), FIT, 999);
        worse_reviews.review_percent = Some(60.0);
        let looser = cand(
            Store::Steam,
            "C Cards",
            Some(22),
            &["Roguelike", "Deckbuilding", "Racing", "Sports", "Shooter"],
            999,
        );
        let out = rank(
            &profile(),
            vec![
                looser,
                worse_reviews,
                cand(Store::Steam, "A Cards", Some(20), FIT, 999),
            ],
            &Exclusions::default(),
            &RankOptions::default(),
        );
        let titles: Vec<&str> = out.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles[0], "A Cards");
        assert_eq!(titles.len(), 3);
    }

    fn genre_only(title: &str, genres: &[&str]) -> TasteProfile {
        TasteProfile {
            games: vec![PlayedGame {
                title: title.into(),
                steam_appid: None,
                hours: 40.0,
                favourite: false,
                tags: genres.iter().map(|t| t.to_string()).collect(),
            }],
        }
    }

    #[test]
    fn games_known_only_by_broad_genres_are_matched_on_them() {
        let profile = genre_only("Made-Up Kingdom", &["Strategy", "Simulation", "Indie"]);
        let taste = Taste::from_profile(&profile);
        assert_eq!(
            taste.tag_pairs(4, |_| true),
            vec![vec!["strategy".to_string(), "simulation".to_string()]]
        );
        let leads = cand(
            Store::Steam,
            "Town Planner",
            Some(30),
            &["Strategy", "Simulation", "City Builder", "Indie"],
            999,
        );
        // the genres are there, but far down its own tags: not what the game is about
        let trails = cand(
            Store::Steam,
            "Shooter With Menus",
            Some(31),
            &[
                "FPS",
                "Shooter",
                "Military",
                "Tactical",
                "Multiplayer",
                "Co-op",
                "War",
                "Strategy",
                "Simulation",
            ],
            999,
        );
        let out = rank(
            &profile,
            vec![leads, trails],
            &Exclusions::default(),
            &RankOptions::default(),
        );
        let titles: Vec<&str> = out.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, ["Town Planner"]);
        assert_eq!(
            out[0].reason.text,
            "Because you play Made-Up Kingdom · Strategy, Simulation"
        );

        // "Indie" and "Casual" say nothing about the game: no search, no reason
        let vague = genre_only("Made-Up Puzzle", &["Indie", "Casual"]);
        assert!(Taste::from_profile(&vague)
            .tag_pairs(4, |_| true)
            .is_empty());
        let out = rank(
            &vague,
            vec![cand(
                Store::Steam,
                "Some Game",
                Some(32),
                &["Indie", "Casual"],
                999,
            )],
            &Exclusions::default(),
            &RankOptions::default(),
        );
        assert!(out.is_empty());
    }

    #[test]
    fn long_lists_are_spread_over_the_played_games() {
        let mut profile = profile();
        profile.games.push(PlayedGame {
            title: "Made-Up Farm".into(),
            steam_appid: Some(2),
            hours: 5.0,
            favourite: false,
            tags: vec!["Farming Sim".into(), "Life Sim".into(), "Cozy".into()],
        });
        let mut candidates = Vec::new();
        for i in 0..8 {
            candidates.push(cand(
                Store::Steam,
                &format!("Cards {i}"),
                Some(100 + i),
                FIT,
                999,
            ));
        }
        for i in 0..2 {
            candidates.push(cand(
                Store::Steam,
                &format!("Farm {i}"),
                Some(200 + i),
                &["Farming Sim", "Life Sim", "Indie"],
                999,
            ));
        }
        let out = rank(
            &profile,
            candidates,
            &Exclusions::default(),
            &RankOptions::default(),
        );
        // nothing is dropped for sharing a reason, but the farm games are not pushed
        // below all eight card games either
        assert_eq!(out.len(), 10);
        let farm_at: Vec<usize> = out
            .iter()
            .enumerate()
            .filter(|(_, s)| s.title.starts_with("Farm"))
            .map(|(i, _)| i)
            .collect();
        assert!(farm_at.iter().all(|i| *i < 5), "{farm_at:?}");
    }

    #[test]
    fn query_tags_skip_generic_ones() {
        let taste = Taste::from_profile(&profile());
        assert_eq!(
            taste.tag_pairs(4, |_| true),
            vec![vec!["roguelike".to_string(), "deckbuilding".to_string()]]
        );
        assert_eq!(taste.top_tags(1, |_| true), vec!["roguelike".to_string()]);
    }
}
