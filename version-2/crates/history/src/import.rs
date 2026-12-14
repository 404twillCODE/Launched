//! History files the user imports: UTF-8 JSON or CSV with recorded totals per game.
//!
//! Columns: `platform`, `title` (or `name`) and/or `external_id` (or `id`), at most one of
//! `seconds`, `minutes` or `hours`, and optionally `last_played` (Unix seconds or a UTC date)
//! and `observed_at`. Each row needs a duration or a `last_played`. JSON is an array of rows
//! or `{"games": [...]}`. A file with any invalid row is rejected as a whole.

use crate::model::{plausible_time, Observation, Origin, MAX_SECONDS};
use crate::platform::Platform;
use crate::source::{read_bytes, ReadError};
use serde_json::{Map, Value};
use std::path::Path;

pub const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;
pub const MAX_ROWS: usize = 10_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportError {
    /// One line per problem, numbered by data row (1 = first record).
    pub problems: Vec<String>,
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let shown: Vec<_> = self.problems.iter().take(5).cloned().collect();
        write!(f, "{}", shown.join("; "))?;
        if self.problems.len() > 5 {
            write!(f, "; and {} more", self.problems.len() - 5)?;
        }
        Ok(())
    }
}

impl std::error::Error for ImportError {}

fn fail(msg: impl Into<String>) -> ImportError {
    ImportError {
        problems: vec![msg.into()],
    }
}

/// Reads a `.csv` or `.json` file (decided by extension, then by content).
pub fn read_file(path: &Path, now: i64) -> Result<Vec<Observation>, ImportError> {
    let bytes = read_bytes(path, MAX_FILE_BYTES).map_err(|e| match e {
        ReadError::NotFound => fail("file not found"),
        ReadError::Unreadable(why) => fail(why),
        ReadError::NoData => fail("file is empty"),
    })?;
    let is_csv = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("csv"));
    parse_bytes(&bytes, is_csv, now)
}

/// `is_csv`: `Some(true)` for CSV, `Some(false)` for JSON, `None` to guess from the content.
pub fn parse_bytes(
    bytes: &[u8],
    is_csv: Option<bool>,
    now: i64,
) -> Result<Vec<Observation>, ImportError> {
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(fail("file must be smaller than 16 MB"));
    }
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let text = std::str::from_utf8(bytes).map_err(|_| fail("file is not UTF-8 text"))?;
    let csv =
        is_csv.unwrap_or_else(|| !matches!(text.trim_start().chars().next(), Some('[' | '{')));
    let rows = if csv {
        csv_rows(text)?
    } else {
        let value: Value =
            serde_json::from_str(text).map_err(|e| fail(format!("invalid JSON: {e}")))?;
        let list = match value {
            Value::Array(list) => list,
            Value::Object(mut obj) => match obj.remove("games") {
                Some(Value::Array(list)) => list,
                _ => return Err(fail("expected an array of games or a \"games\" array")),
            },
            _ => return Err(fail("expected an array of games or a \"games\" array")),
        };
        list.into_iter()
            .enumerate()
            .map(|(i, v)| match v {
                Value::Object(m) => Ok(m),
                _ => Err(fail(format!("row {}: expected an object", i + 1))),
            })
            .collect::<Result<Vec<_>, _>>()?
    };
    parse_rows(&rows, now)
}

pub fn parse_rows(rows: &[Map<String, Value>], now: i64) -> Result<Vec<Observation>, ImportError> {
    if rows.is_empty() {
        return Err(fail("the file has no rows"));
    }
    if rows.len() > MAX_ROWS {
        return Err(fail("imports are limited to 10,000 rows"));
    }
    let mut out = Vec::with_capacity(rows.len());
    let mut problems = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        match parse_row(row, now) {
            Ok(o) => out.push(o),
            Err(why) => problems.push(format!("row {}: {why}", i + 1)),
        }
    }
    if problems.is_empty() {
        Ok(out)
    } else {
        Err(ImportError { problems })
    }
}

