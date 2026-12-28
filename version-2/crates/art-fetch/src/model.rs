//! The types callers see: what goes in, what comes out.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

/// Where a game is installed from. Decides which catalogue is asked first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Platform {
    Steam,
    Epic,
    Gog,
    Xbox,
    /// A Microsoft Store app that is not on the Xbox app's list.
    MsStore,
    Ea,
    Ubisoft,
    BattleNet,
    /// Anything else: a standalone install, a shortcut, an emulator.
    Other,
}

impl Platform {
    /// Reads the usual short names (`steam`, `epic`, `gog`, `xbox`, `msstore`, ...).
    /// Unknown names become [`Platform::Other`].
    pub fn parse(s: &str) -> Platform {
        match s.trim().to_ascii_lowercase().as_str() {
            "steam" => Platform::Steam,
            "epic" | "egs" | "epicgames" => Platform::Epic,
            "gog" | "goggalaxy" => Platform::Gog,
            "xbox" | "gamepass" => Platform::Xbox,
            "msstore" | "microsoft" | "store" | "uwp" => Platform::MsStore,
            "ea" | "origin" | "eaapp" => Platform::Ea,
            "ubisoft" | "uplay" | "ubisoftconnect" => Platform::Ubisoft,
            "battlenet" | "bnet" | "blizzard" => Platform::BattleNet,
            _ => Platform::Other,
        }
    }
}

/// One game to find artwork and details for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Game {
    /// The caller's own stable id (for example the database row id). It names the
    /// game's folder in the cache and comes back on every event. Never sent anywhere.
    pub key: String,
    /// Display title. Sent to the Steam store search (and SteamGridDB, with a key) only
    /// when the game has no store id that can be looked up directly.
    pub title: String,
    pub platform: Platform,
    /// Steam app id, when known.
    pub steam_appid: Option<u32>,
    /// Store ids for this game on its own platform: Epic app name or catalogue item id,
    /// GOG product id, Microsoft Store id (12 characters) or package family name,
    /// Xbox title id. Several may be given.
    pub store_ids: Vec<String>,
    /// Install folder. Only used locally.
    pub install_dir: Option<PathBuf>,
    /// The game's program. Only used locally, to read its icon when nothing else exists.
    pub exe: Option<PathBuf>,
    /// `exe` is the game itself, not a launcher or emulator: its icon and maker may
    /// stand in for what no catalogue has.
    pub own_program: bool,
}

impl Game {
    pub fn new(key: impl Into<String>, title: impl Into<String>, platform: Platform) -> Game {
        Game {
            key: key.into(),
            title: title.into(),
            platform,
            steam_appid: None,
            store_ids: Vec::new(),
            install_dir: None,
            exe: None,
            own_program: false,
        }
    }
}

/// The kinds of image kept for a game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Slot {
    /// Portrait box art (about 2:3).
    Cover,
    /// Wide hero image for the page behind the game.
    Background,
    /// The title logo, usually with transparency.
    Logo,
    /// The program's own icon. Only taken when no cover could be found at that point.
    Icon,
}

impl Slot {
    pub const ALL: [Slot; 4] = [Slot::Cover, Slot::Background, Slot::Logo, Slot::Icon];
    /// The three slots that come from catalogues.
    pub const ART: [Slot; 3] = [Slot::Cover, Slot::Background, Slot::Logo];

    pub fn name(self) -> &'static str {
        match self {
            Slot::Cover => "cover",
            Slot::Background => "background",
            Slot::Logo => "logo",
            Slot::Icon => "icon",
        }
    }

    pub(crate) fn index(self) -> usize {
        self as usize
    }
}

/// Where a file or a detail came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// Steam's own image cache on this PC (`appcache/librarycache`).
    SteamLibraryCache,
    /// Steam's public store and image servers.
    SteamStore,
    /// The Epic Games Launcher's catalogue cache on this PC (image URLs point at Epic's CDN).
    EpicLauncherCache,
    /// The Xbox app's catalogue cache on this PC (image URLs point at Microsoft's CDN).
    XboxAppCache,
    /// Microsoft's public store catalogue.
    MicrosoftStore,
    /// GOG's public game database (GOG Galaxy's catalogue, also covers Epic ids).
    GogGamesDb,
    /// SteamGridDB, with the user's own key.
    SteamGridDb,
    /// The icon inside the game's own program file.
    ProgramIcon,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::SteamLibraryCache => "Steam (this PC)",
            Source::SteamStore => "Steam Store",
            Source::EpicLauncherCache => "Epic Games Launcher (this PC)",
            Source::XboxAppCache => "Xbox app (this PC)",
            Source::MicrosoftStore => "Microsoft Store",
            Source::GogGamesDb => "GOG",
            Source::SteamGridDb => "SteamGridDB",
            Source::ProgramIcon => "Program icon",
        }
    }
}

/// Text details. Every field is copied from a catalogue; missing stays missing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Details {
    /// Plain text, no markup, at most 1500 characters.
    pub description: Option<String>,
    /// Comma separated when there are several.
    pub developer: Option<String>,
    pub publisher: Option<String>,
    /// As the catalogue writes it (Steam: "18 Apr, 2011"; others: "2021-11-09").
    pub release_date: Option<String>,
    pub genres: Vec<String>,
    /// The catalogue each field was first taken from, in the order above
    /// (description, developer, publisher, release date, genres).
    pub sources: Vec<Source>,
}

