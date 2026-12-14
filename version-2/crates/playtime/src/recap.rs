//! "Your week": the last 7 days against the 7 before, from recorded sessions only.
//!
//! Every number comes from dated sessions. Undated launcher totals are never spread over
//! days. When history does not reach back far enough, the comparison is missing (or
//! marked partial) instead of showing zero.

use crate::model::{
    count, day_start, duration_text, local_day, merge_sessions, Game, Session, DAY,
};
use std::collections::{BTreeSet, HashMap};

/// Play time of one game inside a window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameTime {
    pub game_id: i64,
    pub secs: i64,
    /// Sessions that overlap the window.
    pub sessions: usize,
}

/// Seven local days.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Week {
    /// Unix time the first day starts.
    pub start: i64,
    /// Unix time the window ends (now, for the current week).
    pub end: i64,
    /// Local day number (days since 1970) of the first day; see [`weekday`].
    pub first_day: i64,
    pub total_secs: i64,
    pub sessions: usize,
    /// Seconds played on each day, oldest first. Sessions over midnight are split.
    pub per_day: [i64; 7],
    pub days_played: usize,
    /// Games by time played, most first; ties by id.
    pub games: Vec<GameTime>,
    /// Recording began during this window: days before that are unknown, not empty.
    pub partial: bool,
}

/// Something worth pointing out, only ever derived from recorded sessions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Highlight {
    /// The two weeks compared. Only produced when the week before is fully recorded.
    Change {
        this_secs: i64,
        previous_secs: i64,
    },
    /// The first session Launched has ever recorded for the game is this week, history
    /// reaches back before the week, and no other launcher reported time for it either.
    FirstPlay {
        game_id: i64,
        secs: i64,
    },
    /// Played this week after at least 30 days without a recorded session.
    Returned {
        game_id: i64,
        gap_days: i64,
    },
    /// Days played in a row, ending today or yesterday (3 or more).
    Streak {
        days: usize,
    },
    LongestSession {
        game_id: i64,
        secs: i64,
        day: i64,
    },
    BusiestDay {
        day: i64,
        secs: i64,
    },
    /// One game took most of the week (at least 60% and two or more games played).
    MostlyOne {
        game_id: i64,
        percent: i64,
    },
}

/// Weekday name for a local day number.
pub fn weekday(day: i64) -> &'static str {
    // 1970-01-01 was a Thursday
    const NAMES: [&str; 7] = [
        "Monday",
        "Tuesday",
        "Wednesday",
        "Thursday",
        "Friday",
        "Saturday",
        "Sunday",
    ];
    NAMES[(day + 3).rem_euclid(7) as usize]
}

