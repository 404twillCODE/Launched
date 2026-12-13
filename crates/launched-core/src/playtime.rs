//! Playtime import uses genuine provider totals and is idempotent on re-scan.
use crate::db::Db;
use crate::launcher_cache::{self, CachedGame};
use crate::model::{normalize_title, Platform};
use rusqlite::{Connection, OpenFlags};
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct Record {
    pub platform: Platform,
    pub title: String,
    pub external_id: Option<String>,
    pub seconds: i64,
    pub observed_at: i64,
}

#[derive(Debug, Clone, Default)]
pub struct Report {
    pub imported: usize,
    pub unmatched: usize,
    pub epic_available: usize,
    pub xbox_available: usize,
    pub gog_available: usize,
}

fn from_cache(game: &CachedGame) -> Option<Record> {
    Some(Record {
        platform: game.platform,
        title: game.title.clone(),
        external_id: Some(game.aliases.first().unwrap_or(&game.id).clone()),
        seconds: game.seconds?,
        observed_at: game.observed_at,
    })
}

pub fn gog_in(path: &Path) -> Vec<Record> {
    let Ok(conn) = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY) else {
        return vec![];
    };
    let Ok(mut st) = conn.prepare("SELECT releaseKey,minutesInGame FROM GameTimes") else {
        return vec![];
    };
    let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))) else {
        return vec![];
    };
    rows.flatten()
        .filter_map(|(id, minutes)| {
            let (platform, id) = id
                .split_once('_')
                .and_then(|(p, id)| provider(p).ok().map(|p| (p, id.to_string())))
                .unwrap_or((Platform::Gog, id));
            Some(Record {
                platform,
                title: String::new(),
                external_id: Some(id),
                seconds: minutes.checked_mul(60).filter(|s| *s >= 0)?,
                observed_at: crate::util::mtime_secs(path),
            })
        })
        .collect()
}

pub fn sync(db: &Db) -> Result<Report, String> {
    let cache = launcher_cache::load();
    let mut records: Vec<_> = cache.iter().filter_map(from_cache).collect();
    records.extend(
        crate::detect::steam::detect(&[])
            .into_iter()
            .filter_map(|g| {
                Some(Record {
                    platform: Platform::Steam,
                    title: g.title,
                    external_id: g.external_id,
                    seconds: g.imported_playtime_secs?,
                    observed_at: crate::model::now_ts(),
                })
            }),
    );
    let mut report = Report {
        epic_available: records
            .iter()
            .filter(|r| r.platform == Platform::Epic)
            .count(),
        xbox_available: records
            .iter()
            .filter(|r| r.platform == Platform::Xbox)
            .count(),
        ..Default::default()
    };
    if let Some(root) = std::env::var_os("PROGRAMDATA") {
        let gog = gog_in(&PathBuf::from(root).join("GOG.com/Galaxy/storage/galaxy-2.0.db"));
        report.gog_available = gog.len();
        records.extend(gog);
    }
    let applied = apply(db, &records)?;
    report.imported = applied.imported;
    report.unmatched = applied.unmatched;
    Ok(report)
}

pub fn apply(db: &Db, records: &[Record]) -> Result<Report, String> {
    let games = db.load_games().map_err(|e| e.to_string())?;
    let mut report = Report::default();
    for row in records {
        // Prefer the provider id. Title fallback must be unambiguous and exact
        // after normalization, including when a game is installed elsewhere.
        let by_id = row.external_id.as_ref().and_then(|id| {
            games.iter().find(|g| {
                g.installs
                    .iter()
                    .any(|i| i.platform == row.platform && i.external_id.as_ref() == Some(id))
            })
        });
        let key = normalize_title(&row.title);
        let matches: Vec<_> = games
            .iter()
            .filter(|g| !key.is_empty() && normalize_title(&g.title) == key)
            .collect();
        let game = by_id.or_else(|| (matches.len() == 1).then(|| matches[0]));
        if let Some(game) = game {
            db.import_playtime(game.id, row.platform, row.seconds, row.observed_at)
                .map_err(|e| e.to_string())?;
            report.imported += 1;
        } else {
            report.unmatched += 1;
        }
    }
    Ok(report)
}

fn provider(s: &str) -> Result<Platform, String> {
    let key = normalize_title(s);
    let p = match key.as_str() {
        "epicgames" | "epicgamesstore" => Platform::Epic,
        "xboxgamepass" | "gamepass" | "xboxlive" | "xboxpc" => Platform::Xbox,
        "microsoftstore" => Platform::MsStore,
        "goggalaxy" => Platform::Gog,
        "eaapp" | "origin" => Platform::Ea,
        "ubisoftconnect" | "uplay" => Platform::Ubisoft,
        "battlenet" => Platform::BattleNet,
        _ => Platform::ALL
            .into_iter()
            .find(|p| normalize_title(p.as_str()) == key)
            .ok_or_else(|| format!("Unknown launcher: {s}"))?,
    };
    Ok(p)
}

fn numeric(v: &Value) -> Option<f64> {
    v.as_f64().or_else(|| v.as_str()?.trim().parse().ok())
}

