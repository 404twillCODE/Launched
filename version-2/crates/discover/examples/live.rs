//! Runs a live recommendation with a made-up taste profile of well-known
//! public games. Nothing about this PC or a real library is used.
//!
//!     cargo run --example live
//!     cargo run --example live -- --country GB --currency GBP
//!     cargo run --example live -- --record tests/fixtures
//!
//! `--record DIR` saves every answer plus an `index.json` (URL to file), the
//! format the offline tests replay. The run also demonstrates the separately
//! allowed Steam tag lookup, for the made-up profile's public app ids.

use discover::{
    lookup_steam_tags_with, privacy_disclosure, recommend_with, Config, FetchError, HttpTransport,
    Region, Transport,
};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

#[path = "../tests/common/mod.rs"]
mod common;
use common::{sample_exclusions, sample_profile};

struct Recorder {
    inner: HttpTransport,
    dir: PathBuf,
    index: Mutex<BTreeMap<String, String>>,
}

impl Transport for Recorder {
    fn get(&self, url: &str) -> Result<String, FetchError> {
        let body = self.inner.get(url)?;
        let mut index = self.index.lock().unwrap();
        if index.contains_key(url) {
            return Ok(body);
        }
        let host = url
            .trim_start_matches("https://")
            .split('/')
            .next()
            .unwrap_or("x")
            .replace('.', "_");
        let name = format!("{:02}-{host}.json", index.len() + 1);
        std::fs::write(self.dir.join(&name), &body).expect("write fixture");
        index.insert(url.to_string(), name);
        Ok(body)
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1).cloned())
    };
    let region = Region {
        country: arg("--country").unwrap_or_else(|| "GB".into()),
        currency: arg("--currency").unwrap_or_else(|| "GBP".into()),
        locale: "en-US".into(),
    };
    let record = arg("--record").map(PathBuf::from);
    let config = Config {
        enabled: true,
        region,
        // With --record, skip the cache so every answer is saved.
        cache_dir: if record.is_some() {
            None
        } else {
            Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/example-cache"))
        },
        allow_tag_lookup: true,
        ..Config::default()
    };
    let exclusions = sample_exclusions();
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();

    println!("Hosts that may be contacted:");
    for h in privacy_disclosure() {
        println!("  {:<46} sends: {}", h.host, h.sent);
    }

    let rec = Recorder {
        inner: HttpTransport::new(&config.user_agent),
        dir: record.clone().unwrap_or_default(),
        index: Mutex::new(BTreeMap::new()),
    };
    let plain = HttpTransport::new(&config.user_agent);
    let transport: &dyn Transport = match &record {
        Some(dir) => {
            std::fs::create_dir_all(dir).expect("create record dir");
            &rec
        }
        None => &plain,
    };

    let appids: Vec<u32> = sample_profile()
        .games
        .iter()
        .filter_map(|g| g.steam_appid)
        .collect();
    match lookup_steam_tags_with(transport, &config, &appids, now) {
        Ok(found) => {
            println!("\nSteam tags for the made-up games ({:?}):", found.state);
            for g in sample_profile().games {
                if let Some(tags) = g.steam_appid.and_then(|id| found.tags.get(&id)) {
                    println!("  {}: {}", g.title, tags[..tags.len().min(6)].join(", "));
                }
            }
        }
        Err(e) => println!("\nTag lookup: {e}"),
    }

    let result = recommend_with(transport, &config, &sample_profile(), &exclusions, now);
    if let Some(dir) = &record {
        let index = rec.index.lock().unwrap().clone();
        let doc = serde_json::json!({ "recorded_at": now, "files": index });
        std::fs::write(
            dir.join("index.json"),
            serde_json::to_string_pretty(&doc).unwrap(),
        )
        .expect("write index");
    }

    let recs = match result {
        Ok(r) => r,
        Err(e) => {
            eprintln!("No suggestions: {e}");
            return;
        }
    };

    println!("\nRequests:");
    for r in &recs.requests {
        let how = if !r.sent {
            "cache"
        } else if r.ok {
            "sent "
        } else {
            "FAIL "
        };
        println!("  [{how}] {}", text_short(&r.url));
    }
    if let Some(t) = recs.data_as_of {
        println!("\nPrices as of {} UTC", discover::text::iso_utc(t));
    }
    println!("\nSources:");
    for s in &recs.sources {
        println!("  {}: {:?}", s.store, s.state);
    }
    if recs.offline() {
        println!("\nOffline and nothing cached.");
    }
    println!("\nGames you might like:");
    for (i, s) in recs.suggestions.iter().enumerate() {
        let best = s.best_offer();
        let sale = if best.price.on_sale() {
            format!(
                " (-{}% from {})",
                best.price.discount_percent,
                best.price.original_text.as_deref().unwrap_or("?")
            )
        } else {
            String::new()
        };
        let until = best
            .free_until
            .as_deref()
            .map(|d| format!(" until {d}"))
            .unwrap_or_default();
        println!(
            "{:>2}. {} — {} {}{}{} — {}% of {} reviews",
            i + 1,
            s.title,
            best.store,
            best.price.final_text,
            sale,
            until,
            s.review_percent.unwrap_or(0),
            s.review_count
        );
        println!("    {}", s.reason.text);
        for o in &s.offers {
            println!("    {} {}: {}", o.store, o.price.final_text, o.url);
        }
        if let Some(c) = &s.cover_wide {
            println!("    cover: {c}");
        }
    }
}

fn text_short(url: &str) -> String {
    let decoded = discover::text::url_decode(url);
    if decoded.len() > 160 {
        format!("{}…", &decoded[..decoded.floor_char_boundary(160)])
    } else {
        decoded
    }
}
