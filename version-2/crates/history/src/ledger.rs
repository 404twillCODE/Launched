//! Stored per-game source rows, idempotent merging, and the per-game view.
//!
//! One row per (game, platform, origin). Re-reading a launcher or re-importing the same
//! file never adds time again: totals and dates only move forward (the larger value wins).
//! Launched's own recorded sessions are not stored here and are never summed with these.

use crate::matching::Matched;
use crate::model::Origin;
use crate::platform::Platform;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One stored row. Suggested table:
///
/// ```sql
/// CREATE TABLE launcher_history (
///     game_id     INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
///     platform    TEXT    NOT NULL,              -- Platform::as_str()
///     origin      TEXT    NOT NULL,              -- 'launcher' | 'file'
///     seconds     INTEGER CHECK (seconds >= 0),  -- NULL = not reported
///     last_played INTEGER,                       -- Unix seconds, NULL = not reported
///     observed_at INTEGER NOT NULL DEFAULT 0,    -- when the source refreshed it
///     PRIMARY KEY (game_id, platform, origin)
/// );
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceRow {
    pub game_id: i64,
    pub platform: Platform,
    pub origin: Origin,
    pub seconds: Option<u64>,
    pub last_played: Option<i64>,
    pub observed_at: i64,
}

impl SourceRow {
    fn key(&self) -> (i64, Platform, Origin) {
        (self.game_id, self.platform, self.origin)
    }
}

/// Folds matched records into the stored rows. Returns the rows that are new or changed,
/// which is exactly what the host needs to upsert; an unchanged re-sync returns nothing.
pub fn merge(stored: &[SourceRow], matched: &[Matched]) -> Vec<SourceRow> {
    let mut rows: BTreeMap<(i64, Platform, Origin), SourceRow> =
        stored.iter().map(|r| (r.key(), r.clone())).collect();
    let mut changed: BTreeMap<(i64, Platform, Origin), ()> = BTreeMap::new();
    for m in matched {
        let o = &m.observation;
        if !o.has_history() {
            continue;
        }
        let key = (m.game_id, o.platform, o.origin);
        let row = rows.entry(key).or_insert_with(|| SourceRow {
            game_id: m.game_id,
            platform: o.platform,
            origin: o.origin,
            seconds: None,
            last_played: None,
            observed_at: 0,
        });
        let before = row.clone();
        row.seconds = row.seconds.max(o.seconds);
        row.last_played = row.last_played.max(o.last_played);
        row.observed_at = row.observed_at.max(o.observed_at.max(0));
        let is_new = !stored.iter().any(|s| s.key() == key);
        if is_new || *row != before {
            changed.insert(key, ());
        }
    }
    changed
        .into_keys()
        .filter_map(|k| rows.remove(&k))
        .collect()
}

/// Where the latest play date comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum LastPlayedFrom {
    /// Launched's own recorded sessions.
    Recorded,
    Source {
        platform: Platform,
        origin: Origin,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SourceView {
    pub platform: Platform,
    pub label: &'static str,
    pub origin: Origin,
    pub seconds: Option<u64>,
    pub last_played: Option<i64>,
    pub observed_at: i64,
}

/// Everything Game Details shows about time played.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct GameHistory {
    /// Time Launched recorded itself, from its own sessions.
    pub recorded_secs: u64,
    /// Each launcher and imported file separately, largest total first.
    pub sources: Vec<SourceView>,
    /// The largest single source total. Sources often overlap (the same hours seen by two
    /// services), so they are never added together.
    pub launcher_secs: Option<u64>,
    /// Latest play date from recorded sessions or any source.
    pub last_played: Option<i64>,
    pub last_played_from: Option<LastPlayedFrom>,
}

impl GameHistory {
    /// One number for sorting and tiles without double counting: the larger of the recorded
    /// time and the largest source total.
    pub fn headline_secs(&self) -> u64 {
        self.recorded_secs.max(self.launcher_secs.unwrap_or(0))
    }
}

