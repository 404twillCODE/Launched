//! Result types returned by a scan.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Where a game comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Steam,
    Epic,
    Gog,
    Xbox,
    Ubisoft,
    Ea,
    BattleNet,
    Rockstar,
    Riot,
    Amazon,
    Itch,
    /// A ROM started through an emulator or a frontend such as RetroBat.
    Emulator,
    /// A game found by its files alone (no launcher owns it).
    Standalone,
}

impl Platform {
    pub const ALL: [Platform; 13] = [
        Platform::Steam,
        Platform::Epic,
        Platform::Gog,
        Platform::Xbox,
        Platform::Ubisoft,
        Platform::Ea,
        Platform::BattleNet,
        Platform::Rockstar,
        Platform::Riot,
        Platform::Amazon,
        Platform::Itch,
        Platform::Emulator,
        Platform::Standalone,
    ];

    /// Stable lower-case id, the same string serde writes.
    pub fn id(self) -> &'static str {
        match self {
            Platform::Steam => "steam",
            Platform::Epic => "epic",
            Platform::Gog => "gog",
            Platform::Xbox => "xbox",
            Platform::Ubisoft => "ubisoft",
            Platform::Ea => "ea",
            Platform::BattleNet => "battlenet",
            Platform::Rockstar => "rockstar",
            Platform::Riot => "riot",
            Platform::Amazon => "amazon",
            Platform::Itch => "itch",
            Platform::Emulator => "emulator",
            Platform::Standalone => "standalone",
        }
    }

    pub fn from_id(id: &str) -> Option<Platform> {
        Platform::ALL.into_iter().find(|p| p.id() == id)
    }

    /// Everything except standalone: a launcher or frontend vouches for these.
    pub fn is_managed(self) -> bool {
        self != Platform::Standalone
    }
}

/// How a game is started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LaunchKind {
    /// A protocol URI or shell target handed to the shell (`steam://...`, `shell:AppsFolder\...`).
    Uri,
    /// An executable started directly with `args`.
    Exe,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Launch {
    pub kind: LaunchKind,
    /// URI or absolute executable path.
    pub target: String,
    /// Command-line arguments (exe launches only; empty for URIs).
    pub args: String,
}

impl Launch {
    pub fn uri(target: impl Into<String>) -> Launch {
        Launch {
            kind: LaunchKind::Uri,
            target: target.into(),
            args: String::new(),
        }
    }

    pub fn exe(path: &Path, args: impl Into<String>) -> Launch {
        Launch {
            kind: LaunchKind::Exe,
            target: clean_path(path).to_string_lossy().into_owned(),
            args: args.into(),
        }
    }
}

/// Which detection method produced an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    SteamManifest,
    EpicManifest,
    EpicJournal,
    GogRegistry,
    XboxLibrary,
    XboxPackage,
    UbisoftRegistry,
    EaRegistry,
    EaFolder,
    BattleNetRegistry,
    RockstarRegistry,
    RiotMetadata,
    AmazonDatabase,
    ItchDatabase,
    RetrobatRom,
    EmulatorRom,
    ConfiguredEmulator,
    UninstallRegistry,
    Shortcut,
    KnownFolder,
    CustomFolder,
    DeepScan,
}

impl Source {
    /// Order of preference when two standalone methods find the same folder.
    pub(crate) fn rank(self) -> u8 {
        match self {
            Source::UninstallRegistry => 0,
            Source::Shortcut => 1,
            Source::CustomFolder => 2,
            Source::KnownFolder => 3,
            Source::DeepScan => 4,
            _ => 0,
        }
    }
}

/// How `size_bytes` was obtained.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SizeSource {
    /// Reported by the launcher's own records.
    Manifest,
    /// The size of a single ROM file.
    File,
    /// Summed from the files on disk (possibly reused from the cache).
    Measured,
}

/// One installed copy of a game.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Install {
    pub platform: Platform,
    /// Stable id within the platform: Steam app id, Epic app name, Xbox package family,
    /// lower-case ROM path... `None` for standalone games.
    pub external_id: Option<String>,
    pub title: String,
    pub install_dir: Option<PathBuf>,
    pub launch: Launch,
    /// Main executable when known (useful for process tracking and icons).
    pub exe: Option<PathBuf>,
    pub size_bytes: Option<u64>,
    pub size_source: Option<SizeSource>,
    /// 0.0 to 1.0: how sure the scanner is that this is a game. Launcher records are 1.0;
    /// see [`crate::CONFIRM_THRESHOLD`] and [`crate::REVIEW_THRESHOLD`].
    pub confidence: f32,
    pub source: Source,
    /// Extra labels, e.g. the console a ROM belongs to.
    pub tags: Vec<String>,
    /// Local cover art supplied by a frontend (ROM media folders).
    pub cover: Option<PathBuf>,
}

