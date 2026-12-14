//! Steam: reads `steamapps/appmanifest_<appid>.acf` in every library.
//!
//! The signal is bit 2 of `StateFlags` ("Update Required"). Bit 4 is "Fully
//! Installed". On the development PC, 17 of the 19 manifests with bit 2 set
//! had a latest `logs/content_log.txt` line "state changed : Update Required,
//! Fully Installed"; the other two had no lines left in the rotated logs. No
//! manifest without bit 2 had such a line. No other bit is interpreted.
//!
//! The scheduled time (`ScheduledAutoUpdate`) matched the log's "Update
//! delayed for N secs" exactly. A pending update whose scheduled time is
//! before the platform's `as_of` was passed over by a running Steam (seen
//! for playtests and demos); see [`PendingUpdate::overdue`].
//!
//! The hand-off URIs come from public third-party listings of the `steam://`
//! protocol (Valve's own page could not be fetched). The `steam://` handler is
//! registered on the development PC, but the URIs were not opened there.
//!
//! Fields that look like signals but are not:
//! - `TargetBuildID` can equal `buildid` while an update is pending (a depot or
//!   content change), can be lower (a branch switch), and is 0 on some
//!   installed games with nothing pending.
//! - `BytesToDownload` stays non-zero after an update finishes; only
//!   `BytesToDownload - BytesDownloaded` while pending is the remaining size.
//!
//! Steam writes these files only while it is running. When it is closed,
//! anything published since then is unknown here.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::sys::{self, Hive};
use crate::vdf;
use crate::{
    GameUpdate, HandOff, HandOffEffect, HandOffTarget, PendingUpdate, Platform, PlatformStatus,
    UpdateState,
};

/// `StateFlags` bit: Steam has marked the app as needing an update.
pub const STATE_UPDATE_REQUIRED: u32 = 2;
/// `StateFlags` bit: the app is fully installed.
pub const STATE_FULLY_INSTALLED: u32 = 4;

/// The fields of an app manifest that matter here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppManifest {
    pub app_id: String,
    pub name: String,
    pub install_dir: Option<String>,
    pub state_flags: u32,
    pub build_id: Option<u64>,
    pub target_build_id: Option<u64>,
    pub bytes_to_download: Option<u64>,
    pub bytes_downloaded: Option<u64>,
    /// Unix seconds; 0 or absent means none.
    pub scheduled_auto_update: Option<u64>,
}

/// Why a manifest could not be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestError {
    /// The text is not valid KeyValues.
    Syntax(vdf::ParseError),
    /// There is no `AppState` block.
    NoAppState,
    /// A required field is missing or not a number.
    BadField(&'static str),
}

impl std::fmt::Display for ManifestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ManifestError::Syntax(e) => write!(f, "manifest is damaged ({e})"),
            ManifestError::NoAppState => write!(f, "manifest has no AppState block"),
            ManifestError::BadField(k) => write!(f, "manifest field {k} is missing or invalid"),
        }
    }
}

impl std::error::Error for ManifestError {}

fn num(block: &vdf::Value, key: &str) -> Option<u64> {
    block.get_str(key).and_then(|s| s.trim().parse().ok())
}

/// Parses the text of one `appmanifest_*.acf`.
pub fn parse_app_manifest(text: &str) -> Result<AppManifest, ManifestError> {
    let doc = vdf::parse(text).map_err(ManifestError::Syntax)?;
    let app = doc.get("AppState").ok_or(ManifestError::NoAppState)?;
    let app_id = app
        .get_str("appid")
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
        .ok_or(ManifestError::BadField("appid"))?
        .to_string();
    let state_flags = app
        .get_str("StateFlags")
        .and_then(|s| s.trim().parse::<u32>().ok())
        .ok_or(ManifestError::BadField("StateFlags"))?;
    Ok(AppManifest {
        app_id,
        name: app.get_str("name").unwrap_or_default().to_string(),
        install_dir: app
            .get_str("installdir")
            .filter(|s| !s.is_empty())
            .map(str::to_string),
        state_flags,
        build_id: num(app, "buildid"),
        target_build_id: num(app, "TargetBuildID").filter(|&b| b != 0),
        bytes_to_download: num(app, "BytesToDownload"),
        bytes_downloaded: num(app, "BytesDownloaded"),
        scheduled_auto_update: num(app, "ScheduledAutoUpdate").filter(|&t| t != 0),
    })
}

