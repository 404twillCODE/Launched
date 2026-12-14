//! The data the recap works from, and small time helpers.

/// Seconds in a day.
pub const DAY: i64 = 86_400;

/// Sessions shorter than this are start-up blips (a launcher that closed straight away,
/// a crash on load) and are not worth storing.
pub const MIN_SESSION_SECS: i64 = 10;

/// What the recap needs to know about a game. Everything comes from the
/// host's library; nothing here is guessed.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Game {
    pub id: i64,
    pub title: String,
    pub favourite: bool,
    /// Genres as stored (may be empty when no metadata was found).
    pub genres: Vec<String>,
    /// All play time known for the game, including undated totals reported by other
    /// launchers. Used to tell "never played" from "played before Launched recorded it".
    pub total_secs: i64,
    /// Last time the game was played or started, from any source.
    pub last_played: Option<i64>,
    /// When the game entered the library.
    pub added_at: Option<i64>,
    /// Whether it can be started right now (files present, drive connected).
    pub available: bool,
}

/// One dated play session. `secs` is time actually played: the tracker splits sessions
/// at sleep and hibernation, so a session never spans time the PC was asleep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Session {
    pub game_id: i64,
    /// Unix seconds (UTC).
    pub started_at: i64,
    pub secs: i64,
}

impl Session {
    pub fn ended_at(&self) -> i64 {
        self.started_at + self.secs.max(0)
    }
}

/// Gaps up to this long between two sessions of the same game count as one sitting
/// (a launcher restarting the game, a quick crash and relaunch).
pub const SITTING_GAP_SECS: i64 = 300;

/// Merges sessions of the same game that overlap, or are separated by at most
/// `join_gap` seconds. With `join_gap` 0 this only removes double counting (older
/// trackers could record the same play more than once); the merged session spans from
/// the first start to the last end. Output is sorted by start, then game.
pub fn merge_sessions(sessions: &[Session], join_gap: i64) -> Vec<Session> {
    let mut sorted: Vec<Session> = sessions.iter().copied().filter(|s| s.secs > 0).collect();
    sorted.sort_by_key(|s| (s.game_id, s.started_at));
    let mut out: Vec<Session> = Vec::with_capacity(sorted.len());
    for s in sorted {
        if let Some(last) = out.last_mut() {
            if last.game_id == s.game_id && s.started_at <= last.ended_at() + join_gap {
                let end = last.ended_at().max(s.ended_at());
                last.secs = end - last.started_at;
                continue;
            }
        }
        out.push(s);
    }
    out.sort_by_key(|s| (s.started_at, s.game_id));
    out
}

/// Days since 1970 in the user's time zone (`offset` seconds east of UTC).
pub fn local_day(ts: i64, offset: i64) -> i64 {
    (ts + offset).div_euclid(DAY)
}

/// The Unix time at which local day `day` begins.
pub fn day_start(day: i64, offset: i64) -> i64 {
    day * DAY - offset
}

/// "45 min", "1 h 20 min", "12 h". Under a minute reads "under a minute".
pub fn duration_text(secs: i64) -> String {
    let mins = (secs.max(0) + 30) / 60;
    if secs < 60 {
        return "under a minute".into();
    }
    let (h, m) = (mins / 60, mins % 60);
    match (h, m) {
        (0, m) => format!("{m} min"),
        (h, 0) => format!("{h} h"),
        (h, m) if h >= 10 => format!("{} h", h + i64::from(m >= 30)),
        (h, m) => format!("{h} h {m} min"),
    }
}

/// "today", "yesterday", "5 days ago", "3 weeks ago", "4 months ago", "2 years ago".
pub fn ago_text(days: i64) -> String {
    match days {
        i64::MIN..=0 => "today".into(),
        1 => "yesterday".into(),
        2..=13 => format!("{days} days ago"),
        14..=59 => format!("{} weeks ago", days / 7),
        60..=729 => format!("{} months ago", days / 30),
        _ => format!("{} years ago", days / 365),
    }
}

/// Plural helper: `count(3, "session")` is "3 sessions".
pub fn count(n: usize, word: &str) -> String {
    if n == 1 {
        format!("1 {word}")
    } else {
        format!("{n} {word}s")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_follow_the_time_zone() {
        // 23:30 UTC is the next day one hour east of UTC
        let ts = 10 * DAY + 23 * 3600 + 1800;
        assert_eq!(local_day(ts, 0), 10);
        assert_eq!(local_day(ts, 3600), 11);
        assert_eq!(local_day(-1, 0), -1);
        assert_eq!(day_start(11, 3600), 11 * DAY - 3600);
    }

    #[test]
    fn duplicates_and_short_gaps_merge() {
        let s = |game_id, started_at, secs| Session {
            game_id,
            started_at,
            secs,
        };
        let raw = [
            s(1, 1000, 500),
            s(1, 1000, 490), // recorded twice
            s(1, 1600, 100), // 100 s after the first ended
            s(2, 1000, 50),  // another game at the same time stays apart
            s(1, 5000, 0),   // empty
        ];
        assert_eq!(
            merge_sessions(&raw, 0),
            vec![s(1, 1000, 500), s(2, 1000, 50), s(1, 1600, 100)]
        );
        assert_eq!(
            merge_sessions(&raw, SITTING_GAP_SECS),
            vec![s(1, 1000, 700), s(2, 1000, 50)]
        );
    }

    #[test]
    fn durations_read_naturally() {
        assert_eq!(duration_text(20), "under a minute");
        assert_eq!(duration_text(45 * 60), "45 min");
        assert_eq!(duration_text(80 * 60), "1 h 20 min");
        assert_eq!(duration_text(2 * 3600), "2 h");
        assert_eq!(duration_text(12 * 3600 + 40 * 60), "13 h");
        assert_eq!(ago_text(1), "yesterday");
        assert_eq!(ago_text(20), "2 weeks ago");
        assert_eq!(ago_text(100), "3 months ago");
    }
}
