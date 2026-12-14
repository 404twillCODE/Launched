//! Command-line check for the history crate.
//!
//!   cargo run --example history -- sync [--names]
//!   cargo run --example history -- import <file.json|file.csv>
//!   cargo run --example history -- match <library.db> [--file <history file>] [--names]
//!   cargo run --example history -- fixtures <tests/fixtures dir>
//!
//! `match` reads games and installs from a Launched library database through a private copy,
//! matches this PC's launcher history to it and compares against any stored launcher totals.
//! Nothing is written anywhere. Without `--names`, only counts are printed.

use history::source::Snapshot;
use history::{
    import, match_library, merge, summarize, sync, LibraryGame, Locations, MatchedBy, Observation,
    Platform, Status,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

fn hours(secs: Option<u64>) -> String {
    secs.map(|s| format!("{:.1} h", s as f64 / 3600.0))
        .unwrap_or_else(|| "-".into())
}

fn date(ts: Option<i64>) -> String {
    let Some(ts) = ts else { return "-".into() };
    let days = ts.div_euclid(86_400);
    // civil from days (Howard Hinnant)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

fn print_status(result: &history::SyncResult) {
    for l in &result.launchers {
        let s = match &l.status {
            Status::Read {
                records,
                with_time,
                with_last_played,
            } => format!(
                "{records} records, {with_time} with hours, {with_last_played} with last played"
            ),
            Status::NotFound => "not found on this PC".into(),
            Status::NoData => "no history saved yet".into(),
            Status::Unreadable { reason } => format!("unreadable: {reason}"),
        };
        println!("{:<11} {s}", l.platform.label());
    }
}

fn print_records(list: &[Observation]) {
    for o in list {
        println!(
            "  {:<8} {:<6} {:>9}  {}  {}",
            o.platform.as_str(),
            o.origin.as_str(),
            hours(o.seconds),
            date(o.last_played),
            if o.title.is_empty() {
                "(no title)"
            } else {
                &o.title
            }
        );
    }
}

fn library(path: &Path) -> Result<(Vec<LibraryGame>, Vec<history::SourceRow>), String> {
    let snap = Snapshot::open(path, 4 * 1024 * 1024 * 1024).map_err(|e| e.to_string())?;
    let conn = snap.conn();
    let mut games: BTreeMap<i64, LibraryGame> = BTreeMap::new();
    let mut stmt = conn
        .prepare("SELECT id, title, user_title FROM games")
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    for (id, title, user_title) in rows.flatten() {
        let mut titles = vec![title];
        titles.extend(user_title);
        games.insert(
            id,
            LibraryGame {
                id,
                titles,
                ids: Vec::new(),
            },
        );
    }
    let mut stmt = conn
        .prepare(
            "SELECT game_id, platform, external_id FROM installs WHERE external_id IS NOT NULL",
        )
        .map_err(|e| e.to_string())?;
    let rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })
        .map_err(|e| e.to_string())?;
    for (game, platform, id) in rows.flatten() {
        if let (Some(g), Some(p)) = (games.get_mut(&game), Platform::from_id(&platform)) {
            g.ids.push((p, id));
        }
    }
    // Stored launcher totals from the current app, for comparison only.
    let mut stored = Vec::new();
    if snap.has_table("launcher_playtime") {
        let mut stmt = conn
            .prepare("SELECT game_id, platform, seconds, observed_at FROM launcher_playtime")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                ))
            })
            .map_err(|e| e.to_string())?;
        for (game_id, platform, seconds, observed_at) in rows.flatten() {
            if let Some(platform) = Platform::from_id(&platform) {
                stored.push(history::SourceRow {
                    game_id,
                    platform,
                    origin: history::Origin::Launcher,
                    seconds: u64::try_from(seconds).ok(),
                    last_played: None,
                    observed_at,
                });
            }
        }
    }
    Ok((games.into_values().collect(), stored))
}

