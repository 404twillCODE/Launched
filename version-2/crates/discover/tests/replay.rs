//! Offline tests: real store answers saved in tests/fixtures (recorded with
//! `cargo run --example live -- --record tests/fixtures` and the made-up
//! profile), replayed without any network.

mod common;

use common::{sample_exclusions, sample_profile};
use discover::http::ALLOWED_HOSTS;
use discover::text::{title_key, url_decode};
use discover::{
    lookup_steam_tags_with, recommend_with, Config, DiscoverError, FetchError, PlayedGame, Region,
    SourceState, Store, TasteProfile, Transport,
};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

struct Fixtures {
    files: HashMap<String, String>,
    recorded_at: u64,
    asked: Mutex<Vec<String>>,
}

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures")
}

impl Fixtures {
    fn load() -> Fixtures {
        let dir = fixture_dir();
        let index: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(dir.join("index.json")).unwrap())
                .unwrap();
        let mut files = HashMap::new();
        for (url, file) in index["files"].as_object().unwrap() {
            let body = std::fs::read_to_string(dir.join(file.as_str().unwrap())).unwrap();
            files.insert(url.clone(), body);
        }
        Fixtures {
            files,
            recorded_at: index["recorded_at"].as_u64().unwrap(),
            asked: Mutex::new(Vec::new()),
        }
    }

    fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }
}

impl Transport for Fixtures {
    fn get(&self, url: &str) -> Result<String, FetchError> {
        self.asked.lock().unwrap().push(url.to_string());
        self.files
            .get(url)
            .cloned()
            .ok_or_else(|| FetchError::Network("not recorded".into()))
    }
}

struct Offline;
impl Transport for Offline {
    fn get(&self, _url: &str) -> Result<String, FetchError> {
        Err(FetchError::Network("offline".into()))
    }
}

fn config() -> Config {
    Config {
        enabled: true,
        region: Region {
            country: "GB".into(),
            currency: "GBP".into(),
            locale: "en-US".into(),
        },
        ..Config::default()
    }
}

#[test]
fn suggests_well_known_matches_from_saved_answers() {
    let fx = Fixtures::load();
    let profile = sample_profile();
    let recs = recommend_with(
        &fx,
        &config(),
        &profile,
        &sample_exclusions(),
        fx.recorded_at,
    )
    .unwrap();

    for s in &recs.sources {
        assert_eq!(s.state, SourceState::Fresh, "{:?}", s.store);
    }
    let s = &recs.suggestions;
    // a full page: many more than one screen, never more than asked for
    let max = config().max_results;
    assert!(s.len() >= 30 && s.len() <= max, "got {}", s.len());

    let titles: Vec<&str> = s.iter().map(|x| x.title.as_str()).collect();
    for expected in ["Dead Cells", "Hades II", "Balatro"] {
        assert!(
            titles.contains(&expected),
            "{expected} missing from {titles:?}"
        );
    }

    // Dead Cells is on Steam and GOG: one suggestion, both offers, cheapest first.
    let dc = s.iter().find(|x| x.title == "Dead Cells").unwrap();
    let stores: HashSet<Store> = dc.offers.iter().map(|o| o.store).collect();
    assert!(stores.contains(&Store::Steam) && stores.contains(&Store::Gog));

    let played: Vec<&str> = profile.games.iter().map(|g| g.title.as_str()).collect();
    let mut per_anchor: HashMap<String, usize> = HashMap::new();
    // the reasons, in order, for checking how the list is spread over the played games
    let mut anchors: Vec<String> = Vec::new();
    for x in s {
        // Never something the player has.
        let key = title_key(&x.title);
        assert!(played.iter().all(|p| title_key(p) != key), "{}", x.title);
        assert_ne!(key, title_key("Celeste"));

        // Everything the screen needs.
        assert!(x.cover_wide.is_some(), "{} has no cover", x.title);
        assert!(!x.offers.is_empty());
        for w in x.offers.windows(2) {
            assert!(w[0].price.final_minor <= w[1].price.final_minor);
        }
        for o in &x.offers {
            let site = match o.store {
                Store::Steam => "https://store.steampowered.com/app/",
                Store::Gog => "https://www.gog.com/",
                Store::Epic => "https://store.epicgames.com/",
            };
            assert!(o.url.starts_with(site), "{}", o.url);
            assert!(!o.price.final_text.is_empty());
            if o.price.on_sale() {
                assert!(o.price.original_text.is_some());
            }
        }

        // Honest reasons: a real played game and at least two shared tags.
        assert!(x.reason.shared_tags.len() >= 2, "{:?}", x.reason);
        if let Some(b) = &x.reason.because_of {
            assert!(played.contains(&b.as_str()));
            assert!(x.reason.text.contains(b.as_str()));
            *per_anchor.entry(b.clone()).or_default() += 1;
        }
        anchors.push(x.reason.because_of.clone().unwrap_or_default());
    }
    // several played games explain the list, not just one
    assert!(per_anchor.len() >= 4, "{per_anchor:?}");
    // spread: no played game gets a fourth suggestion before every other one has had
    // its first three (or run out)
    let total: HashMap<&String, usize> = anchors.iter().fold(HashMap::new(), |mut m, a| {
        *m.entry(a).or_default() += 1;
        m
    });
    let mut seen: HashMap<&String, usize> = HashMap::new();
    for a in &anchors {
        let n = seen.entry(a).or_default();
        *n += 1;
        if *n == 4 {
            for (other, all) in &total {
                let had = seen.get(other).copied().unwrap_or(0);
                assert!(
                    had >= 3.min(*all),
                    "{a} got a 4th before {other}: {anchors:?}"
                );
            }
        }
    }
}