impl Highlight {
    /// One sentence for the screen. `title` maps a game id to its display name.
    pub fn text(&self, title: &dyn Fn(i64) -> String) -> String {
        match self {
            Highlight::Change {
                this_secs,
                previous_secs,
            } => {
                let diff = this_secs - previous_secs;
                if *previous_secs == 0 {
                    "Nothing was recorded the week before.".into()
                } else if *this_secs == 0 {
                    format!(
                        "No play this week, after {} the week before.",
                        duration_text(*previous_secs)
                    )
                } else if diff.abs() * 10 <= *previous_secs {
                    "About the same as the week before.".into()
                } else if diff > 0 {
                    format!("{} more than the week before.", duration_text(diff))
                } else {
                    format!("{} less than the week before.", duration_text(-diff))
                }
            }
            Highlight::FirstPlay { game_id, secs } => format!(
                "First time playing {}: {} so far.",
                title(*game_id),
                duration_text(*secs)
            ),
            Highlight::Returned { game_id, gap_days } => {
                format!("Back to {} after {gap_days} days.", title(*game_id))
            }
            Highlight::Streak { days } => format!("Played {days} days in a row."),
            Highlight::LongestSession { game_id, secs, day } => format!(
                "Longest session: {} of {} on {}.",
                duration_text(*secs),
                title(*game_id),
                weekday(*day)
            ),
            Highlight::BusiestDay { day, secs } => {
                format!("Busiest day: {} ({}).", weekday(*day), duration_text(*secs))
            }
            Highlight::MostlyOne { game_id, percent } => {
                format!("{} took {percent}% of your play time.", title(*game_id))
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recap {
    /// The earliest moment anything was recorded (first session or the start of
    /// tracking). `None` means nothing was ever recorded: show that, not zeros.
    pub recorded_since: Option<i64>,
    /// Today and the 6 days before it.
    pub this_week: Week,
    /// The 7 days before that. `None` when recording began after they ended.
    pub previous: Option<Week>,
    /// Most interesting first.
    pub highlights: Vec<Highlight>,
}

impl Recap {
    pub fn has_history(&self) -> bool {
        self.recorded_since.is_some()
    }

    /// A one-line summary of the week, honest about missing history.
    pub fn headline(&self) -> String {
        let w = &self.this_week;
        let Some(since) = self.recorded_since else {
            return "No play recorded yet. Launched starts counting when you play.".into();
        };
        if w.total_secs == 0 {
            return if w.partial {
                "Nothing recorded since Launched started counting.".into()
            } else {
                "No play recorded in the last 7 days.".into()
            };
        }
        let mut line = format!(
            "{} over {} ({}).",
            duration_text(w.total_secs),
            count(w.days_played, "day"),
            count(w.games.len(), "game")
        );
        if w.partial {
            let days = (w.end - since).max(0) / DAY + 1;
            line.push_str(&format!(
                " Recorded for the last {} only.",
                count(days as usize, "day")
            ));
        }
        line
    }
}

fn empty_week(first_day: i64, offset: i64, end: i64) -> Week {
    Week {
        start: day_start(first_day, offset),
        end,
        first_day,
        total_secs: 0,
        sessions: 0,
        per_day: [0; 7],
        days_played: 0,
        games: Vec::new(),
        partial: false,
    }
}

fn fill_week(week: &mut Week, sessions: &[Session], offset: i64) {
    let mut by_game: HashMap<i64, GameTime> = HashMap::new();
    for s in sessions {
        let (lo, hi) = (s.started_at.max(week.start), s.ended_at().min(week.end));
        if hi <= lo {
            continue;
        }
        week.sessions += 1;
        let g = by_game.entry(s.game_id).or_insert(GameTime {
            game_id: s.game_id,
            secs: 0,
            sessions: 0,
        });
        g.sessions += 1;
        g.secs += hi - lo;
        // split over local midnights
        let mut t = lo;
        while t < hi {
            let day = local_day(t, offset);
            let next = day_start(day + 1, offset).min(hi);
            let ix = (day - week.first_day).clamp(0, 6) as usize;
            week.per_day[ix] += next - t;
            t = next;
        }
    }
    week.total_secs = week.per_day.iter().sum();
    week.days_played = week.per_day.iter().filter(|s| **s > 0).count();
    let mut games: Vec<GameTime> = by_game.into_values().collect();
    games.sort_by(|a, b| b.secs.cmp(&a.secs).then(a.game_id.cmp(&b.game_id)));
    week.games = games;
}

/// Builds the recap.
///
/// - `games`: the library, used only to check whether a game has play time from before
///   Launched recorded it (so "first time playing" is never claimed wrongly).
/// - `sessions`: every recorded session (any order). Include a running game as a session
///   that ends now if it should count.
/// - `now`: Unix seconds. `offset`: seconds east of UTC for day boundaries.
/// - `tracking_since`: when the host started recording, if known. History is taken to
///   start at the earlier of this and the first session.
pub fn recap(
    games: &[Game],
    sessions: &[Session],
    now: i64,
    offset: i64,
    tracking_since: Option<i64>,
) -> Recap {
    // overlapping copies of the same play must not be counted twice
    let sessions: Vec<Session> = merge_sessions(sessions, 0)
        .into_iter()
        .filter(|s| s.started_at <= now)
        .collect();
    let first = sessions.iter().map(|s| s.started_at).min();
    let recorded_since = match (first, tracking_since) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };
    let today = local_day(now, offset);
    let mut this_week = empty_week(today - 6, offset, now);
    fill_week(&mut this_week, &sessions, offset);
    let since = recorded_since.unwrap_or(i64::MAX);
    this_week.partial = since > this_week.start;

    let previous = (since < this_week.start).then(|| {
        let mut w = empty_week(today - 13, offset, this_week.start);
        fill_week(&mut w, &sessions, offset);
        w.partial = since > w.start;
        w
    });

    let mut highlights = Vec::new();
    if let Some(p) = previous.as_ref().filter(|p| !p.partial) {
        if this_week.total_secs > 0 || p.total_secs > 0 {
            highlights.push(Highlight::Change {
                this_secs: this_week.total_secs,
                previous_secs: p.total_secs,
            });
        }
    }

    let start = this_week.start;
    let mut recorded_total: HashMap<i64, i64> = HashMap::new();
    for s in &sessions {
        *recorded_total.entry(s.game_id).or_default() += s.secs;
    }
    let totals: HashMap<i64, i64> = games.iter().map(|g| (g.id, g.total_secs)).collect();
    for g in &this_week.games {
        let mut before = sessions
            .iter()
            .filter(|s| s.game_id == g.game_id && s.ended_at() <= start)
            .map(Session::ended_at)
            .max();
        let first_now = sessions
            .iter()
            .filter(|s| s.game_id == g.game_id && s.ended_at() > start)
            .map(|s| s.started_at.max(start))
            .min()
            .unwrap_or(start);
        // a session that straddles the window start counts as "before" for gaps
        if sessions
            .iter()
            .any(|s| s.game_id == g.game_id && s.started_at < start && s.ended_at() > start)
        {
            before = Some(start);
        }
        match before {
            None if since < start => {
                // no recorded play before the week; check other launchers' totals too
                let elsewhere = totals.get(&g.game_id).copied().unwrap_or(0)
                    - recorded_total.get(&g.game_id).copied().unwrap_or(0);
                if elsewhere <= 60 {
                    highlights.push(Highlight::FirstPlay {
                        game_id: g.game_id,
                        secs: g.secs,
                    });
                }
            }
            Some(b) if first_now - b >= 30 * DAY => highlights.push(Highlight::Returned {
                game_id: g.game_id,
                gap_days: (first_now - b) / DAY,
            }),
            _ => {}
        }
    }

    let played: BTreeSet<i64> = sessions
        .iter()
        .flat_map(|s| local_day(s.started_at, offset)..=local_day(s.ended_at(), offset))
        .filter(|d| *d <= today)
        .collect();
    let mut end = today;
    if !played.contains(&end) {
        end -= 1;
    }
    let mut streak = 0;
    while played.contains(&(end - streak as i64)) {
        streak += 1;
    }
    // the streak must lie inside recorded history to be claimed (it always does: it is
    // built from sessions), but needs 3 days to be interesting
    if streak >= 3 {
        highlights.push(Highlight::Streak { days: streak });
    }

    if this_week.sessions >= 2 {
        if let Some(s) = sessions
            .iter()
            .filter(|s| s.started_at >= start)
            .max_by(|a, b| a.secs.cmp(&b.secs).then(b.started_at.cmp(&a.started_at)))
        {
            highlights.push(Highlight::LongestSession {
                game_id: s.game_id,
                secs: s.secs,
                day: local_day(s.started_at, offset),
            });
        }
    }
    if this_week.days_played >= 2 {
        let (ix, secs) = this_week
            .per_day
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(&a.0)))
            .map(|(i, s)| (i, *s))
            .unwrap_or_default();
        highlights.push(Highlight::BusiestDay {
            day: this_week.first_day + ix as i64,
            secs,
        });
    }
    if this_week.games.len() >= 2 && this_week.total_secs > 0 {
        let top = &this_week.games[0];
        let percent = top.secs * 100 / this_week.total_secs;
        if percent >= 60 {
            highlights.push(Highlight::MostlyOne {
                game_id: top.game_id,
                percent,
            });
        }
    }

    Recap {
        recorded_since,
        this_week,
        previous,
        highlights,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: i64 = 3600;
    // a Monday at 00:00 UTC, far from 1970 so day maths is realistic
    const MON: i64 = 20_437 * DAY;

    fn s(game_id: i64, started_at: i64, secs: i64) -> Session {
        Session {
            game_id,
            started_at,
            secs,
        }
    }

    fn g(id: i64, total_secs: i64) -> Game {
        Game {
            id,
            title: format!("Game {id}"),
            total_secs,
            available: true,
            ..Game::default()
        }
    }

    #[test]
    fn monday_is_monday() {
        assert_eq!(weekday(20_437), "Monday");
    }

    #[test]
    fn no_history_says_so() {
        let r = recap(&[], &[], MON, 0, None);
        assert!(!r.has_history());
        assert!(r.previous.is_none());
        assert!(r.highlights.is_empty());
        assert!(r.headline().starts_with("No play recorded yet"));
    }

    #[test]
    fn history_starting_this_week_has_no_comparison() {
        let now = MON + 12 * H;
        let r = recap(&[g(1, 2 * H)], &[s(1, MON + 9 * H, 2 * H)], now, 0, None);
        assert!(r.this_week.partial);
        assert!(r.previous.is_none());
        assert!(!r
            .highlights
            .iter()
            .any(|h| matches!(h, Highlight::Change { .. } | Highlight::FirstPlay { .. })));
        assert!(r.headline().contains("Recorded for the last 1 day only"));
    }

    #[test]
    fn previous_week_partly_recorded_is_marked_and_not_compared() {
        let now = MON + 12 * H;
        let since = MON - 9 * DAY; // inside the week before
        let r = recap(&[], &[s(1, MON + H, H)], now, 0, Some(since));
        let p = r.previous.expect("previous week exists");
        assert!(p.partial);
        assert!(!r.this_week.partial);
        assert!(!r
            .highlights
            .iter()
            .any(|h| matches!(h, Highlight::Change { .. })));
    }

    #[test]
    fn weeks_compare_split_midnight_and_find_highlights() {
        let now = MON + 20 * H; // Monday evening
        let sessions = vec![
            // long ago: game 2, so it "returns" this week
            s(2, MON - 60 * DAY, H),
            // the week before: 3 h of game 1
            s(1, MON - 10 * DAY, 3 * H),
            // this week (Tuesday..Monday): game 1 across Friday midnight, game 2, game 3 new
            s(1, MON - 2 * DAY - H, 2 * H),
            s(2, MON - 3 * DAY + 10 * H, H / 2),
            s(3, MON + 18 * H, H),
            s(1, MON - DAY + 15 * H, 4 * H),
        ];
        let games = [g(1, 9 * H), g(2, 2 * H), g(3, H)];
        let r = recap(&games, &sessions, now, 0, None);
        let w = &r.this_week;
        assert_eq!(w.total_secs, 2 * H + H / 2 + H + 4 * H);
        assert_eq!(w.per_day[6], H); // today
        assert_eq!(w.per_day[5], 4 * H); // Sunday
        assert_eq!(w.per_day[4], H); // Saturday after midnight
        assert_eq!(w.per_day[3], H + H / 2); // Friday: before midnight plus game 2
        assert_eq!(w.days_played, 4);
        assert_eq!(w.games[0].game_id, 1);
        let p = r.previous.as_ref().unwrap();
        assert!(!p.partial);
        assert_eq!(p.total_secs, 3 * H);
        let hl = &r.highlights;
        assert!(hl.contains(&Highlight::Change {
            this_secs: w.total_secs,
            previous_secs: 3 * H
        }));
        assert!(hl.contains(&Highlight::FirstPlay {
            game_id: 3,
            secs: H
        }));
        assert!(hl
            .iter()
            .any(|h| matches!(h, Highlight::Returned { game_id: 2, gap_days } if *gap_days >= 30)));
        assert!(hl.contains(&Highlight::Streak { days: 4 }));
        assert!(hl.contains(&Highlight::LongestSession {
            game_id: 1,
            secs: 4 * H,
            day: 20_436
        }));
        let text = hl[0].text(&|id| format!("Game {id}"));
        assert_eq!(text, "4 h 30 min more than the week before.");
    }

    #[test]
    fn first_play_is_not_claimed_when_another_launcher_has_time() {
        let now = MON + 20 * H;
        let sessions = vec![s(1, MON - 30 * DAY, H), s(3, MON + H, H)];
        // game 3 has 50 hours reported by its own launcher
        let r = recap(&[g(1, H), g(3, 51 * H)], &sessions, now, 0, None);
        assert!(!r
            .highlights
            .iter()
            .any(|h| matches!(h, Highlight::FirstPlay { .. })));
    }

    #[test]
    fn the_same_play_recorded_twice_counts_once() {
        let now = MON + 20 * H;
        let sessions = [s(1, MON + H, 2 * H), s(1, MON + H + 5, 2 * H - 5)];
        let r = recap(&[], &sessions, now, 0, Some(MON - 30 * DAY));
        assert_eq!(r.this_week.total_secs, 2 * H);
        assert_eq!(r.this_week.sessions, 1);
    }

    #[test]
    fn quiet_week_with_history_reads_as_none_recorded() {
        let now = MON + 20 * H;
        let r = recap(
            &[],
            &[s(1, MON - 10 * DAY, H)],
            now,
            0,
            Some(MON - 20 * DAY),
        );
        assert_eq!(r.this_week.total_secs, 0);
        assert_eq!(r.headline(), "No play recorded in the last 7 days.");
        assert_eq!(
            r.highlights[0].text(&|_| String::new()),
            "No play this week, after 1 h the week before."
        );
    }
}
