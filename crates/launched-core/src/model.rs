//! Shared data model. These types are the frozen contract between the
//! detection engine, the database, the launcher and the UI.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Platform {
    Steam,
    Epic,
    Xbox,
    MsStore,
    BattleNet,
    Ubisoft,
    Ea,
    Rockstar,
    Gog,
    Amazon,
    Riot,
    Itch,
    Emulator,
    Standalone,
    Manual,
}

impl Platform {
    pub const ALL: [Platform; 15] = [
        Platform::Steam,
        Platform::Epic,
        Platform::Xbox,
        Platform::MsStore,
        Platform::BattleNet,
        Platform::Ubisoft,
        Platform::Ea,
        Platform::Rockstar,
        Platform::Gog,
        Platform::Amazon,
        Platform::Riot,
        Platform::Itch,
        Platform::Emulator,
        Platform::Standalone,
        Platform::Manual,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Platform::Steam => "steam",
            Platform::Epic => "epic",
            Platform::Xbox => "xbox",
            Platform::MsStore => "msstore",
            Platform::BattleNet => "battlenet",
            Platform::Ubisoft => "ubisoft",
            Platform::Ea => "ea",
            Platform::Rockstar => "rockstar",
            Platform::Gog => "gog",
            Platform::Amazon => "amazon",
            Platform::Riot => "riot",
            Platform::Itch => "itch",
            Platform::Emulator => "emulator",
            Platform::Standalone => "standalone",
            Platform::Manual => "manual",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Platform::Steam => "Steam",
            Platform::Epic => "Epic Games",
            Platform::Xbox => "Xbox / Game Pass",
            Platform::MsStore => "Microsoft Store",
            Platform::BattleNet => "Battle.net",
            Platform::Ubisoft => "Ubisoft Connect",
            Platform::Ea => "EA app",
            Platform::Rockstar => "Rockstar",
            Platform::Gog => "GOG",
            Platform::Amazon => "Amazon Games",
            Platform::Riot => "Riot Games",
            Platform::Itch => "itch.io",
            Platform::Emulator => "Emulation",
            Platform::Standalone => "Standalone",
            Platform::Manual => "Added manually",
        }
    }

    #[allow(clippy::should_implement_trait)]
    pub fn from_str(s: &str) -> Platform {
        Platform::ALL
            .into_iter()
            .find(|p| p.as_str() == s)
            .unwrap_or(Platform::Standalone)
    }

    /// Platforms that have a launcher application we can check for.
    pub fn has_launcher(self) -> bool {
        !matches!(
            self,
            Platform::Standalone | Platform::Manual | Platform::Emulator | Platform::MsStore
        )
    }
}

/// How a game is started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Launch {
    /// A protocol or shell target handed to Explorer (`steam://…`, `shell:AppsFolder\…`).
    Uri(String),
    /// A direct executable.
    Exe(PathBuf),
}

impl Launch {
    pub fn kind(&self) -> &'static str {
        match self {
            Launch::Uri(_) => "uri",
            Launch::Exe(_) => "exe",
        }
    }
    pub fn target(&self) -> String {
        match self {
            Launch::Uri(u) => u.clone(),
            Launch::Exe(p) => p.to_string_lossy().into_owned(),
        }
    }
    pub fn from_parts(kind: &str, target: &str) -> Launch {
        if kind == "uri" {
            Launch::Uri(target.to_string())
        } else {
            Launch::Exe(PathBuf::from(target))
        }
    }
}

/// One installed copy of a game, as reported by a detector.
#[derive(Debug, Clone)]
pub struct Discovered {
    pub platform: Platform,
    /// Stable id within the platform (Steam appid, Epic AppName, …).
    pub external_id: Option<String>,
    pub title: String,
    pub install_dir: Option<PathBuf>,
    /// Main executable if known (used for process tracking and icons).
    pub exe: Option<PathBuf>,
    pub launch: Launch,
    pub size_bytes: Option<u64>,
    pub installed_at: Option<i64>,
    pub last_played: Option<i64>,
    /// Playtime in seconds imported from the platform, if it exposes any.
    pub imported_playtime_secs: Option<i64>,
    /// 0.0 – 1.0 certainty this is really a game.
    pub confidence: f32,
    /// Which detection method found it.
    pub source: &'static str,
    /// Steam appid for metadata lookups where one is known.
    pub steam_appid: Option<u32>,
    pub developer: Option<String>,
    /// Default launch arguments (e.g. an emulator's ROM argument).
    pub args: String,
    /// Tags to attach to the game (e.g. the console a ROM belongs to).
    pub tags: Vec<String>,
    /// Local cover art found next to the game (e.g. a frontend's media folder).
    pub cover: Option<PathBuf>,
}

impl Discovered {
    pub fn new(
        platform: Platform,
        title: impl Into<String>,
        launch: Launch,
        source: &'static str,
    ) -> Self {
        Discovered {
            platform,
            external_id: None,
            title: title.into(),
            install_dir: None,
            exe: None,
            launch,
            size_bytes: None,
            installed_at: None,
            last_played: None,
            imported_playtime_secs: None,
            confidence: 1.0,
            source,
            steam_appid: None,
            developer: None,
            args: String::new(),
            tags: Vec::new(),
            cover: None,
        }
    }
}