impl Install {
    pub(crate) fn new(
        platform: Platform,
        title: impl Into<String>,
        launch: Launch,
        source: Source,
    ) -> Install {
        Install {
            platform,
            external_id: None,
            title: clean_title(&title.into()),
            install_dir: None,
            launch,
            exe: None,
            size_bytes: None,
            size_source: None,
            confidence: 1.0,
            source,
            tags: Vec::new(),
            cover: None,
        }
    }

    pub(crate) fn with_dir(mut self, dir: &Path) -> Install {
        self.install_dir = Some(clean_path(dir));
        self
    }

    pub(crate) fn with_id(mut self, id: impl Into<String>) -> Install {
        self.external_id = Some(id.into());
        self
    }

    pub(crate) fn with_exe(mut self, exe: Option<PathBuf>) -> Install {
        self.exe = exe.map(|e| clean_path(&e));
        self
    }

    pub(crate) fn with_size(mut self, bytes: Option<u64>, source: SizeSource) -> Install {
        if let Some(b) = bytes.filter(|b| *b > 0) {
            self.size_bytes = Some(b);
            self.size_source = Some(source);
        }
        self
    }

    /// Identity that stays the same between scans: `platform:external_id`, or
    /// `platform:` plus the normalised install folder (or launch target) when there is no id.
    /// Store this to remember user decisions (rejections, renames) across rescans.
    pub fn key(&self) -> String {
        match &self.external_id {
            Some(id) => format!("{}:{}", self.platform.id(), id.to_lowercase()),
            None => {
                let place = self
                    .install_dir
                    .as_deref()
                    .map(dir_key)
                    .unwrap_or_else(|| self.launch.target.to_lowercase());
                format!("{}:{}", self.platform.id(), place)
            }
        }
    }
}

/// Lower-case, backslash-separated, no trailing separator: the form used to compare folders.
pub fn dir_key(p: &Path) -> String {
    let s = p.to_string_lossy().replace('/', "\\").to_lowercase();
    let t = s.trim_end_matches('\\');
    if t.len() == 2 && t.ends_with(':') {
        format!("{t}\\")
    } else {
        t.to_string()
    }
}

/// Backslashes and no trailing separator (except for a drive root).
pub(crate) fn clean_path(p: &Path) -> PathBuf {
    let s = p.to_string_lossy().replace('/', "\\");
    let t = s.trim_end_matches('\\');
    if t.len() <= 2 {
        PathBuf::from(format!("{t}\\"))
    } else {
        PathBuf::from(t)
    }
}

/// `true` when `inner` is `outer` or lies below it (both given as [`dir_key`]s).
pub(crate) fn key_within(inner: &str, outer: &str) -> bool {
    inner == outer
        || (inner.len() > outer.len()
            && inner.starts_with(outer)
            && (outer.ends_with('\\') || inner.as_bytes()[outer.len()] == b'\\'))
}

/// Collapses whitespace and drops control characters and stray NULs.
pub(crate) fn clean_title(t: &str) -> String {
    t.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_ignore_case_and_separators() {
        assert_eq!(dir_key(Path::new("D:/Games/Foo/")), "d:\\games\\foo");
        assert_eq!(dir_key(Path::new("D:\\")), "d:\\");
        assert!(key_within("d:\\games\\foo\\bin", "d:\\games\\foo"));
        assert!(key_within("d:\\games", "d:\\"));
        assert!(!key_within("d:\\games\\foobar", "d:\\games\\foo"));
    }

    #[test]
    fn install_key_prefers_external_id() {
        let a = Install::new(
            Platform::Steam,
            "X",
            Launch::uri("steam://rungameid/1"),
            Source::SteamManifest,
        )
        .with_id("1");
        assert_eq!(a.key(), "steam:1");
        let b = Install::new(
            Platform::Standalone,
            "Y",
            Launch::exe(Path::new("C:/G/y.exe"), ""),
            Source::DeepScan,
        )
        .with_dir(Path::new("C:/G/"));
        assert_eq!(b.key(), "standalone:c:\\g");
    }

    #[test]
    fn titles_are_tidied() {
        assert_eq!(clean_title("  A\tGame\0 Name "), "A Game Name");
    }

    #[test]
    fn platform_ids_round_trip() {
        for p in Platform::ALL {
            assert_eq!(Platform::from_id(p.id()), Some(p));
            assert_eq!(
                serde_json::to_string(&p).unwrap(),
                format!("\"{}\"", p.id())
            );
        }
    }
}