fn run(args: &[String]) -> Result<(), String> {
    let names = args.iter().any(|a| a == "--names");
    let flag = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1))
            .map(PathBuf::from)
    };
    match args.first().map(String::as_str) {
        Some("sync") => {
            let result = sync(&Locations::from_env());
            print_status(&result);
            if names {
                print_records(&result.observations);
            }
        }
        Some("fixtures") => {
            let dir = PathBuf::from(args.get(1).ok_or("fixtures needs a folder")?);
            // The SQLite fixtures are kept as SQL text; build them in a scratch folder.
            let scratch = std::env::temp_dir().join(format!("history-fixtures-{}", std::process::id()));
            std::fs::create_dir_all(&scratch).map_err(|e| e.to_string())?;
            let build = |sql: PathBuf, name: &str| -> Result<PathBuf, String> {
                let path = scratch.join(name);
                let text = std::fs::read_to_string(&sql).map_err(|e| e.to_string())?;
                rusqlite::Connection::open(&path)
                    .and_then(|c| c.execute_batch(&text))
                    .map_err(|e| e.to_string())?;
                Ok(path)
            };
            let locations = Locations {
                steam_root: Some(dir.join("steam")),
                epic_root: Some(dir.join("epic")),
                xbox_db: Some(build(dir.join("xbox/AsyncCache.sql"), "AsyncCache.db")?),
                gog_db: Some(build(dir.join("gog/galaxy-2.0.sql"), "galaxy-2.0.db")?),
            };
            let result = sync(&locations);
            let _ = std::fs::remove_dir_all(&scratch);
            print_status(&result);
            print_records(&result.observations);
        }
        Some("import") => {
            let path = PathBuf::from(args.get(1).ok_or("import needs a file")?);
            let rows = import::read_file(&path, history::model::now()).map_err(|e| e.to_string())?;
            println!("{} rows accepted", rows.len());
            if names {
                print_records(&rows);
            }
        }
        Some("match") => {
            let db = PathBuf::from(args.get(1).ok_or("match needs a library database")?);
            let (games, stored) = library(&db)?;
            println!("library: {} games, {} stored launcher rows", games.len(), stored.len());
            let result = sync(&Locations::from_env());
            print_status(&result);
            let mut observations = result.observations;
            if let Some(file) = flag("--file") {
                let rows =
                    import::read_file(&file, history::model::now()).map_err(|e| e.to_string())?;
                println!("file: {} rows", rows.len());
                observations.extend(rows);
            }
            let report = match_library(&games, observations);
            let mut per: BTreeMap<&str, [usize; 4]> = BTreeMap::new();
            for m in &report.matched {
                let e = per.entry(m.observation.platform.as_str()).or_default();
                e[if m.by == MatchedBy::Id { 0 } else { 1 }] += 1;
            }
            for o in &report.unmatched {
                per.entry(o.platform.as_str()).or_default()[2] += 1;
            }
            for o in &report.ambiguous {
                per.entry(o.platform.as_str()).or_default()[3] += 1;
            }
            println!("platform  by-id  by-title  unmatched  ambiguous");
            for (p, [a, b, c, d]) in &per {
                println!("{p:<9} {a:>5}  {b:>8}  {c:>9}  {d:>9}");
            }
            // Compare launcher totals against what the current app stored.
            let fresh = merge(&[], &report.matched);
            let (mut same, mut higher, mut lower, mut new) = (0, 0, 0, 0);
            for row in fresh.iter().filter(|r| r.origin == history::Origin::Launcher) {
                match stored
                    .iter()
                    .find(|s| s.game_id == row.game_id && s.platform == row.platform)
                {
                    Some(s) if s.seconds == row.seconds => same += 1,
                    Some(s) if row.seconds > s.seconds => higher += 1,
                    Some(_) => lower += 1,
                    None => new += 1,
                }
            }
            println!(
                "vs stored launcher totals: {same} equal, {higher} higher now, {lower} lower now, {new} not stored before"
            );
            if names {
                let mut by_game: BTreeMap<i64, Vec<history::SourceRow>> = BTreeMap::new();
                for r in fresh {
                    by_game.entry(r.game_id).or_default().push(r);
                }
                for (id, rows) in by_game {
                    let title = games
                        .iter()
                        .find(|g| g.id == id)
                        .and_then(|g| g.titles.first())
                        .cloned()
                        .unwrap_or_default();
                    let h = summarize(&rows, 0, None);
                    let parts: Vec<String> = h
                        .sources
                        .iter()
                        .map(|s| format!("{} {} {}", s.platform.as_str(), hours(s.seconds), date(s.last_played)))
                        .collect();
                    println!("  {title}: {}", parts.join(" | "));
                }
            }
        }
        _ => {
            return Err(
                "usage: history sync [--names] | import <file> | match <library.db> [--file <f>] [--names] | fixtures <dir>"
                    .into(),
            )
        }
    }
    Ok(())
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = run(&args) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}
