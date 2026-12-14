//! "Export library data" and "Import library data".
//!
//! The file is the same JSON document Launched 1 wrote (`"format": "launched-library"`), so
//! either version can read the other's export. It holds what the user chose (favourites,
//! hidden games, own titles, tags, collections, recorded launcher hours) and preferences, never
//! keys or other secrets.
//!
//! Importing never deletes anything: games are matched by title (and platform when that
//! settles a tie), and only switches turned on, titles set, and tags and collections added are
//! carried over. This module plans the import; the app applies the [`Change`]s to its store.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeSet, HashMap};
use std::fmt;

pub const FORMAT: &str = "launched-library";
/// Older exports from before the rename.
pub const OLD_FORMAT: &str = "stowaway-library";
/// Version written into new exports. Launched 1 wrote 1 and reads any version.
pub const VERSION: u32 = 2;
/// Files bigger than this are refused before parsing.
pub const MAX_FILE_BYTES: usize = 32 * 1024 * 1024;

const MAX_TEXT: usize = 200;
const MAX_LIST: usize = 64;
/// Settings the app stores as one JSON object: the same limits its save path enforces.
const MAX_SETTINGS: usize = 64;

/// Preference keys that are never written to or taken from a file: secrets, programs to run,
/// and things that belong to this PC.
const NEVER_SETTINGS: &[&str] = &[
    "steamgriddb_key",
    "emulators",
    "win_rect",
    "win_maximized",
    "window",
    "last_backup",
    "first_run_done",
    "setup_done",
    "has_artwork_key",
    "discord_client_id",
];

fn secret_like(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    NEVER_SETTINGS.contains(&k.as_str())
        || ["key", "token", "secret", "password", "auth"]
            .iter()
            .any(|w| k.contains(w))
}

/// Hours a launcher had recorded for a game.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LauncherHours {
    pub platform: String,
    pub seconds: i64,
    #[serde(default)]
    pub observed_at: i64,
}

/// One game in the file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameEntry {
    pub title: String,
    /// [`normalize_title`] of the title; filled in on export when empty.
    pub key: String,
    pub platforms: Vec<String>,
    pub user_title: Option<String>,
    pub favorite: bool,
    pub hidden: bool,
    pub tags: Vec<String>,
    pub collections: Vec<String>,
    pub launcher_playtime: Vec<LauncherHours>,
}

/// The whole file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Library {
    pub format: String,
    #[serde(default)]
    pub version: u32,
    #[serde(default)]
    pub exported: i64,
    #[serde(default)]
    pub settings: Value,
    #[serde(default)]
    pub games: Vec<GameEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransferError {
    TooBig,
    NotJson,
    NotAnExport,
}

impl fmt::Display for TransferError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            TransferError::TooBig => "That file is too big to be a Launched export.",
            TransferError::NotJson => "That file is not valid JSON.",
            TransferError::NotAnExport => "That is not a Launched export.",
        })
    }
}

impl std::error::Error for TransferError {}

/// The matching key for a title: letters and digits only, lower case, without trademark
/// signs or a trailing edition name. Same rule as Launched 1, so its exports match.
pub fn normalize_title(title: &str) -> String {
    let mut s = String::with_capacity(title.len());
    for ch in title.chars() {
        match ch {
            '™' | '®' | '©' => {}
            c if c.is_alphanumeric() => s.extend(c.to_lowercase()),
            _ => {}
        }
    }
    for suffix in [
        "gameoftheyearedition",
        "goty",
        "definitiveedition",
        "completeedition",
        "enhancededition",
        "legendaryedition",
        "remastered",
        "x64",
        "win64",
    ] {
        if s.len() > suffix.len() + 2 && s.ends_with(suffix) {
            s.truncate(s.len() - suffix.len());
        }
    }
    s
}

/// Trimmed, without control characters, at most [`MAX_TEXT`] characters; `None` if empty.
fn clean(s: &str) -> Option<String> {
    let t: String = s
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_TEXT)
        .collect();
    let t = t.trim();
    (!t.is_empty()).then(|| t.to_string())
}

fn clean_list(items: &[String]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    items
        .iter()
        .filter_map(|s| clean(s))
        .filter(|s| seen.insert(s.to_lowercase()))
        .take(MAX_LIST)
        .collect()
}

/// The preferences safe to put in a file: simple values, nothing secret.
pub fn export_settings(settings: &Value) -> Value {
    let mut out = Map::new();
    if let Some(obj) = settings.as_object() {
        for (k, v) in obj {
            if !secret_like(k) {
                out.insert(k.clone(), v.clone());
            }
        }
    }
    Value::Object(out)
}