/// Builds the per-game view from that game's stored rows and its recorded sessions.
pub fn summarize(
    rows: &[SourceRow],
    recorded_secs: u64,
    recorded_last_played: Option<i64>,
) -> GameHistory {
    let mut sources: Vec<SourceView> = rows
        .iter()
        .filter(|r| r.seconds.is_some() || r.last_played.is_some())
        .map(|r| SourceView {
            platform: r.platform,
            label: r.platform.label(),
            origin: r.origin,
            seconds: r.seconds,
            last_played: r.last_played,
            observed_at: r.observed_at,
        })
        .collect();
    sources.sort_by(|a, b| {
        b.seconds
            .cmp(&a.seconds)
            .then(b.last_played.cmp(&a.last_played))
            .then(a.platform.cmp(&b.platform))
            .then(a.origin.cmp(&b.origin))
    });
    let launcher_secs = sources.iter().filter_map(|s| s.seconds).max();
    let mut last_played = recorded_last_played;
    let mut last_played_from = recorded_last_played.map(|_| LastPlayedFrom::Recorded);
    for s in &sources {
        if let Some(t) = s.last_played {
            if last_played.is_none_or(|cur| t > cur) {
                last_played = Some(t);
                last_played_from = Some(LastPlayedFrom::Source {
                    platform: s.platform,
                    origin: s.origin,
                });
            }
        }
    }
    GameHistory {
        recorded_secs,
        sources,
        launcher_secs,
        last_played,
        last_played_from,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matching::MatchedBy;
    use crate::model::Observation;

    fn m(game: i64, p: Platform, origin: Origin, secs: Option<u64>, last: Option<i64>) -> Matched {
        let mut o = Observation::new(p, origin);
        o.seconds = secs;
        o.last_played = last;
        o.observed_at = 100;
        Matched {
            game_id: game,
            by: MatchedBy::Id,
            observation: o,
        }
    }

    #[test]
    fn merging_is_idempotent_and_never_adds() {
        let batch = vec![
            m(1, Platform::Epic, Origin::Launcher, Some(7200), None),
            m(
                1,
                Platform::Xbox,
                Origin::File,
                Some(5400),
                Some(1_700_000_000),
            ),
        ];
        let first = merge(&[], &batch);
        assert_eq!(first.len(), 2);
        assert!(merge(&first, &batch).is_empty(), "re-sync changes nothing");
        // a smaller later reading does not lower the stored total
        let lower = merge(
            &first,
            &[m(1, Platform::Epic, Origin::Launcher, Some(60), None)],
        );
        assert!(lower.is_empty());
        let higher = merge(
            &first,
            &[m(1, Platform::Epic, Origin::Launcher, Some(9000), None)],
        );
        assert_eq!(higher[0].seconds, Some(9000));
        // the same platform from a file is a separate row, not a replacement
        let file = merge(&first, &[m(1, Platform::Epic, Origin::File, Some(1), None)]);
        assert_eq!(file.len(), 1);
        assert_eq!(file[0].origin, Origin::File);
    }

    #[test]
    fn summary_keeps_recorded_time_separate() {
        let rows = merge(
            &[],
            &[
                m(1, Platform::Epic, Origin::Launcher, Some(7200), None),
                m(
                    1,
                    Platform::Steam,
                    Origin::Launcher,
                    Some(3600),
                    Some(1_700_000_500),
                ),
                m(1, Platform::Gog, Origin::Launcher, None, None),
            ],
        );
        let h = summarize(&rows, 600, Some(1_700_000_000));
        assert_eq!(h.recorded_secs, 600);
        assert_eq!(h.launcher_secs, Some(7200));
        assert_eq!(h.headline_secs(), 7200);
        assert_eq!(
            h.sources.len(),
            2,
            "a row with nothing reported is not shown"
        );
        assert_eq!(h.sources[0].platform, Platform::Epic);
        assert_eq!(h.last_played, Some(1_700_000_500));
        assert_eq!(
            h.last_played_from,
            Some(LastPlayedFrom::Source {
                platform: Platform::Steam,
                origin: Origin::Launcher
            })
        );
        let none = summarize(&[], 0, None);
        assert_eq!(none.launcher_secs, None);
        assert_eq!(none.last_played, None);
    }
}