#[test]
fn library_never_leaves_the_pc() {
    let fx = Fixtures::load();
    let profile = sample_profile();
    let recs = recommend_with(
        &fx,
        &config(),
        &profile,
        &sample_exclusions(),
        fx.recorded_at,
    )
    .unwrap();
    let asked = fx.asked();
    assert!(
        !asked.is_empty() && asked.len() <= 14,
        "{} requests",
        asked.len()
    );
    assert_eq!(asked.len(), recs.requests.len());

    let mut secrets: Vec<String> = Vec::new();
    for g in &profile.games {
        secrets.push(g.title.to_lowercase());
        secrets.extend(g.steam_appid.map(|id| id.to_string()));
    }
    secrets.push("celeste".into());
    secrets.push("504230".into());

    for url in &asked {
        let host = url
            .trim_start_matches("https://")
            .split('/')
            .next()
            .unwrap();
        assert!(ALLOWED_HOSTS.contains(&host), "{url}");
        let decoded = url_decode(url).to_lowercase();
        for secret in &secrets {
            // Appids are matched as whole JSON numbers or path parts.
            let hit = if secret.chars().all(|c| c.is_ascii_digit()) {
                decoded.contains(&format!("[{secret}]"))
                    || decoded.contains(&format!("/{secret}"))
                    || decoded.contains(&format!("={secret}"))
                    || decoded.contains(&format!(":{secret},"))
            } else {
                decoded.contains(secret.as_str())
            };
            assert!(!hit, "{secret} found in {decoded}");
        }
    }
}

#[test]
fn off_means_nothing_is_sent() {
    let fx = Fixtures::load();
    let cfg = Config {
        enabled: false,
        ..config()
    };
    let err = recommend_with(&fx, &cfg, &sample_profile(), &sample_exclusions(), 0).unwrap_err();
    assert_eq!(err, DiscoverError::Disabled);
    assert!(fx.asked().is_empty());
    assert_eq!(
        discover::recommend(&cfg, &sample_profile(), &sample_exclusions()).unwrap_err(),
        DiscoverError::Disabled
    );
}

#[test]
fn no_tags_means_nothing_is_sent() {
    let fx = Fixtures::load();
    let profile = TasteProfile {
        games: vec![PlayedGame {
            title: "Some Game".into(),
            hours: 10.0,
            ..PlayedGame::default()
        }],
    };
    let err = recommend_with(&fx, &config(), &profile, &sample_exclusions(), 0).unwrap_err();
    assert_eq!(err, DiscoverError::NoTasteData);
    assert!(fx.asked().is_empty());
}

#[test]
fn offline_without_cache_fails_quietly() {
    let recs = recommend_with(
        &Offline,
        &config(),
        &sample_profile(),
        &sample_exclusions(),
        0,
    )
    .unwrap();
    assert!(recs.offline());
    assert!(recs.suggestions.is_empty());
    assert!(recs
        .sources
        .iter()
        .all(|s| matches!(s.state, SourceState::Failed(_))));
}