/// Builds the export file text (pretty JSON). `exported` is the current Unix time.
pub fn export(games: &[GameEntry], settings: &Value, exported: i64) -> String {
    let games = games
        .iter()
        .map(|g| {
            let mut g = g.clone();
            if g.key.is_empty() {
                g.key = normalize_title(&g.title);
            }
            g
        })
        .collect();
    let doc = Library {
        format: FORMAT.to_string(),
        version: VERSION,
        exported,
        settings: export_settings(settings),
        games,
    };
    serde_json::to_string_pretty(&doc).unwrap_or_default()
}

/// Reads an export file. Games that cannot be read are skipped, not fatal.
pub fn parse(text: &str) -> Result<Library, TransferError> {
    if text.len() > MAX_FILE_BYTES {
        return Err(TransferError::TooBig);
    }
    let doc: Value = serde_json::from_str(text).map_err(|_| TransferError::NotJson)?;
    let format = doc
        .get("format")
        .and_then(Value::as_str)
        .unwrap_or_default();
    if format != FORMAT && format != OLD_FORMAT {
        return Err(TransferError::NotAnExport);
    }
    let games = doc
        .get("games")
        .and_then(Value::as_array)
        .map(|all| {
            all.iter()
                .filter_map(|g| serde_json::from_value::<GameEntry>(g.clone()).ok())
                .collect()
        })
        .unwrap_or_default();
    Ok(Library {
        format: format.to_string(),
        version: doc
            .get("version")
            .and_then(Value::as_u64)
            .map_or(1, |v| v as u32),
        exported: doc.get("exported").and_then(Value::as_i64).unwrap_or(0),
        settings: doc.get("settings").cloned().unwrap_or(Value::Null),
        games,
    })
}

/// A game in the library the file is being imported into.
#[derive(Debug, Clone, Copy)]
pub struct LocalGame<'a> {
    pub id: i64,
    pub title: &'a str,
    pub platform: &'a str,
}

/// What to change on one game. Everything here only adds or turns on.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Change {
    pub id: i64,
    /// Turn favourite on.
    pub favorite: bool,
    /// Hide the game.
    pub hidden: bool,
    /// Use this title.
    pub user_title: Option<String>,
    /// Add these tags.
    pub tags: Vec<String>,
    /// Add to these collections (create them when missing).
    pub collections: Vec<String>,
    /// Hours launchers had recorded; a re-import replaces each platform's total, never adds.
    pub launcher_playtime: Vec<LauncherHours>,
}

impl Change {
    fn is_empty(&self) -> bool {
        !self.favorite
            && !self.hidden
            && self.user_title.is_none()
            && self.tags.is_empty()
            && self.collections.is_empty()
            && self.launcher_playtime.is_empty()
    }
}

/// The planned import.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Plan {
    pub changes: Vec<Change>,
    /// Games in the file that matched a game here.
    pub matched: usize,
    /// Titles in the file that matched nothing here.
    pub unmatched: Vec<String>,
    /// The preferences to save, already merged over the current ones, or `None` when the
    /// file brings none.
    pub settings: Option<Value>,
}

