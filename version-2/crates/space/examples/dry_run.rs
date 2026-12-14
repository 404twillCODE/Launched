//! Prints what uninstalling each game in a library would do, without doing any of it,
//! and (with `--sizes`) measures every game and prints the Free up space view.
//!
//! Point it at a *copy* of a library database (Launched 1 `library.db` or Launched 2
//! `launched-v2.db`); a live library file is refused.
//!
//! ```text
//! cargo run --example dry_run -- <copy-of-library.db> [--sizes]
//! ```

#[cfg(not(windows))]
fn main() {
    eprintln!("This example reads the Windows registry and only runs on Windows.");
}

#[cfg(windows)]
fn main() {
    if let Err(e) = windows_main::run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

#[cfg(windows)]
mod windows_main {
    use rusqlite::{Connection, OpenFlags};
    use space::size;
    use space::space::{drives, duplicates, suggest, Installed, Options};
    use space::uninstall::{plan, presence, Facts, GameRef, Plan, Presence, Probe};
    use space::{paths, system};
    use std::path::{Path, PathBuf};

    const SCHEMES: &[&str] = &[
        "steam",
        "com.epicgames.launcher",
        "uplay",
        "riotclient",
        "origin2",
        "eadesktop",
        "battlenet",
        "goggalaxy",
        "amazon-games",
        "itch",
        "rockstar",
    ];

    struct Row {
        id: i64,
        group: Option<i64>,
        game: GameRef,
        last_played: Option<i64>,
        added_at: Option<i64>,
        /// The size the library stored (not trusted; printed for comparison).
        stored_bytes: Option<i64>,
    }

    fn refuse_live(path: &Path) -> Result<(), String> {
        let Some(k) = paths::path_key(path) else {
            return Err("give a full local path to a copy of the library".into());
        };
        for var in ["APPDATA", "LOCALAPPDATA"] {
            if let Some(dir) = std::env::var_os(var).and_then(|d| paths::path_key(Path::new(&d))) {
                let live = ["stowaway", "launched"]
                    .iter()
                    .any(|name| paths::within(&k, &format!("{dir}\\{name}")));
                if live {
                    return Err("that looks like a live library; copy it elsewhere first".into());
                }
            }
        }
        Ok(())
    }

    fn read(conn: &Connection) -> rusqlite::Result<Vec<Row>> {
        let v1: bool = conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='installs'",
            [],
            |r| r.get::<_, i64>(0).map(|n| n > 0),
        )?;
        let sql = if v1 {
            "SELECT i.id, i.game_id, COALESCE(NULLIF(g.user_title,''), g.title), i.platform,
                    i.install_dir, i.launch_kind, i.launch_target, i.external_id, i.steam_appid,
                    g.last_played, g.added_at, i.size_bytes
             FROM installs i JOIN games g ON g.id = i.game_id
             WHERE i.status = 'confirmed' ORDER BY g.id, i.id"
        } else {
            "SELECT id, NULL, title, platform, install_dir, launch_kind, launch_target,
                    external_id, steam_appid, last_played, added_at, size_bytes
             FROM games WHERE present = 1 AND removed = 0 ORDER BY id"
        };
        let mut st = conn.prepare(sql)?;
        let rows = st.query_map([], |r| {
            Ok(Row {
                id: r.get(0)?,
                group: r.get(1)?,
                game: GameRef {
                    title: r.get(2)?,
                    platform: r.get(3)?,
                    install_dir: r
                        .get::<_, Option<String>>(4)?
                        .filter(|s| !s.trim().is_empty()),
                    launch_kind: r.get(5)?,
                    launch_target: r.get(6)?,
                    external_id: r
                        .get::<_, Option<String>>(7)?
                        .filter(|s| !s.trim().is_empty()),
                    steam_appid: r.get(8)?,
                },
                last_played: r.get::<_, Option<i64>>(9)?.filter(|&t| t > 0),
                added_at: r.get::<_, Option<i64>>(10)?.filter(|&t| t > 0),
                stored_bytes: r.get(11)?,
            })
        })?;
        rows.collect()
    }

    fn gib(b: u64) -> String {
        format!("{:.1} GiB", b as f64 / (1u64 << 30) as f64)
    }

    pub fn run() -> Result<(), String> {
        let mut args = std::env::args().skip(1);
        let db = PathBuf::from(
            args.next()
                .ok_or("usage: dry_run <copy-of-library.db> [--sizes]")?,
        );
        let sizes = args.any(|a| a == "--sizes");
        refuse_live(&db)?;
        let conn = Connection::open_with_flags(
            &db,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|e| e.to_string())?;
        let rows = read(&conn).map_err(|e| e.to_string())?;

        let entries = system::uninstall_entries();
        let handlers: Vec<system::LinkHandler> = SCHEMES
            .iter()
            .filter_map(|s| system::link_handler(s))
            .collect();
        println!("== This PC");
        println!(
            "uninstall entries: {} ({} live)",
            entries.len(),
            entries.iter().filter(|e| e.is_live()).count()
        );
        for s in SCHEMES {
            match handlers.iter().find(|h| h.scheme == *s) {
                Some(h) => println!("link handler {s}: {}", h.command),
                None => println!("link handler {s}: not registered"),
            }
        }
        let schemes: Vec<String> = handlers.iter().map(|h| h.scheme.clone()).collect();
        let launcher_dirs: Vec<String> = handlers
            .iter()
            .filter_map(|h| {
                h.program
                    .as_ref()
                    .and_then(|p| paths::path_key(p))
                    .and_then(|k| paths::parent(&k))
            })
            .collect();
        let system_dir = system::system_dir();
        let exists = |p: &Path| p.is_file();
        let connected = system::drives();
        let is_dir = |p: &Path| p.is_dir();
        let is_file = |p: &Path| p.is_file();
        let pkg = |f: &str| system::package_installed(f);
        let probe = Probe {
            entries: &entries,
            drives: &connected,
            is_dir: &is_dir,
            is_file: &is_file,
            package_installed: &pkg,
        };

        println!("\n== Uninstall plans (nothing is run)");
        let mut tally: std::collections::BTreeMap<String, usize> = Default::default();
        let mut uninstallable = std::collections::HashSet::new();
        for r in &rows {
            // other games' places (folders, or emulated games' files); installs of this
            // same game do not count
            let others: Vec<String> = rows
                .iter()
                .filter(|o| o.id != r.id && (r.group.is_none() || o.group != r.group))
                .filter_map(|o| o.game.space_path().and_then(|p| paths::path_key(&p)))
                .collect();
            let facts = Facts {
                entries: &entries,
                link_schemes: &schemes,
                launcher_dirs: &launcher_dirs,
                other_folders: &others,
                system_dir: &system_dir,
                exists: &exists,
            };
            let p = plan(&r.game, &facts);
            if !matches!(p, Plan::RemoveFromLaunched { .. }) {
                uninstallable.insert(r.id);
            }
            let state = presence(&r.game, &p, &probe);
            let kind = match &p {
                Plan::Run { found, .. } => format!("run ({found:?})"),
                Plan::OpenLink { .. } => "open link".into(),
                Plan::InstalledApps { .. } => "installed apps".into(),
                Plan::RemoveFromLaunched { .. } => "remove from launched".into(),
            };
            *tally
                .entry(format!("{:<10} {kind}", r.game.platform))
                .or_default() += 1;
            let state = match state {
                Presence::Installed => "installed".to_string(),
                other => format!("{other:?}"),
            };
            println!(
                "[{:<10}] {} [{state}]\n    {}",
                r.game.platform,
                r.game.title,
                p.describe(&r.game.title)
            );
        }
        println!("\n== Plans by platform");
        for (k, n) in tally {
            println!("{n:>4}  {k}");
        }

        if !sizes {
            println!("\n(run with --sizes to measure every game and show the Free up space view)");
            return Ok(());
        }
        println!("\n== Measuring (background priority)");
        let started = std::time::Instant::now();
        let jobs: Vec<size::Job> = rows
            .iter()
            .filter_map(|r| {
                r.game.space_path().map(|p| size::Job {
                    id: r.id,
                    path: size::real_location(&p),
                })
            })
            .collect();
        let (tx, rx) = std::sync::mpsc::channel();
        let sizer = size::Sizer::spawn(jobs, move |d| {
            let _ = tx.send(d);
        })
        .map_err(|e| e.to_string())?;
        let mut measured = std::collections::HashMap::new();
        let mut errors = 0;
        let mut partial = 0;
        for d in rx {
            match &d.result {
                Ok(m) => {
                    if !m.complete() {
                        partial += 1;
                    }
                    measured.insert(d.id, (d.path.clone(), *m));
                }
                Err(_) => errors += 1,
            }
        }
        sizer.join();
        println!(
            "measured {} in {:.1}s ({partial} partly unreadable, {errors} not measured)",
            measured.len(),
            started.elapsed().as_secs_f64()
        );
        let installed: Vec<Installed> = rows
            .iter()
            .map(|r| {
                let m = measured.get(&r.id);
                Installed {
                    id: r.id,
                    title: r.game.title.clone(),
                    platform: r.game.platform.clone(),
                    path: m.map(|(p, _)| p.clone()),
                    bytes: m.map(|(_, m)| m.bytes),
                    complete: m.is_some_and(|(_, m)| m.complete()),
                    last_played: r.last_played,
                    added_at: r.added_at,
                    group: r.group,
                    uninstallable: uninstallable.contains(&r.id),
                }
            })
            .collect();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or_default();
        let s = suggest(&installed, &Options::new(now));
        println!("\n== Measured vs stored (largest 8)");
        let mut big: Vec<&Row> = rows
            .iter()
            .filter(|r| measured.contains_key(&r.id))
            .collect();
        big.sort_by_key(|r| std::cmp::Reverse(measured[&r.id].1.bytes));
        for r in big.iter().take(8) {
            let (path, m) = &measured[&r.id];
            println!(
                "{:>10} measured, {:>10} stored  [{}] on {}",
                gib(m.bytes),
                r.stored_bytes
                    .and_then(|b| u64::try_from(b).ok())
                    .map(gib)
                    .unwrap_or("?".into()),
                r.game.platform,
                path.to_string_lossy().chars().next().unwrap_or('?'),
            );
        }
        println!("\n== Suggestions (unplayed 60+ days or no play recorded, 1 GiB+; * = remove from Launched only)");
        for x in s.iter().take(30) {
            let idle = match (x.never_played, x.idle_days) {
                (true, Some(d)) => format!("no play recorded, added {d} days ago"),
                (_, Some(d)) => format!("last played {d} days ago"),
                _ => "no dates".into(),
            };
            println!(
                "{:>10}{}{} {}:  {} [{}] ({idle})",
                gib(x.bytes),
                if x.partial { "+" } else { " " },
                if x.uninstallable { " " } else { "*" },
                x.drive.unwrap_or('?'),
                x.title,
                x.platform
            );
        }
        println!("\n== Drives");
        for d in drives(&installed, &s, &system::disks()) {
            println!(
                "{}:  free {} of {}; games {} in {} folders{}; suggested {} ({} games)",
                d.letter,
                d.free.map(gib).unwrap_or("?".into()),
                d.total.map(gib).unwrap_or("?".into()),
                gib(d.games_bytes),
                d.games,
                if d.partial {
                    " (some sizes unknown)"
                } else {
                    ""
                },
                gib(d.suggested_bytes),
                d.suggested
            );
        }
        println!("\n== Installed twice");
        let dups = duplicates(&installed);
        if dups.is_empty() {
            println!("none");
        }
        for d in dups {
            println!("{}", d.title);
            for c in d.copies {
                println!(
                    "    {} on {}: {}",
                    c.platform,
                    c.drive.unwrap_or('?'),
                    c.bytes.map(gib).unwrap_or("?".into())
                );
            }
        }
        Ok(())
    }
}