#[test]
fn offline_with_cache_reuses_old_answers() {
    let fx = Fixtures::load();
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("discover-replay-cache");
    let _ = std::fs::remove_dir_all(&dir);
    let cfg = Config {
        cache_dir: Some(dir.clone()),
        ..config()
    };
    let now = fx.recorded_at;
    let first = recommend_with(&fx, &cfg, &sample_profile(), &sample_exclusions(), now).unwrap();

    // Within a day: answered from the cache, nothing sent.
    let fx2 = Fixtures::load();
    let again = recommend_with(
        &fx2,
        &cfg,
        &sample_profile(),
        &sample_exclusions(),
        now + 3600,
    )
    .unwrap();
    assert!(fx2.asked().is_empty());
    assert!(again.requests.iter().all(|r| !r.sent));
    assert!(again.sources.iter().all(|s| s.state == SourceState::Cached));

    // Two days later and offline: the old answers are used and marked stale.
    let later = recommend_with(
        &Offline,
        &cfg,
        &sample_profile(),
        &sample_exclusions(),
        now + 2 * 86_400,
    )
    .unwrap();
    assert!(!later.offline());
    // The screen can say how old the prices are.
    assert_eq!(later.data_as_of, Some(now));
    assert_eq!(first.data_as_of, Some(now));
    let a: Vec<&str> = first.suggestions.iter().map(|s| s.title.as_str()).collect();
    let b: Vec<&str> = later.suggestions.iter().map(|s| s.title.as_str()).collect();
    assert_eq!(a, b);
    assert!(later
        .sources
        .iter()
        .any(|s| matches!(s.state, SourceState::Stale(_))));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn epic_free_game_is_suggested_only_when_it_fits() {
    let fx = Fixtures::load();
    // A made-up player of naval open-world games: the current Epic free
    // game in the fixtures (Skull and Bones) fits them.
    let sailor = TasteProfile {
        games: vec![PlayedGame {
            title: "Sea of Thieves".into(),
            steam_appid: Some(1172620),
            hours: 60.0,
            favourite: true,
            tags: ["Pirates", "Naval Combat", "Open World", "Naval", "Sailing"]
                .iter()
                .map(|t| t.to_string())
                .collect(),
        }],
    };
    let cfg = Config {
        use_steam: false,
        use_gog: false,
        ..config()
    };
    let recs = recommend_with(&fx, &cfg, &sailor, &Default::default(), fx.recorded_at).unwrap();
    let epic: Vec<_> = recs
        .suggestions
        .iter()
        .filter(|s| s.offers.iter().any(|o| o.store == Store::Epic))
        .collect();
    assert_eq!(epic.len(), 1, "{:?}", recs.suggestions);
    let offer = epic[0].best_offer();
    assert_eq!(offer.store, Store::Epic);
    assert!(offer.price.is_free());
    assert!(offer.free_until.is_some());
    assert_eq!(epic[0].reason.because_of.as_deref(), Some("Sea of Thieves"));

    // The sample player does not sail: no Epic suggestion for them.
    let recs = recommend_with(
        &fx,
        &cfg,
        &sample_profile(),
        &sample_exclusions(),
        fx.recorded_at,
    )
    .unwrap();
    assert!(recs.suggestions.is_empty(), "{:?}", recs.suggestions);
    assert_eq!(recs.sources[0].state, SourceState::Off);

    // After the offer ends it is no longer offered.
    let recs = recommend_with(
        &fx,
        &cfg,
        &sailor,
        &Default::default(),
        fx.recorded_at + 30 * 86_400,
    )
    .unwrap();
    assert!(recs.suggestions.is_empty());
}

#[test]
fn tag_lookup_needs_its_own_consent() {
    let fx = Fixtures::load();
    let appids: Vec<u32> = sample_profile()
        .games
        .iter()
        .filter_map(|g| g.steam_appid)
        .collect();

    // Suggestions on, tag lookup not allowed: nothing is sent.
    let err = lookup_steam_tags_with(&fx, &config(), &appids, fx.recorded_at).unwrap_err();
    assert_eq!(err, DiscoverError::Disabled);
    assert!(fx.asked().is_empty());

    let cfg = Config {
        allow_tag_lookup: true,
        ..config()
    };
    let found = lookup_steam_tags_with(&fx, &cfg, &appids, fx.recorded_at).unwrap();
    assert_eq!(found.state, SourceState::Fresh);
    assert_eq!(found.tags.len(), appids.len());
    let hades = &found.tags[&1145360];
    assert!(hades.iter().any(|t| t == "Action Roguelike"), "{hades:?}");
    let spire = &found.tags[&646570];
    assert!(spire.iter().any(|t| t == "Deckbuilding"), "{spire:?}");
    // One tag list plus one lookup, nothing else.
    assert_eq!(fx.asked().len(), 2);
}