/// What a manifest records. `recorded_at` is the manifest file's modified time.
pub fn classify(m: &AppManifest, recorded_at: Option<SystemTime>) -> UpdateState {
    let update_required = m.state_flags & STATE_UPDATE_REQUIRED != 0;
    let installed = m.state_flags & STATE_FULLY_INSTALLED != 0;
    match (update_required, installed) {
        (true, true) => UpdateState::Pending(PendingUpdate {
            installed_build: m.build_id.filter(|&b| b != 0),
            target_build: m.target_build_id,
            download_bytes: match (m.bytes_to_download, m.bytes_downloaded) {
                (Some(total), done) if total > 0 => Some(total.saturating_sub(done.unwrap_or(0))),
                _ => None,
            },
            scheduled_for: m
                .scheduled_auto_update
                .map(|s| UNIX_EPOCH + Duration::from_secs(s)),
            recorded_at,
        }),
        (true, false) => UpdateState::InstallIncomplete,
        (false, true) => UpdateState::NoneKnown,
        (false, false) => UpdateState::CannotCheck {
            reason: "Steam does not list this game as fully installed".to_string(),
        },
    }
}

/// The hand-off for a Steam game: `steam://nav/games/details/<appid>`, its
/// library page. Untested: expected to show the game's Update button, and it
/// does not start the download by itself.
pub fn game_page(app_id: &str) -> HandOff {
    HandOff {
        target: HandOffTarget::Uri(format!("steam://nav/games/details/{app_id}")),
        effect: HandOffEffect::OpensGamePage,
        verified: false,
    }
}

/// `steam://nav/downloads`, Steam's downloads list. Untested.
pub fn downloads_page() -> HandOff {
    HandOff {
        target: HandOffTarget::Uri("steam://nav/downloads".to_string()),
        effect: HandOffEffect::OpensDownloads,
        verified: false,
    }
}

/// Library folders listed in `steamapps/libraryfolders.vdf`. Reads both the
/// current format (`"0" { "path" "..." }`) and the old one (`"1" "..."`).
pub fn library_paths(text: &str) -> Vec<PathBuf> {
    let Ok(doc) = vdf::parse(text) else {
        return Vec::new();
    };
    let Some(root) = doc.get("libraryfolders") else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (key, value) in root.entries() {
        if !key.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        let path = match value {
            vdf::Value::Str(p) => Some(p.as_str()),
            vdf::Value::Block(_) => value.get_str("path"),
        };
        if let Some(p) = path.filter(|p| !p.trim().is_empty()) {
            out.push(PathBuf::from(p));
        }
    }
    out
}

/// Finds the Steam folder from the registry.
pub fn find_steam_root() -> Option<PathBuf> {
    let candidates = [
        sys::reg_string(Hive::CurrentUser, r"Software\Valve\Steam", "SteamPath"),
        sys::reg_string(
            Hive::LocalMachine,
            r"SOFTWARE\WOW6432Node\Valve\Steam",
            "InstallPath",
        ),
        sys::reg_string(Hive::LocalMachine, r"SOFTWARE\Valve\Steam", "InstallPath"),
    ];
    candidates
        .into_iter()
        .flatten()
        .map(PathBuf::from)
        .find(|p| p.join("steamapps").is_dir())
}

fn same_dir(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        p.to_string_lossy()
            .replace('/', "\\")
            .trim_end_matches('\\')
            .to_lowercase()
    };
    norm(a) == norm(b)
}