pub const CONFIRM_THRESHOLD: f32 = 0.70;
pub const REVIEW_THRESHOLD: f32 = 0.40;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum InstallStatus {
    Confirmed,
    /// Low-confidence discovery awaiting the user's decision.
    Review,
    Rejected,
}

impl InstallStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            InstallStatus::Confirmed => "confirmed",
            InstallStatus::Review => "review",
            InstallStatus::Rejected => "rejected",
        }
    }
    #[allow(clippy::should_implement_trait)]
    pub fn from_str(s: &str) -> Self {
        match s {
            "review" => InstallStatus::Review,
            "rejected" => InstallStatus::Rejected,
            _ => InstallStatus::Confirmed,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Install {
    pub id: i64,
    pub game_id: i64,
    pub platform: Platform,
    pub external_id: Option<String>,
    pub install_dir: Option<PathBuf>,
    pub exe: Option<PathBuf>,
    pub launch: Launch,
    pub launch_args: String,
    pub working_dir: Option<PathBuf>,
    pub size_bytes: Option<u64>,
    pub installed_at: Option<i64>,
    pub confidence: f32,
    pub source: String,
    pub status: InstallStatus,
    pub available: bool,
    pub is_default: bool,
    pub steam_appid: Option<u32>,
}

#[derive(Debug, Clone, Default)]
pub struct Game {
    pub id: i64,
    pub title: String,
    pub user_title: Option<String>,
    pub favorite: bool,
    pub hidden: bool,
    pub description: Option<String>,
    pub developer: Option<String>,
    pub publisher: Option<String>,
    pub release_date: Option<String>,
    pub genres: Vec<String>,
    pub metadata_source: Option<String>,
    pub local_playtime_secs: i64,
    pub imported_playtime_secs: i64,
    pub launcher_playtime: Vec<LauncherPlaytime>,
    pub last_played: Option<i64>,
    pub added_at: i64,
    pub cover_path: Option<PathBuf>,
    pub background_path: Option<PathBuf>,
    pub logo_path: Option<PathBuf>,
    pub user_cover: Option<PathBuf>,
    pub user_background: Option<PathBuf>,
    pub user_logo: Option<PathBuf>,
    pub tags: Vec<String>,
    pub collections: Vec<i64>,
    pub installs: Vec<Install>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LauncherPlaytime {
    pub platform: Platform,
    pub seconds: i64,
    pub observed_at: i64,
}

impl Game {
    pub fn display_title(&self) -> &str {
        self.user_title.as_deref().unwrap_or(&self.title)
    }
    pub fn cover(&self) -> Option<&PathBuf> {
        self.user_cover.as_ref().or(self.cover_path.as_ref())
    }
    pub fn background(&self) -> Option<&PathBuf> {
        self.user_background
            .as_ref()
            .or(self.background_path.as_ref())
    }
    pub fn logo(&self) -> Option<&PathBuf> {
        self.user_logo.as_ref().or(self.logo_path.as_ref())
    }
    pub fn default_install(&self) -> Option<&Install> {
        self.installs
            .iter()
            .filter(|i| i.status == InstallStatus::Confirmed)
            .find(|i| i.is_default && i.available)
            .or_else(|| {
                self.installs
                    .iter()
                    .find(|i| i.status == InstallStatus::Confirmed && i.available)
            })
            .or_else(|| {
                self.installs
                    .iter()
                    .find(|i| i.status == InstallStatus::Confirmed)
            })
    }
    pub fn is_available(&self) -> bool {
        self.installs
            .iter()
            .any(|i| i.status == InstallStatus::Confirmed && i.available)
    }
    pub fn total_playtime(&self) -> i64 {
        self.local_playtime_secs + self.imported_playtime_secs
    }
    pub fn size_bytes(&self) -> u64 {
        self.default_install()
            .and_then(|i| i.size_bytes)
            .unwrap_or(0)
    }
    pub fn installed_at(&self) -> Option<i64> {
        self.installs.iter().filter_map(|i| i.installed_at).min()
    }
    pub fn platforms(&self) -> Vec<Platform> {
        let mut v: Vec<Platform> = self.installs.iter().map(|i| i.platform).collect();
        v.sort();
        v.dedup();
        v
    }
    pub fn primary_platform(&self) -> Platform {
        self.default_install()
            .map(|i| i.platform)
            .unwrap_or(Platform::Standalone)
    }
}

/// Normalised title used to merge the same game found by several methods.
pub fn normalize_title(title: &str) -> String {
    let mut s = String::with_capacity(title.len());
    for ch in title.chars() {
        match ch {
            '™' | '®' | '©' => {}
            c if c.is_alphanumeric() => s.extend(c.to_lowercase()),
            _ => {}
        }
    }
    // strip trailing edition words that would otherwise create duplicates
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

pub fn now_ts() -> i64 {
    chrono::Utc::now().timestamp()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_titles() {
        assert_eq!(
            normalize_title("The Witcher® 3: Wild Hunt"),
            "thewitcher3wildhunt"
        );
        assert_eq!(normalize_title("Hades"), normalize_title("HADES™"));
        assert_eq!(normalize_title("Doom Remastered"), "doom");
    }

    #[test]
    fn platform_roundtrip() {
        for p in Platform::ALL {
            assert_eq!(Platform::from_str(p.as_str()), p);
        }
    }
}