/// A field as trimmed text; empty strings and nulls count as absent. Keys are matched
/// without regard to case.
fn field<'a>(row: &'a Map<String, Value>, names: &[&str]) -> Option<(&'a str, &'a Value)> {
    row.iter().find_map(|(k, v)| {
        let k = k.trim();
        names
            .iter()
            .any(|n| k.eq_ignore_ascii_case(n))
            .then_some((k, v))
            .filter(|(_, v)| match v {
                Value::Null => false,
                Value::String(s) => !s.trim().is_empty(),
                _ => true,
            })
    })
}

fn text(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.trim().to_string()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn number(v: &Value) -> Option<f64> {
    v.as_f64()
        .or_else(|| v.as_str()?.trim().parse::<f64>().ok())
}

fn time(v: &Value, now: i64, name: &str) -> Result<i64, String> {
    let t = match v {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => crate::time::parse(s),
        _ => None,
    }
    .ok_or_else(|| format!("{name} is not a date or Unix time"))?;
    plausible_time(t, now).ok_or_else(|| format!("{name} is outside 2003 to today"))
}

fn parse_row(row: &Map<String, Value>, now: i64) -> Result<Observation, String> {
    let platform_name = field(row, &["platform", "launcher", "store"])
        .and_then(|(_, v)| text(v))
        .ok_or("needs a platform")?;
    let platform = Platform::parse(&platform_name)
        .ok_or_else(|| format!("unknown platform \"{platform_name}\""))?;
    let title = field(row, &["title", "name"])
        .and_then(|(_, v)| text(v))
        .unwrap_or_default();
    let external_id =
        field(row, &["external_id", "id", "app_id", "appid"]).and_then(|(_, v)| text(v));
    if title.is_empty() && external_id.is_none() {
        return Err("needs a title or an external_id".into());
    }
    let units: Vec<(&str, &Value, f64)> = [("seconds", 1.0), ("minutes", 60.0), ("hours", 3600.0)]
        .into_iter()
        .filter_map(|(name, scale)| field(row, &[name]).map(|(_, v)| (name, v, scale)))
        .collect();
    if units.len() > 1 {
        return Err("use only one of seconds, minutes or hours".into());
    }
    let seconds = match units.first() {
        None => None,
        Some((name, v, scale)) => {
            let n = number(v).ok_or_else(|| format!("{name} is not a number"))? * scale;
            if !n.is_finite() || n < 0.0 || n > MAX_SECONDS as f64 {
                return Err(format!("{name} must be between 0 and 100 years"));
            }
            Some(n.round() as u64)
        }
    };
    let last_played = field(row, &["last_played", "lastplayed", "last played"])
        .map(|(_, v)| time(v, now, "last_played"))
        .transpose()?;
    if seconds.is_none() && last_played.is_none() {
        return Err("needs seconds, minutes, hours or last_played".into());
    }
    let observed_at = field(row, &["observed_at"])
        .map(|(_, v)| time(v, now, "observed_at"))
        .transpose()?
        .unwrap_or(0);
    let mut o = Observation::new(platform, Origin::File);
    o.title = title;
    o.external_id = external_id;
    o.seconds = seconds;
    o.last_played = last_played;
    o.observed_at = observed_at;
    Ok(o)
}

/// RFC 4180 CSV: quoted fields may hold commas, quotes (`""`) and line breaks.
fn csv_records(text: &str) -> Result<Vec<Vec<String>>, ImportError> {
    let mut records = Vec::new();
    let mut record = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    let mut started = false;
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    field.push('"');
                    chars.next();
                }
                '"' => quoted = false,
                _ => field.push(c),
            }
            continue;
        }
        match c {
            '"' if field.is_empty() => {
                quoted = true;
                started = true;
            }
            ',' => {
                record.push(std::mem::take(&mut field));
                started = true;
            }
            '\r' if chars.peek() == Some(&'\n') => {}
            '\n' | '\r' => {
                if started || !field.is_empty() {
                    record.push(std::mem::take(&mut field));
                    records.push(std::mem::take(&mut record));
                }
                started = false;
            }
            _ => {
                field.push(c);
                started = true;
            }
        }
        if records.len() > MAX_ROWS + 1 {
            return Err(fail("imports are limited to 10,000 rows"));
        }
    }
    if quoted {
        return Err(fail("a quoted CSV field is not closed"));
    }
    if started || !field.is_empty() {
        record.push(field);
        records.push(record);
    }
    Ok(records)
}