/// Plans importing `lib` into a library holding `games`, with `current` preferences;
/// `allowed` lists the preference keys that may be taken from the file (see
/// [`import_settings`]).
pub fn plan(lib: &Library, games: &[LocalGame<'_>], current: &Value, allowed: &[&str]) -> Plan {
    let mut by_key: HashMap<String, Vec<&LocalGame<'_>>> = HashMap::new();
    for g in games {
        by_key.entry(normalize_title(g.title)).or_default().push(g);
    }
    let mut out = Plan::default();
    let mut changes: Vec<Change> = Vec::new();
    let mut index: HashMap<i64, usize> = HashMap::new();
    for entry in &lib.games {
        let key = if entry.key.is_empty() {
            normalize_title(&entry.title)
        } else {
            entry.key.clone()
        };
        let Some(candidates) = by_key.get(&key).filter(|_| !key.is_empty()) else {
            if let Some(t) = clean(&entry.title) {
                out.unmatched.push(t);
            }
            continue;
        };
        out.matched += 1;
        // when several games share the title, the platform settles it
        let same_platform: Vec<&&LocalGame<'_>> = candidates
            .iter()
            .filter(|g| {
                entry
                    .platforms
                    .iter()
                    .any(|p| p.eq_ignore_ascii_case(g.platform))
            })
            .collect();
        let targets: Vec<i64> = if same_platform.is_empty() {
            candidates.iter().map(|g| g.id).collect()
        } else {
            same_platform.iter().map(|g| g.id).collect()
        };
        for id in targets {
            let slot = *index.entry(id).or_insert_with(|| {
                changes.push(Change {
                    id,
                    ..Change::default()
                });
                changes.len() - 1
            });
            let c = &mut changes[slot];
            c.favorite |= entry.favorite;
            c.hidden |= entry.hidden;
            if let Some(t) = entry.user_title.as_deref().and_then(clean) {
                c.user_title = Some(t);
            }
            let mut tags = c.tags.clone();
            tags.extend(entry.tags.iter().cloned());
            c.tags = clean_list(&tags);
            let mut cols = c.collections.clone();
            cols.extend(entry.collections.iter().cloned());
            c.collections = clean_list(&cols);
            for h in &entry.launcher_playtime {
                let Some(platform) = clean(&h.platform) else {
                    continue;
                };
                if h.seconds <= 0 {
                    continue;
                }
                match c
                    .launcher_playtime
                    .iter_mut()
                    .find(|x| x.platform.eq_ignore_ascii_case(&platform))
                {
                    Some(x) if x.seconds >= h.seconds => {}
                    Some(x) => {
                        *x = LauncherHours {
                            platform,
                            ..h.clone()
                        }
                    }
                    None => c.launcher_playtime.push(LauncherHours {
                        platform,
                        ..h.clone()
                    }),
                }
            }
        }
    }
    out.changes = changes.into_iter().filter(|c| !c.is_empty()).collect();
    out.settings = import_settings(&lib.settings, current, allowed);
    out
}

/// Merges a file's preferences over the current ones. Only keys in `allowed` (the
/// preferences the app knows and whose values mean the same in the file) are taken, and only
/// simple values (switches, numbers, short text); never secrets or things that belong to this
/// PC. Everything already set here and not in the file is kept. `None` when the file has no
/// preferences.
pub fn import_settings(imported: &Value, current: &Value, allowed: &[&str]) -> Option<Value> {
    let imported = imported.as_object()?;
    let mut merged: Map<String, Value> = current.as_object().cloned().unwrap_or_default();
    for (k, v) in imported {
        if !allowed.contains(&k.as_str()) || secret_like(k) || k.len() > 64 {
            continue;
        }
        let simple =
            v.is_boolean() || v.is_number() || v.as_str().is_some_and(|s| s.len() <= MAX_TEXT);
        if !simple {
            continue;
        }
        if !merged.contains_key(k) && merged.len() >= MAX_SETTINGS {
            continue;
        }
        merged.insert(k.clone(), v.clone());
    }
    Some(Value::Object(merged))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn local() -> Vec<LocalGame<'static>> {
        vec![
            LocalGame {
                id: 1,
                title: "The Witcher® 3: Wild Hunt",
                platform: "steam",
            },
            LocalGame {
                id: 2,
                title: "Hades",
                platform: "epic",
            },
            LocalGame {
                id: 3,
                title: "Hades",
                platform: "steam",
            },
            LocalGame {
                id: 4,
                title: "Celeste",
                platform: "itch",
            },
        ]
    }

    #[test]
    fn titles_normalize_like_launched_1() {
        assert_eq!(
            normalize_title("The Witcher® 3: Wild Hunt"),
            "thewitcher3wildhunt"
        );
        assert_eq!(
            normalize_title("Skyrim Remastered"),
            normalize_title("skyrim")
        );
        assert_eq!(normalize_title("Fallout 4 GOTY"), "fallout4");
    }

    #[test]
    fn export_leaves_out_secrets_and_round_trips() {
        let games = vec![GameEntry {
            title: "Hades".into(),
            platforms: vec!["steam".into()],
            favorite: true,
            tags: vec!["roguelike".into()],
            ..GameEntry::default()
        }];
        let settings = json!({
            "theme": "Dark",
            "steamgriddb_key": "abc",
            "api_token": "t",
            "win_rect": [1, 2, 3, 4],
            "emulators": [{"exe": "x.exe"}],
            "auto_backup": true
        });
        let text = export(&games, &settings, 1_800_000_000);
        assert!(!text.contains("abc"));
        assert!(!text.contains("api_token"));
        assert!(!text.contains("x.exe"));
        let lib = parse(&text).unwrap();
        assert_eq!(lib.format, FORMAT);
        assert_eq!(lib.version, VERSION);
        assert_eq!(lib.exported, 1_800_000_000);
        assert_eq!(lib.games[0].key, "hades");
        assert_eq!(lib.games[0].tags, ["roguelike"]);
        assert_eq!(lib.settings["theme"], "Dark");
        assert_eq!(lib.settings["auto_backup"], true);
    }

    #[test]
    fn reads_a_launched_1_export() {
        // shape written by Launched 1's export
        let text = r#"{"format":"launched-library","version":1,"exported":1700000000,
            "settings":{"theme":"Light","accent":3,"library_platform_order":["steam"],"close_to_tray":true},
            "games":[
              {"title":"The Witcher® 3: Wild Hunt","key":"thewitcher3wildhunt","platforms":["steam"],
               "user_title":"Witcher 3","favorite":true,"hidden":false,"tags":["rpg"," rpg ","RPG",""],
               "collections":["Favourites"],
               "launcher_playtime":[{"platform":"steam","seconds":7200,"observed_at":1690000000}]},
              {"title":"Hades","key":"hades","platforms":["steam"],"user_title":null,"favorite":false,
               "hidden":true,"tags":[],"collections":[],"launcher_playtime":[]},
              {"title":"Not Here","key":"nothere","platforms":["gog"],"favorite":true},
              {"title":42}
            ]}"#;
        let lib = parse(text).unwrap();
        assert_eq!(lib.version, 1);
        // the broken entry is skipped
        assert_eq!(lib.games.len(), 3);
        let p = plan(
            &lib,
            &local(),
            &json!({"theme":"Dark","steamgriddb_key":"mine"}),
            // "accent" is left out: say its numbers mean something else here
            &[
                "theme",
                "close_to_tray",
                "library_platform_order",
                "steamgriddb_key",
            ],
        );
        assert_eq!(p.matched, 2);
        assert_eq!(p.unmatched, ["Not Here"]);
        let w = p.changes.iter().find(|c| c.id == 1).unwrap();
        assert!(w.favorite && !w.hidden);
        assert_eq!(w.user_title.as_deref(), Some("Witcher 3"));
        assert_eq!(w.tags, ["rpg"]);
        assert_eq!(w.collections, ["Favourites"]);
        assert_eq!(w.launcher_playtime[0].seconds, 7200);
        // Hades on Steam only, not the Epic copy
        let ids: Vec<i64> = p.changes.iter().map(|c| c.id).collect();
        assert!(ids.contains(&3) && !ids.contains(&2));
        assert!(p.changes.iter().find(|c| c.id == 3).unwrap().hidden);
        // settings: allowed simple values merged, arrays dropped, own key kept
        let s = p.settings.unwrap();
        assert_eq!(s["theme"], "Light");
        assert_eq!(s["close_to_tray"], true);
        assert_eq!(s["steamgriddb_key"], "mine");
        assert!(s.get("library_platform_order").is_none());
        assert!(s.get("accent").is_none());
    }

    #[test]
    fn old_name_is_accepted_and_others_refused() {
        assert!(parse(r#"{"format":"stowaway-library","games":[]}"#).is_ok());
        assert_eq!(
            parse(r#"{"format":"something-else"}"#),
            Err(TransferError::NotAnExport)
        );
        assert_eq!(parse("{{{"), Err(TransferError::NotJson));
        assert_eq!(parse("[1,2]"), Err(TransferError::NotAnExport));
    }

    #[test]
    fn unknown_platform_applies_to_every_copy_and_nothing_is_turned_off() {
        let lib = Library {
            format: FORMAT.into(),
            version: 2,
            exported: 0,
            settings: Value::Null,
            games: vec![
                GameEntry {
                    title: "Hades".into(),
                    platforms: vec!["xbox".into()],
                    tags: vec!["a".into()],
                    ..GameEntry::default()
                },
                // a second entry for the same game only adds
                GameEntry {
                    title: "HADES".into(),
                    favorite: false,
                    tags: vec!["b".into()],
                    ..GameEntry::default()
                },
                // nothing to carry over: no change at all
                GameEntry {
                    title: "Celeste".into(),
                    ..GameEntry::default()
                },
            ],
        };
        let p = plan(&lib, &local(), &Value::Null, &[]);
        assert_eq!(p.matched, 3);
        assert_eq!(p.settings, None);
        let mut ids: Vec<i64> = p.changes.iter().map(|c| c.id).collect();
        ids.sort();
        assert_eq!(ids, [2, 3]);
        for c in &p.changes {
            assert_eq!(c.tags, ["a", "b"]);
            assert!(!c.favorite && !c.hidden);
        }
    }

    #[test]
    fn settings_merge_respects_the_limits() {
        let mut current = Map::new();
        for i in 0..MAX_SETTINGS {
            current.insert(format!("k{i}"), json!(i));
        }
        let imported = json!({"k1": 100, "new_one": true, "long": "x".repeat(500)});
        let merged = import_settings(
            &imported,
            &Value::Object(current),
            &["k1", "new_one", "long"],
        )
        .unwrap();
        assert_eq!(merged["k1"], 100);
        assert!(merged.get("new_one").is_none());
        assert!(merged.get("long").is_none());
        assert_eq!(merged.as_object().unwrap().len(), MAX_SETTINGS);
    }

    #[test]
    fn huge_files_are_refused() {
        let big = " ".repeat(MAX_FILE_BYTES + 1);
        assert_eq!(parse(&big), Err(TransferError::TooBig));
    }
}
