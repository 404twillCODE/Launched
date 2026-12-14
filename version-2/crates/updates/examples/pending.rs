//! Lists the updates waiting on this PC, per launcher.
//!
//!     cargo run --example pending
//!
//! Reads launcher files only. Opens nothing: for each pending game it prints
//! what the update button would open.

use std::time::{SystemTime, UNIX_EPOCH};

use launched_updates::{scan, HandOff, HandOffTarget, PlatformStatus, UpdateState};

fn utc(t: SystemTime) -> String {
    let secs = match t.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs() as i64),
    };
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02} UTC",
        rem / 3600,
        rem % 3600 / 60
    )
}

fn age(t: SystemTime) -> String {
    match SystemTime::now().duration_since(t) {
        Ok(d) if d.as_secs() < 3600 => format!("{} min ago", d.as_secs() / 60),
        Ok(d) if d.as_secs() < 86_400 => format!("{} h ago", d.as_secs() / 3600),
        Ok(d) => format!("{} days ago", d.as_secs() / 86_400),
        Err(_) => "in the future".into(),
    }
}

fn size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{bytes} B")
    } else {
        format!("{v:.1} {}", UNITS[i])
    }
}

fn describe(h: &HandOff) -> String {
    let what = match &h.target {
        HandOffTarget::Uri(u) => u.clone(),
        HandOffTarget::Program { path, args } => {
            let mut s = format!("\"{}\"", path.display());
            for a in args {
                s.push(' ');
                s.push_str(a);
            }
            s
        }
    };
    let tested = if h.verified { "tested" } else { "untested" };
    format!("{what} ({:?}, {tested}, not opened)", h.effect)
}

fn main() {
    let report = scan();
    let mut total = 0usize;
    for p in &report.platforms {
        let name = p.platform.display_name();
        match &p.status {
            PlatformStatus::NotInstalled => println!("{name}: not installed"),
            PlatformStatus::CannotCheck {
                reason,
                open_launcher,
            } => {
                println!("{name}: cannot check. {reason}");
                if let Some(h) = open_launcher {
                    println!("    open: {}", describe(h));
                }
            }
            PlatformStatus::Checked {
                as_of,
                launcher_running,
                games,
            } => {
                let pending: Vec<_> = games.iter().filter(|g| g.is_pending()).collect();
                let unreadable = games
                    .iter()
                    .filter(|g| matches!(g.state, UpdateState::CannotCheck { .. }))
                    .count();
                let freshness = match (launcher_running, as_of) {
                    (Some(true), _) => "running now, records are live".to_string(),
                    (_, Some(t)) => format!("records as of {} ({})", utc(*t), age(*t)),
                    (_, None) => "record time unknown".to_string(),
                };
                println!(
                    "{name}: {} of {} installed games have an update waiting; {freshness}",
                    pending.len(),
                    games.len()
                );
                if unreadable > 0 {
                    println!("    {unreadable} game record(s) could not be read");
                }
                for g in pending {
                    total += 1;
                    let UpdateState::Pending(u) = &g.state else {
                        continue;
                    };
                    let mut line = format!("  - {} [{}]", g.name, g.id);
                    if let Some(b) = u.download_bytes {
                        line.push_str(&format!(", {} to download", size(b)));
                    }
                    if let (Some(from), Some(to)) = (u.installed_build, u.target_build) {
                        line.push_str(&format!(", build {from} -> {to}"));
                    }
                    if let Some(t) = u.scheduled_for {
                        if u.overdue(*as_of) {
                            line.push_str(&format!(
                                ", HELD: Steam passed its planned time {} without updating",
                                utc(t)
                            ));
                        } else {
                            line.push_str(&format!(", auto-update planned {}", utc(t)));
                        }
                    }
                    if let Some(t) = u.recorded_at {
                        line.push_str(&format!(", recorded {}", utc(t)));
                    }
                    println!("{line}");
                    if let Some(h) = &g.hand_off {
                        println!("      update button: {}", describe(h));
                    }
                }
            }
        }
    }
    println!("\n{total} update(s) waiting in total.");
}