pub fn parse_rows(value: &Value) -> Result<Vec<Record>, String> {
    let rows = value
        .as_array()
        .or_else(|| value["games"].as_array())
        .ok_or("Expected an array or a games array")?;
    if rows.len() > 10000 {
        return Err("Playtime import is limited to 10,000 rows".into());
    }
    rows.iter()
        .enumerate()
        .map(|(index, row)| {
            let title = row["title"]
                .as_str()
                .or_else(|| row["name"].as_str())
                .unwrap_or_default()
                .to_string();
            let external_id = row["external_id"]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_string);
            if title.is_empty() && external_id.is_none() {
                return Err(format!("Row {} has no title or provider id", index + 1));
            }
            let platform = provider(
                row["platform"]
                    .as_str()
                    .ok_or_else(|| format!("Row {} needs a platform", index + 1))?,
            )?;
            let units: Vec<_> = [("seconds", 1.0), ("minutes", 60.0), ("hours", 3600.0)]
                .into_iter()
                .filter(|(key, _)| {
                    !row[key].is_null() && !row[key].as_str().is_some_and(|s| s.trim().is_empty())
                })
                .collect();
            if units.len() != 1 {
                return Err(format!(
                    "Row {} needs exactly one unit: seconds, minutes, or hours",
                    index + 1
                ));
            }
            let seconds = numeric(&row[units[0].0])
                .map(|n| n * units[0].1)
                .ok_or_else(|| format!("Invalid number on row {}", index + 1))?;
            if !seconds.is_finite() || !(0.0..=(100.0 * 366.0 * 86400.0)).contains(&seconds) {
                return Err(format!("Invalid playtime on row {}", index + 1));
            }
            Ok(Record {
                platform,
                title,
                external_id,
                seconds: seconds.round() as i64,
                observed_at: row["observed_at"].as_i64().unwrap_or(0).max(0),
            })
        })
        .collect()
}

pub fn read_file(path: &Path) -> Result<Vec<Record>, String> {
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.len() > 16 * 1024 * 1024 {
        return Err("Playtime import must be smaller than 16 MB".into());
    }
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("csv"))
    {
        let mut csv = csv::Reader::from_reader(bytes.as_slice());
        let rows = csv
            .deserialize::<std::collections::BTreeMap<String, String>>()
            .map(|row| {
                let row = row.map_err(|e| e.to_string())?;
                Ok(Value::Object(
                    row.into_iter()
                        .map(|(k, v)| (k.trim().to_ascii_lowercase(), Value::String(v)))
                        .collect(),
                ))
            })
            .collect::<Result<Vec<_>, String>>()?;
        parse_rows(&Value::Array(rows))
    } else {
        parse_rows(&serde_json::from_slice::<Value>(&bytes).map_err(|e| e.to_string())?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn imports_are_idempotent_and_sources_remain_separate() {
        let mut db = Db::open_memory().unwrap();
        let (id, _, _) = db
            .upsert_discovered(&crate::model::Discovered::new(
                Platform::Steam,
                "Example",
                crate::model::Launch::Uri("steam://rungameid/1".into()),
                "test",
            ))
            .unwrap();
        let rows=parse_rows(&serde_json::json!([{"platform":"epic","title":"Example","hours":2},{"platform":"xbox","title":"Example","minutes":90}])).unwrap();
        apply(&db, &rows).unwrap();
        apply(&db, &rows).unwrap();
        let games = db.load_games().unwrap();
        let g = games.iter().find(|g| g.id == id).unwrap();
        assert_eq!(g.launcher_playtime.len(), 2);
        assert_eq!(g.imported_playtime_secs, 7200);
        assert_eq!(g.local_playtime_secs, 0);
        assert!(
            parse_rows(&serde_json::json!([{"platform":"epic","title":"Example","hours":-1}]))
                .is_err()
        );
    }
    #[test]
    fn gog_database_is_read_only_and_uses_minutes() {
        let temp = crate::testutil::tmp().unwrap();
        let path = temp.path().join("galaxy.db");
        let c = Connection::open(&path).unwrap();
        c.execute_batch("CREATE TABLE GameTimes(releaseKey TEXT,minutesInGame INTEGER); INSERT INTO GameTimes VALUES('gog_123',90);").unwrap();
        drop(c);
        let records = gog_in(&path);
        assert_eq!(records[0].seconds, 5400);
        assert_eq!(records[0].external_id.as_deref(), Some("123"));
    }
    #[test]
    fn csv_handles_quoted_titles_and_fractional_hours() {
        let temp = crate::testutil::tmp().unwrap();
        let path = temp.path().join("hours.csv");
        std::fs::write(
            &path,
            "platform,title,hours\nepic,\"Example, Deluxe\",1.5\n",
        )
        .unwrap();
        let rows = read_file(&path).unwrap();
        assert_eq!(rows[0].title, "Example, Deluxe");
        assert_eq!(rows[0].seconds, 5400);
        assert!(parse_rows(
            &serde_json::json!([{"platform":"epic","title":"Example","hours":2,"seconds":60}])
        )
        .is_err());
        assert!(parse_rows(
            &serde_json::json!([{"platform":"epic","title":"Example","hours":1e12}])
        )
        .is_err());
    }
}
