//! Prints "Your week" for a library database.
//!
//! ```text
//! cargo run --example recap -- <library.db> [--watch SECS]
//! ```
//!
//! Pass a COPY of the database (and its -wal file): the example opens it read-only, but
//! a live library should not be opened by anything other than its own app.
//! Works with a Launched 1 `library.db` and a Launched 2 `launched-v2.db`.
//! `--watch SECS` also runs the tracker on the library's install folders for that long
//! and reports what it saw and how much CPU time it used.

use playtime::model::{count, duration_text, local_day};
use playtime::recap::{recap, weekday};
use playtime::{Game, Session};
use rusqlite::{Connection, OpenFlags};
use std::path::PathBuf;

struct Library {
    games: Vec<Game>,
    sessions: Vec<Session>,
    dirs: Vec<(i64, PathBuf)>,
    kind: &'static str,
}

fn has_column(conn: &Connection, table: &str, column: &str) -> bool {
    conn.prepare(&format!("SELECT {column} FROM {table} LIMIT 0"))
        .is_ok()
}

fn split(genres: String) -> Vec<String> {
    genres
        .split(['|', ','])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn load(conn: &Connection) -> rusqlite::Result<Library> {
    let v1 = has_column(conn, "games", "local_playtime_secs");
    let (games_sql, sessions_sql, dirs_sql, kind) = if v1 {
        (
            "SELECT g.id, COALESCE(g.user_title, g.title), g.favorite, g.genres,
                    MAX(g.local_playtime_secs, g.imported_playtime_secs) + 0, g.last_played, g.added_at,
                    EXISTS(SELECT 1 FROM installs i WHERE i.game_id=g.id AND i.available=1)
             FROM games g WHERE g.hidden=0",
            "SELECT game_id, started_at, secs FROM sessions WHERE secs>0",
            "SELECT game_id, install_dir FROM installs WHERE install_dir IS NOT NULL AND install_dir<>''",
            "Launched 1",
        )
    } else {
        (
            "SELECT id, title, favorite, genres, playtime_secs, last_played, added_at, available
             FROM games WHERE present=1 AND removed=0 AND hidden=0",
            "SELECT game_id, started_at, secs FROM sessions WHERE secs>0",
            "SELECT id, install_dir FROM games WHERE install_dir IS NOT NULL AND install_dir<>''",
            "Launched 2",
        )
    };
    let games = conn
        .prepare(games_sql)?
        .query_map([], |r| {
            Ok(Game {
                id: r.get(0)?,
                title: r.get(1)?,
                favourite: r.get(2)?,
                genres: split(r.get::<_, Option<String>>(3)?.unwrap_or_default()),
                total_secs: r.get::<_, Option<i64>>(4)?.unwrap_or(0),
                last_played: r.get::<_, Option<i64>>(5)?.filter(|t| *t > 0),
                added_at: r.get(6)?,
                available: r.get(7)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let sessions = conn
        .prepare(sessions_sql)?
        .query_map([], |r| {
            Ok(Session {
                game_id: r.get(0)?,
                started_at: r.get(1)?,
                secs: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let dirs = conn
        .prepare(dirs_sql)?
        .query_map([], |r| {
            Ok((r.get::<_, i64>(0)?, PathBuf::from(r.get::<_, String>(1)?)))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Library {
        games,
        sessions,
        dirs,
        kind,
    })
}

fn date(ts: i64, offset: i64) -> String {
    // civil date from days since 1970 (Howard Hinnant's algorithm)
    let z = local_day(ts, offset) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y}-{m:02}-{d:02}")
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut db = None;
    let mut watch = None;
    let mut list = false;
    let mut exclude: Vec<i64> = Vec::new();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--watch" => watch = args.next().and_then(|s| s.parse::<u64>().ok()),
            "--sessions" => list = true,
            "--exclude" => exclude.extend(args.next().and_then(|s| s.parse::<i64>().ok())),
            _ => db = Some(PathBuf::from(a)),
        }
    }
    let Some(db) = db else {
        eprintln!(
            "usage: recap <copy of library.db> [--watch SECS [--exclude ID]...] [--sessions]"
        );
        std::process::exit(2);
    };
    let conn = Connection::open_with_flags(&db, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .unwrap_or_else(|e| panic!("cannot open {}: {e}", db.display()));
    let lib = load(&conn).expect("read library");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    #[cfg(windows)]
    let offset = playtime::tracker::utc_offset_secs();
    #[cfg(not(windows))]
    let offset = 0;
    let title = |id: i64| {
        lib.games
            .iter()
            .find(|g| g.id == id)
            .map_or_else(|| format!("game #{id}"), |g| g.title.clone())
    };

    println!("== Library ({})", lib.kind);
    let first = lib.sessions.iter().map(|s| s.started_at).min();
    let last = lib.sessions.iter().map(|s| s.ended_at()).max();
    println!(
        "{} visible, {} available, {} favourites, {} with genres",
        count(lib.games.len(), "game"),
        lib.games.iter().filter(|g| g.available).count(),
        lib.games.iter().filter(|g| g.favourite).count(),
        lib.games.iter().filter(|g| !g.genres.is_empty()).count(),
    );
    match (first, last) {
        (Some(a), Some(b)) => println!(
            "{} recorded, from {} to {}, {} in total",
            count(lib.sessions.len(), "dated session"),
            date(a, offset),
            date(b, offset),
            duration_text(lib.sessions.iter().map(|s| s.secs).sum())
        ),
        _ => println!("No dated sessions recorded."),
    }
    if list {
        let mut sorted = lib.sessions.clone();
        sorted.sort_by_key(|s| s.started_at);
        for s in &sorted {
            println!(
                "  {} {:02}:{:02} {:>6} s  #{} {}",
                date(s.started_at, offset),
                (s.started_at + offset).rem_euclid(86_400) / 3600,
                (s.started_at + offset).rem_euclid(3600) / 60,
                s.secs,
                s.game_id,
                title(s.game_id)
            );
        }
    }
    let undated = lib
        .games
        .iter()
        .filter(|g| g.total_secs > 0 && !lib.sessions.iter().any(|s| s.game_id == g.id))
        .count();
    println!(
        "{} with play time from other launchers but no dated sessions",
        count(undated, "game")
    );

    let r = recap(&lib.games, &lib.sessions, now, offset, None);
    println!("\n== Your week");
    println!("{}", r.headline());
    if r.has_history() {
        let w = &r.this_week;
        for (i, secs) in w.per_day.iter().enumerate() {
            let day = w.first_day + i as i64;
            let bar = "#".repeat(((*secs + 900) / 1800) as usize);
            println!(
                "  {:<9} {:>12}  {bar}",
                weekday(day),
                if *secs > 0 {
                    duration_text(*secs)
                } else {
                    "-".into()
                }
            );
        }
        for g in w.games.iter().take(3) {
            println!(
                "  top: {} - {} ({})",
                title(g.game_id),
                duration_text(g.secs),
                count(g.sessions, "session")
            );
        }
        match &r.previous {
            None => println!("  The week before: not recorded, so no comparison."),
            Some(p) if p.partial => println!(
                "  The week before: only partly recorded ({}), so no comparison.",
                duration_text(p.total_secs)
            ),
            Some(p) => println!("  The week before: {}", duration_text(p.total_secs)),
        }
        for h in &r.highlights {
            println!("  * {}", h.text(&title));
        }
    }

    #[cfg(windows)]
    if let Some(secs) = watch {
        watch_for(&lib, secs, &exclude);
    }
    #[cfg(not(windows))]
    let _ = watch;
}

#[cfg(windows)]
fn cpu_ms() -> u64 {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut c, mut e, mut k, mut u) = (zero, zero, zero, zero);
    // SAFETY: pseudo-handle of this process and four writable FILETIMEs.
    unsafe { GetProcessTimes(GetCurrentProcess(), &mut c, &mut e, &mut k, &mut u) };
    let t = |f: FILETIME| (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
    (t(k) + t(u)) / 10_000
}

#[cfg(windows)]
fn watch_for(lib: &Library, secs: u64, exclude: &[i64]) {
    use playtime::tracker::{Config, Tracker, WatchGame};
    use std::collections::BTreeMap;
    let mut by_game: BTreeMap<i64, Vec<PathBuf>> = BTreeMap::new();
    for (id, dir) in lib.dirs.iter().filter(|(id, _)| !exclude.contains(id)) {
        by_game.entry(*id).or_default().push(dir.clone());
    }
    let games: Vec<WatchGame> = by_game
        .into_iter()
        .map(|(game_id, dirs)| WatchGame {
            game_id,
            dirs,
            exes: vec![],
        })
        .collect();
    println!(
        "\n== Watching {} for {secs} s (default intervals)",
        count(games.len(), "game")
    );
    let cpu_before = cpu_ms();
    let started = std::time::Instant::now();
    let (tracker, rx) = Tracker::start(Config::default(), games).expect("start tracker");
    let deadline = started + std::time::Duration::from_secs(secs);
    let mut warm = None;
    while let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) {
        if let Ok(e) = rx.recv_timeout(left.min(std::time::Duration::from_secs(1))) {
            let id = match e {
                playtime::Event::Started { game_id, .. }
                | playtime::Event::LaunchTimedOut { game_id } => game_id,
                playtime::Event::Ended(r) => r.game_id,
            };
            let name = lib
                .games
                .iter()
                .find(|g| g.id == id)
                .map(|g| g.title.as_str());
            println!("  event: {e:?} ({})", name.unwrap_or("?"));
        }
        if warm.is_none() && started.elapsed().as_secs() >= 15 {
            warm = Some((cpu_ms(), std::time::Instant::now()));
        }
    }
    let running = tracker.running();
    tracker.stop();
    let used = cpu_ms() - cpu_before;
    let wall = started.elapsed().as_millis() as u64;
    if let Some((cpu, at)) = warm {
        let (c, w) = (cpu_ms() - cpu, at.elapsed().as_millis() as u64);
        println!(
            "  after the first 15 s: {c} ms CPU over {w} ms ({:.3}% of one core)",
            c as f64 * 100.0 / w.max(1) as f64
        );
    }
    println!(
        "  running at the end: {:?}; CPU time used: {used} ms over {wall} ms ({:.3}% of one core)",
        running,
        used as f64 * 100.0 / wall.max(1) as f64
    );
}
