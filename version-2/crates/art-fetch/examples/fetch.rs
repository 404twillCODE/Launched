//! Fetches artwork and details for games named on the command line.
//!
//! ```text
//! cargo run --example fetch -- --cache <dir> [options] <game>...
//!
//! <game>   platform:id=Title, for example
//!            steam:620=Portal 2
//!            gog:1495134320=The Witcher 3: Wild Hunt
//!            epic:Fortnite=Fortnite
//!            xbox:9NKX70BBCDRN=Forza Horizon 5
//!            other:=Some Title          (no id: matched by exact title)
//!
//! --offline     read only files on this PC
//! --no-local    do not read Steam, Epic or Xbox files on this PC, nor program icons
//! --force       look again even at complete games
//! --clear       empty the cache first
//! --hosts       list the hosts this crate may contact, and exit
//!
//! A SteamGridDB key, if any, is read from the STEAMGRIDDB_KEY environment variable.
//! ```

use art_fetch::{clear_cache, Config, Event, Game, Job, Location, Platform, ALLOWED_HOSTS};
use std::path::PathBuf;
use std::time::Instant;

fn parse_game(i: usize, spec: &str) -> Result<Game, String> {
    let (head, title) = spec
        .split_once('=')
        .ok_or_else(|| format!("'{spec}': expected platform:id=Title"))?;
    let (platform, id) = head.split_once(':').unwrap_or((head, ""));
    let platform = Platform::parse(platform);
    let mut game = Game::new(i.to_string(), title.trim(), platform);
    let id = id.trim();
    if !id.is_empty() {
        match (platform, id.parse::<u32>()) {
            (Platform::Steam, Ok(appid)) => game.steam_appid = Some(appid),
            (Platform::Steam, Err(_)) => return Err(format!("'{id}' is not a Steam app id")),
            _ => game.store_ids.push(id.to_string()),
        }
    }
    Ok(game)
}

fn main() {
    let mut cache: Option<PathBuf> = None;
    let mut online = true;
    let mut local = true;
    let mut force = false;
    let mut clear = false;
    let mut specs = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--cache" => cache = args.next().map(PathBuf::from),
            "--offline" => online = false,
            "--no-local" => local = false,
            "--force" => force = true,
            "--clear" => clear = true,
            "--hosts" => {
                for (host, what) in ALLOWED_HOSTS {
                    println!("{host:34} {what}");
                }
                return;
            }
            _ if a.starts_with("--") => {
                eprintln!("unknown option {a}");
                std::process::exit(2);
            }
            _ => specs.push(a),
        }
    }
    let Some(cache) = cache else {
        eprintln!("usage: fetch --cache <dir> [--offline] [--no-local] [--force] [--clear] platform:id=Title ...");
        std::process::exit(2);
    };
    let games: Vec<Game> = match specs
        .iter()
        .enumerate()
        .map(|(i, s)| parse_game(i + 1, s))
        .collect()
    {
        Ok(g) => g,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    if clear {
        match clear_cache(&cache) {
            Ok(n) => println!("cleared {n} bytes"),
            Err(e) => eprintln!("could not clear the cache: {e}"),
        }
    }

    let mut cfg = Config::new(&cache);
    cfg.online = online;
    cfg.force = force;
    cfg.steamgriddb_key = std::env::var("STEAMGRIDDB_KEY").ok();
    if !local {
        cfg.steam = Location::Off;
        cfg.epic = Location::Off;
        cfg.xbox = Location::Off;
        cfg.program_icons = false;
    }

    let titles: Vec<(String, String)> = games
        .iter()
        .map(|g| (g.key.clone(), g.title.clone()))
        .collect();
    let name = |key: &str| {
        titles
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, t)| t.clone())
            .unwrap_or_default()
    };
    let start = Instant::now();
    let job = match Job::start(cfg, games) {
        Ok(j) => j,
        Err(e) => {
            eprintln!("could not start: {e}");
            std::process::exit(1);
        }
    };
    for event in job.events() {
        let t = start.elapsed().as_secs_f32();
        match event {
            Event::Art(a) => println!(
                "{t:6.1}s  {:<28} {:<10} {}x{}{}  from {}  -> {}",
                name(&a.key),
                a.slot.name(),
                a.width,
                a.height,
                if a.low_res { " (low-res)" } else { "" },
                a.source.label(),
                a.path.display()
            ),
            Event::Details { key, details } => println!(
                "{t:6.1}s  {:<28} details    dev: {}; genres: {}; released: {}\n{:>38}{}",
                name(&key),
                details.developer.as_deref().unwrap_or("-"),
                if details.genres.is_empty() {
                    "-".into()
                } else {
                    details.genres.join(", ")
                },
                details.release_date.as_deref().unwrap_or("-"),
                "",
                details
                    .description
                    .as_deref()
                    .map(|d| art_fetch_clip(d, 90))
                    .unwrap_or_default()
            ),
            Event::Done(o) => println!(
                "{t:6.1}s  {:<28} done       missing: {:?}; low-res: {:?}{}",
                name(&o.key),
                o.missing,
                o.low_res,
                if o.retry_later { "; will retry" } else { "" }
            ),
            Event::Offline { reason } => println!("{t:6.1}s  offline: {reason}"),
            Event::Warning { message } => println!("{t:6.1}s  warning: {message}"),
            Event::Finished(s) => {
                println!(
                    "\n{} games, {} files, {} detail updates, {} to retry{}",
                    s.games,
                    s.files_written,
                    s.details_updated,
                    s.retry_later,
                    if s.cancelled { ", cancelled" } else { "" }
                );
                for (host, n) in &s.requests {
                    println!("  {n:4} requests to {host}");
                }
                break;
            }
        }
    }
}

fn art_fetch_clip(s: &str, max: usize) -> String {
    if s.chars().count() > max {
        s.chars().take(max).collect::<String>() + "…"
    } else {
        s.to_string()
    }
}