impl Details {
    pub fn is_empty(&self) -> bool {
        self.description.is_none()
            && self.developer.is_none()
            && self.publisher.is_none()
            && self.release_date.is_none()
            && self.genres.is_empty()
    }

    /// Fills what is missing from `other`. Returns true when anything changed.
    pub(crate) fn merge(&mut self, other: &Details, source: Source) -> bool {
        let mut changed = false;
        let mut take = |mine: &mut Option<String>, theirs: &Option<String>| {
            if mine.is_none() && theirs.is_some() {
                *mine = theirs.clone();
                changed = true;
            }
        };
        take(&mut self.description, &other.description);
        take(&mut self.developer, &other.developer);
        take(&mut self.publisher, &other.publisher);
        take(&mut self.release_date, &other.release_date);
        if self.genres.is_empty() && !other.genres.is_empty() {
            self.genres = other.genres.clone();
            changed = true;
        }
        if changed && !self.sources.contains(&source) {
            self.sources.push(source);
        }
        changed
    }

    pub(crate) fn complete(&self) -> bool {
        self.description.is_some() && self.developer.is_some() && !self.genres.is_empty()
    }
}

/// A file that has just been written to the cache.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtFile {
    pub key: String,
    pub slot: Slot,
    /// Absolute path of the new file. Earlier files for the same slot are removed on a
    /// later run, never while the caller may still be showing them.
    pub path: PathBuf,
    pub source: Source,
    pub width: u32,
    pub height: u32,
    /// True when the image is smaller than wanted (for a cover, under 500 x 750). It is
    /// kept so the tile is not blank, and a better one is looked for on later runs.
    pub low_res: bool,
}

/// What a finished game still lacks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    pub key: String,
    /// Slots with no file at all (the icon slot is not listed).
    pub missing: Vec<Slot>,
    /// Slots whose file is smaller than wanted.
    pub low_res: Vec<Slot>,
    /// Something could not be asked this time (offline, refused, cancelled). The game is
    /// looked at again on the next run.
    pub retry_later: bool,
}

/// Progress, in the order things happen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Event {
    /// A new image is in the cache.
    Art(ArtFile),
    /// The game's details changed (the whole merged set is sent).
    Details { key: String, details: Details },
    /// A game is finished for this run.
    Done(Outcome),
    /// The network failed; nothing more is fetched online this run. Local sources still run.
    Offline { reason: String },
    /// Something the user may want to know, such as a rejected SteamGridDB key.
    Warning { message: String },
    /// The last event of a run.
    Finished(Summary),
}

/// Totals for one run.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Summary {
    pub games: usize,
    pub files_written: usize,
    pub details_updated: usize,
    /// Games to look at again on a later run.
    pub retry_later: usize,
    /// Requests actually sent, by host.
    pub requests: BTreeMap<String, u32>,
    pub offline: Option<String>,
    pub cancelled: bool,
}

/// Where to look for a launcher's files on this PC.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Location {
    /// The launcher's standard location.
    #[default]
    Auto,
    Path(PathBuf),
    /// Do not read it.
    Off,
}

/// How a run behaves.
#[derive(Debug, Clone)]
pub struct Config {
    /// Where files and per-game records are kept. Created when missing.
    pub cache_dir: PathBuf,
    /// Ask public catalogues over the network. Off: only files on this PC are read.
    pub online: bool,
    /// The user's own SteamGridDB API key. Used only for what the stores did not have.
    pub steamgriddb_key: Option<String>,
    /// Look again even at games that are complete (the "Refresh" button). An existing
    /// file is only replaced once a valid new one has been downloaded.
    pub force: bool,
    /// Steam's install folder (its `appcache/librarycache` is read).
    pub steam: Location,
    /// The Epic Games Launcher's data folder (`%LOCALAPPDATA%\com.epicgames.eglv2`).
    pub epic: Location,
    /// The Xbox app's catalogue cache (`...Microsoft.GamingApp_8wekyb3d8bbwe\LocalState\AsyncCache.db`).
    pub xbox: Location,
    /// Read the icon from the game's program when no cover has been found.
    pub program_icons: bool,
    /// A game that is still missing something is asked about again after this long.
    pub recheck_incomplete: Duration,
    /// Wait between requests to the same host. Turn off only in tests.
    pub pace: bool,
    /// Sent as the User-Agent header.
    pub user_agent: String,
}

impl Config {
    pub fn new(cache_dir: impl Into<PathBuf>) -> Config {
        Config {
            cache_dir: cache_dir.into(),
            online: true,
            steamgriddb_key: None,
            force: false,
            steam: Location::Auto,
            epic: Location::Auto,
            xbox: Location::Auto,
            program_icons: true,
            recheck_incomplete: Duration::from_secs(7 * 24 * 3600),
            pace: true,
            user_agent: "Launched".into(),
        }
    }

    pub(crate) fn sgdb_key(&self) -> Option<&str> {
        self.steamgriddb_key
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty())
    }
}