fn csv_rows(text: &str) -> Result<Vec<Map<String, Value>>, ImportError> {
    let mut records = csv_records(text)?.into_iter();
    let header: Vec<String> = records
        .next()
        .ok_or_else(|| fail("the file is empty"))?
        .into_iter()
        .map(|h| h.trim().to_ascii_lowercase())
        .collect();
    if !header.iter().any(|h| h == "platform") {
        return Err(fail("the CSV header needs a platform column"));
    }
    let mut rows = Vec::new();
    for (i, rec) in records.enumerate() {
        if rec.iter().all(|f| f.trim().is_empty()) {
            continue;
        }
        if rec.len() > header.len() {
            return Err(fail(format!("row {}: more fields than the header", i + 1)));
        }
        rows.push(
            header
                .iter()
                .cloned()
                .zip(rec.into_iter().map(Value::String))
                .collect(),
        );
    }
    Ok(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    #[test]
    fn csv_handles_quotes_units_and_dates() {
        let rows = parse_bytes(
            b"\xEF\xBB\xBFPlatform,Title,Hours,Last_Played\r\nepic,\"Example, \"\"Deluxe\"\"\",1.5,2024-02-29\r\ngog,\"Two\nLines\",,1700000000\r\n\r\n",
            Some(true),
            NOW,
        )
        .unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].title, "Example, \"Deluxe\"");
        assert_eq!(rows[0].seconds, Some(5400));
        assert_eq!(rows[0].last_played, Some(1_709_164_800));
        assert_eq!(rows[0].origin, Origin::File);
        assert_eq!(rows[1].title, "Two\nLines");
        assert_eq!(rows[1].seconds, None);
        assert_eq!(rows[1].last_played, Some(1_700_000_000));
    }

    #[test]
    fn json_accepts_both_shapes_and_ids() {
        let a = parse_bytes(
            br#"{"games":[{"platform":"Epic Games","title":"A","minutes":"90"},{"platform":"gog","external_id":1234,"seconds":60}]}"#,
            None,
            NOW,
        )
        .unwrap();
        assert_eq!(a[0].platform, Platform::Epic);
        assert_eq!(a[0].seconds, Some(5400));
        assert_eq!(a[1].external_id.as_deref(), Some("1234"));
        let b = parse_bytes(br#"[{"platform":"steam","id":"10","hours":0}]"#, None, NOW).unwrap();
        assert_eq!(b[0].seconds, Some(0));
    }

    #[test]
    fn bad_rows_reject_the_whole_file() {
        let bad = [
            r#"[{"platform":"epic","title":"A","hours":-1}]"#,
            r#"[{"platform":"epic","title":"A","hours":1e12}]"#,
            r#"[{"platform":"epic","title":"A","hours":2,"seconds":60}]"#,
            r#"[{"platform":"nowhere","title":"A","hours":1}]"#,
            r#"[{"title":"A","hours":1}]"#,
            r#"[{"platform":"epic","hours":1}]"#,
            r#"[{"platform":"epic","title":"A"}]"#,
            r#"[{"platform":"epic","title":"A","hours":"lots"}]"#,
            r#"[{"platform":"epic","title":"A","last_played":"2999-01-01"}]"#,
            r#"[]"#,
            r#"{"rows":[]}"#,
        ];
        for json in bad {
            assert!(
                parse_bytes(json.as_bytes(), Some(false), NOW).is_err(),
                "{json}"
            );
        }
        let err = parse_bytes(
            br#"[{"platform":"epic","title":"A","hours":1},{"platform":"epic","title":"B"}]"#,
            None,
            NOW,
        )
        .unwrap_err();
        assert_eq!(err.problems.len(), 1);
        assert!(err.problems[0].starts_with("row 2"));
        assert!(parse_bytes(b"title,hours\nA,1\n", Some(true), NOW).is_err());
        assert!(parse_bytes(b"platform,title,hours\nepic,\"A,1\n", Some(true), NOW).is_err());
    }

    #[test]
    fn row_limit_is_enforced() {
        let mut csv = String::from("platform,title,seconds\n");
        for i in 0..=MAX_ROWS {
            csv.push_str(&format!("steam,G{i},1\n"));
        }
        assert!(parse_bytes(csv.as_bytes(), Some(true), NOW).is_err());
    }
}
