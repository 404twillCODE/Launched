//! GOG Galaxy 2.0: `%PROGRAMDATA%\GOG.com\Galaxy\storage\galaxy-2.0.db`.
//!
//! - `GameTimes(releaseKey, minutesInGame)`: total minutes per release key.
//! - `LastPlayedDates(gameReleaseKey, lastPlayedDate)`: last-played date, when present.
//! - `GamePieces` with `GamePieceTypes.type = 'title'`: `{"title": "..."}`, when present.
//!
//! A release key is `<integration>_<id>`, for example `gog_1207658924` or `steam_620`.
//! Records from other integrations keep their own platform; unknown integrations are kept
//! under GOG Galaxy with the whole key as their id. Optional tables and columns are checked
//! before use. The database is read from a private copy.

use crate::model::{plausible_time, Observation, Origin, MAX_SECONDS};
use crate::platform::Platform;
use crate::source::{file_time, ReadError, Snapshot};
use rusqlite::types::ValueRef;
use std::collections::BTreeMap;
use std::path::Path;

fn split_key(key: &str) -> (Platform, String) {
    if let Some((prefix, id)) = key.split_once('_') {
        let platform = match prefix {
            "gog" => Some(Platform::Gog),
            "xboxone" | "xbox" => Some(Platform::Xbox),
            other => Platform::parse(other),
        };
        if let Some(p) = platform.filter(|_| !id.is_empty()) {
            return (p, id.to_string());
        }
    }
    (Platform::Gog, key.to_string())
}

#[derive(Default)]
struct Entry {
    minutes: Option<u64>,
    last_played: Option<i64>,
    title: String,
}

fn query<T>(
    snap: &Snapshot,
    sql: &str,
    f: impl Fn(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Vec<T> {
    let Ok(mut stmt) = snap.conn().prepare(sql) else {
        return Vec::new();
    };
    stmt.query_map([], |r| f(r))
        .map(|rows| rows.flatten().collect())
        .unwrap_or_default()
}

fn time_value(v: ValueRef<'_>) -> Option<i64> {
    match v {
        ValueRef::Integer(n) => Some(n),
        ValueRef::Real(f) if f.is_finite() => Some(f as i64),
        ValueRef::Text(t) => crate::time::parse(std::str::from_utf8(t).ok()?),
        _ => None,
    }
}

pub fn read(db: &Path, now: i64) -> Result<Vec<Observation>, ReadError> {
    let snap = Snapshot::open(db, 2 * 1024 * 1024 * 1024)?;
    if !snap.has_table("GameTimes") {
        return Err(ReadError::Unreadable("GameTimes table is missing".into()));
    }
    let cols = snap.columns("GameTimes");
    if !(cols.iter().any(|c| c == "releasekey") && cols.iter().any(|c| c == "minutesingame")) {
        return Err(ReadError::Unreadable("GameTimes columns changed".into()));
    }
    let mut entries: BTreeMap<String, Entry> = BTreeMap::new();
    for (key, minutes) in query(
        &snap,
        "SELECT releaseKey, minutesInGame FROM GameTimes",
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?)),
    ) {
        let Some(m) = minutes
            .and_then(|m| u64::try_from(m).ok())
            .filter(|m| m.saturating_mul(60) <= MAX_SECONDS)
        else {
            continue;
        };
        let e = entries.entry(key).or_default();
        e.minutes = e.minutes.max(Some(m));
    }
    if snap.has_table("LastPlayedDates") {
        let cols = snap.columns("LastPlayedDates");
        if cols.iter().any(|c| c == "gamereleasekey") && cols.iter().any(|c| c == "lastplayeddate")
        {
            for (key, at) in query(
                &snap,
                "SELECT gameReleaseKey, lastPlayedDate FROM LastPlayedDates",
                |r| Ok((r.get::<_, String>(0)?, time_value(r.get_ref(1)?))),
            ) {
                if let Some(at) = at.and_then(|t| plausible_time(t, now)) {
                    let e = entries.entry(key).or_default();
                    e.last_played = e.last_played.max(Some(at));
                }
            }
        }
    }
    if snap.has_table("GamePieces") && snap.has_table("GamePieceTypes") {
        for (key, value) in query(
            &snap,
            "SELECT p.releaseKey, p.value FROM GamePieces p
             JOIN GamePieceTypes t ON t.id = p.gamePieceTypeId WHERE t.type = 'title'",
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        ) {
            if let Some(e) = entries.get_mut(&key) {
                if let Some(title) = serde_json::from_str::<serde_json::Value>(&value)
                    .ok()
                    .and_then(|v| v["title"].as_str().map(str::to_string))
                {
                    e.title = title;
                }
            }
        }
    }
    let observed_at = file_time(db).min(now);
    let out: Vec<Observation> = entries
        .into_iter()
        .filter(|(_, e)| e.minutes.is_some() || e.last_played.is_some())
        .map(|(key, e)| {
            let (platform, id) = split_key(&key);
            let mut o = Observation::new(platform, Origin::Launcher);
            o.external_id = Some(id);
            o.title = e.title;
            o.seconds = e.minutes.map(|m| m * 60);
            o.last_played = e.last_played;
            o.observed_at = observed_at;
            o
        })
        .collect();
    if out.is_empty() {
        return Err(ReadError::NoData);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::split_key;
    use crate::platform::Platform;

    #[test]
    fn release_keys_keep_their_integration() {
        assert_eq!(split_key("gog_123"), (Platform::Gog, "123".into()));
        assert_eq!(split_key("steam_620"), (Platform::Steam, "620".into()));
        assert_eq!(
            split_key("epic_abc_def"),
            (Platform::Epic, "abc_def".into())
        );
        assert_eq!(split_key("humble_9"), (Platform::Gog, "humble_9".into()));
        assert_eq!(split_key("plain"), (Platform::Gog, "plain".into()));
    }
}