fn modified(path: &Path) -> Option<SystemTime> {
    fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Reads every library under a Steam folder.
///
/// `running` is whether Steam is running now, if known. The result's `as_of`
/// is when Steam last wrote `logs/content_log.txt`, or else the newest
/// manifest time. Steam was still running at that moment, so the records are
/// at least that fresh; they may be somewhat fresher.
pub fn scan_steam(root: &Path, running: Option<bool>) -> PlatformStatus {
    if !root.join("steamapps").is_dir() {
        return PlatformStatus::CannotCheck {
            reason: "Steam's library folder could not be read.",
            open_launcher: None,
        };
    }
    let mut libraries = vec![root.to_path_buf()];
    if let Ok(bytes) = fs::read(root.join("steamapps").join("libraryfolders.vdf")) {
        for lib in library_paths(&String::from_utf8_lossy(&bytes)) {
            if !libraries.iter().any(|l| same_dir(l, &lib)) {
                libraries.push(lib);
            }
        }
    }

    let mut games: Vec<GameUpdate> = Vec::new();
    let mut newest_manifest: Option<SystemTime> = None;
    for lib in &libraries {
        let steamapps = lib.join("steamapps");
        let Ok(entries) = fs::read_dir(&steamapps) else {
            continue;
        };
        let mut files: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                    let n = n.to_ascii_lowercase();
                    n.starts_with("appmanifest_") && n.ends_with(".acf")
                })
            })
            .collect();
        files.sort();
        for file in files {
            let recorded_at = modified(&file);
            if let Some(t) = recorded_at {
                newest_manifest = Some(newest_manifest.map_or(t, |n| n.max(t)));
            }
            let file_id = file
                .file_stem()
                .and_then(|s| s.to_str())
                .and_then(|s| s.get("appmanifest_".len()..))
                .unwrap_or_default()
                .to_string();
            let game = match fs::read(&file) {
                Err(e) => GameUpdate {
                    platform: Platform::Steam,
                    id: file_id.clone(),
                    name: String::new(),
                    install_dir: None,
                    state: UpdateState::CannotCheck {
                        reason: format!("manifest could not be read ({e})"),
                    },
                    hand_off: None,
                },
                Ok(bytes) => match parse_app_manifest(&String::from_utf8_lossy(&bytes)) {
                    Err(e) => GameUpdate {
                        platform: Platform::Steam,
                        id: file_id.clone(),
                        name: String::new(),
                        install_dir: None,
                        state: UpdateState::CannotCheck {
                            reason: e.to_string(),
                        },
                        hand_off: None,
                    },
                    Ok(m) => {
                        let state = classify(&m, recorded_at);
                        let hand_off =
                            matches!(state, UpdateState::Pending(_)).then(|| game_page(&m.app_id));
                        GameUpdate {
                            platform: Platform::Steam,
                            install_dir: m
                                .install_dir
                                .as_ref()
                                .map(|d| steamapps.join("common").join(d)),
                            id: m.app_id,
                            name: m.name,
                            state,
                            hand_off,
                        }
                    }
                },
            };
            if !game.id.is_empty() && games.iter().any(|g| g.id == game.id) {
                // The same app in two libraries; Steam uses one. Keep the first.
                continue;
            }
            games.push(game);
        }
    }

    games.sort_by(|a, b| {
        a.name
            .to_lowercase()
            .cmp(&b.name.to_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });

    let as_of = modified(&root.join("logs").join("content_log.txt")).or(newest_manifest);
    PlatformStatus::Checked {
        as_of,
        launcher_running: running,
        games,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest(flags: &str, build: &str, target: &str, btd: &str, bd: &str) -> String {
        format!(
            "\"AppState\"\n{{\n\t\"appid\"\t\t\"1000\"\n\t\"name\"\t\t\"Example\"\n\t\"StateFlags\"\t\t\"{flags}\"\n\t\"installdir\"\t\t\"Example\"\n\t\"buildid\"\t\t\"{build}\"\n\t\"BytesToDownload\"\t\t\"{btd}\"\n\t\"BytesDownloaded\"\t\t\"{bd}\"\n\t\"TargetBuildID\"\t\t\"{target}\"\n\t\"ScheduledAutoUpdate\"\t\t\"1797153216\"\n}}\n"
        )
    }

    fn state(text: &str) -> UpdateState {
        classify(&parse_app_manifest(text).unwrap(), None)
    }

    #[test]
    fn flags_6_with_newer_target_is_pending() {
        let UpdateState::Pending(p) = state(&manifest("6", "100", "200", "5000", "0")) else {
            panic!("expected pending");
        };
        assert_eq!(p.installed_build, Some(100));
        assert_eq!(p.target_build, Some(200));
        assert_eq!(p.download_bytes, Some(5000));
        assert_eq!(
            p.scheduled_for,
            Some(UNIX_EPOCH + Duration::from_secs(1_797_153_216))
        );
    }

    #[test]
    fn flags_6_with_equal_build_ids_is_still_pending() {
        assert!(matches!(
            state(&manifest("6", "300", "300", "900", "0")),
            UpdateState::Pending(_)
        ));
    }

    #[test]
    fn flags_6_with_lower_target_is_still_pending() {
        let UpdateState::Pending(p) = state(&manifest("6", "500", "400", "10", "0")) else {
            panic!("expected pending");
        };
        assert_eq!(p.target_build, Some(400));
    }

    #[test]
    fn flags_4_with_leftover_byte_counts_is_not_pending() {
        assert_eq!(
            state(&manifest("4", "100", "100", "777", "777")),
            UpdateState::NoneKnown
        );
    }

    #[test]
    fn flags_4_with_zero_target_is_not_pending() {
        assert_eq!(
            state(&manifest("4", "100", "0", "10", "10")),
            UpdateState::NoneKnown
        );
    }

    #[test]
    fn differing_builds_without_the_flag_are_not_pending() {
        assert_eq!(
            state(&manifest("4", "100", "200", "10", "10")),
            UpdateState::NoneKnown
        );
    }

    #[test]
    fn update_required_without_fully_installed_is_not_an_update() {
        assert_eq!(
            state(&manifest("2", "0", "200", "10", "0")),
            UpdateState::InstallIncomplete
        );
    }

    #[test]
    fn unknown_extra_bits_do_not_hide_the_signal() {
        // 6 | 1024: other bits are not interpreted, bit 2 still decides.
        assert!(matches!(
            state(&manifest("1030", "1", "2", "3", "0")),
            UpdateState::Pending(_)
        ));
    }

    #[test]
    fn partly_downloaded_update_reports_the_remainder() {
        let UpdateState::Pending(p) = state(&manifest("6", "1", "2", "1000", "400")) else {
            panic!("expected pending");
        };
        assert_eq!(p.download_bytes, Some(600));
    }

    #[test]
    fn missing_or_bad_state_flags_is_an_error_not_none() {
        let text = "\"AppState\" { \"appid\" \"5\" \"name\" \"x\" }";
        assert_eq!(
            parse_app_manifest(text),
            Err(ManifestError::BadField("StateFlags"))
        );
        let text = "\"AppState\" { \"appid\" \"5\" \"StateFlags\" \"six\" }";
        assert!(parse_app_manifest(text).is_err());
        assert!(parse_app_manifest("\"AppState\" { \"appid\" \"5\"").is_err());
        assert_eq!(
            parse_app_manifest("\"Other\" { }"),
            Err(ManifestError::NoAppState)
        );
    }

    #[test]
    fn reads_both_library_folder_formats() {
        let current = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"C:\\\\Steam\"\n\t\t\"apps\" { \"10\" \"1\" }\n\t}\n\t\"1\"\n\t{\n\t\t\"path\"\t\t\"E:\\\\Library\"\n\t}\n}\n";
        assert_eq!(
            library_paths(current),
            vec![PathBuf::from("C:\\Steam"), PathBuf::from("E:\\Library")]
        );
        let old = "\"LibraryFolders\"\n{\n\t\"TimeNextStatsReport\"\t\"1\"\n\t\"ContentStatsID\"\t\"2\"\n\t\"1\"\t\"F:\\\\Games\"\n}\n";
        assert_eq!(library_paths(old), vec![PathBuf::from("F:\\Games")]);
        assert!(library_paths("garbage {").is_empty());
    }

    #[test]
    fn hand_off_is_the_game_page_uri() {
        assert_eq!(
            game_page("1000").target,
            HandOffTarget::Uri("steam://nav/games/details/1000".into())
        );
    }
}
