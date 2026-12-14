//! Finds installed games that have an update waiting, using only files and
//! registry values the launchers themselves keep on this PC. No network calls.
//!
//! The rule throughout: report only what a launcher has recorded. A platform
//! without a proven local signal is [`PlatformStatus::CannotCheck`], and a game
//! with no recorded update is [`UpdateState::NoneKnown`] together with the time
//! that record dates from. Nothing here ever says "up to date".
//!
//! Proven so far: Steam (`StateFlags` bit 2 in `appmanifest_*.acf`, cross-checked
//! against Steam's own `logs/content_log.txt`). Every other launcher is
//! detected only so the screen can say it cannot be checked.
//!
//! Nothing in this crate opens, starts or changes anything. A [`HandOff`]
//! describes what the caller may open; opening it is the caller's decision.

use std::path::PathBuf;
use std::time::SystemTime;

pub mod others;
pub mod steam;
mod sys;
pub mod vdf;

/// A launcher this crate knows about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Platform {
    Steam,
    Epic,
    Xbox,
    Ubisoft,
    Ea,
    BattleNet,
    Riot,
    Rockstar,
    Gog,
}

impl Platform {
    /// Every platform, in display order.
    pub const ALL: [Platform; 9] = [
        Platform::Steam,
        Platform::Epic,
        Platform::Xbox,
        Platform::Ubisoft,
        Platform::Ea,
        Platform::BattleNet,
        Platform::Riot,
        Platform::Rockstar,
        Platform::Gog,
    ];

    /// The name to show.
    pub fn display_name(self) -> &'static str {
        match self {
            Platform::Steam => "Steam",
            Platform::Epic => "Epic Games",
            Platform::Xbox => "Xbox",
            Platform::Ubisoft => "Ubisoft Connect",
            Platform::Ea => "EA app",
            Platform::BattleNet => "Battle.net",
            Platform::Riot => "Riot Client",
            Platform::Rockstar => "Rockstar Games Launcher",
            Platform::Gog => "GOG Galaxy",
        }
    }
}

/// The result of one scan of this PC.
#[derive(Debug, Clone)]
pub struct Report {
    /// One entry per platform in [`Platform::ALL`] order.
    pub platforms: Vec<PlatformReport>,
}

impl Report {
    /// Every game with an update recorded as waiting, across all platforms.
    pub fn pending(&self) -> impl Iterator<Item = (&PlatformReport, &GameUpdate)> {
        self.platforms.iter().flat_map(|p| {
            p.games()
                .iter()
                .filter(|g| g.is_pending())
                .map(move |g| (p, g))
        })
    }

    /// The report for one platform.
    pub fn platform(&self, platform: Platform) -> Option<&PlatformReport> {
        self.platforms.iter().find(|p| p.platform == platform)
    }
}

/// What is known about one platform.
#[derive(Debug, Clone)]
pub struct PlatformReport {
    pub platform: Platform,
    pub status: PlatformStatus,
}

impl PlatformReport {
    /// The games read for this platform; empty unless it was checked.
    pub fn games(&self) -> &[GameUpdate] {
        match &self.status {
            PlatformStatus::Checked { games, .. } => games,
            _ => &[],
        }
    }
}

/// Whether a platform could be read.
#[derive(Debug, Clone)]
pub enum PlatformStatus {
    /// The launcher was not found on this PC.
    NotInstalled,
    /// The launcher is installed but has no proven local update signal.
    CannotCheck {
        /// A short plain-language reason, fit to show.
        reason: &'static str,
        /// Opens the launcher so the user can look there, if it was found.
        open_launcher: Option<HandOff>,
    },
    /// The launcher's own records were read.
    Checked {
        /// The launcher's records reflect its state as of about this time:
        /// the last time it was seen writing them. `None` if unknown.
        as_of: Option<SystemTime>,
        /// Whether the launcher is running now. While it runs it keeps the
        /// records current; when it is closed they can only grow stale.
        /// `None` if this could not be determined.
        launcher_running: Option<bool>,
        games: Vec<GameUpdate>,
    },
}

/// One installed game and what its launcher has recorded about updates.
#[derive(Debug, Clone)]
pub struct GameUpdate {
    pub platform: Platform,
    /// The launcher's id for the game (a Steam app id, for example).
    pub id: String,
    /// The name the launcher records. May be empty if the record is damaged.
    pub name: String,
    /// Where the game is installed, if known.
    pub install_dir: Option<PathBuf>,
    pub state: UpdateState,
    /// What the update button can open for this game. `None` if nothing.
    pub hand_off: Option<HandOff>,
}

impl GameUpdate {
    /// True if the launcher has recorded an update as waiting.
    pub fn is_pending(&self) -> bool {
        matches!(self.state, UpdateState::Pending(_))
    }
}

/// What the launcher has recorded for one game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateState {
    /// The launcher has marked an update as required and not yet applied.
    Pending(PendingUpdate),
    /// No update recorded. This is not "up to date": the record is only as
    /// fresh as the platform's `as_of`.
    NoneKnown,
    /// The launcher marked the game as needing content but it is not fully
    /// installed (a first install or repair in progress). Not an update.
    InstallIncomplete,
    /// This game's record could not be read.
    CannotCheck { reason: String },
}

/// Details of a recorded update. Each field is `None` when the launcher
/// did not record it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PendingUpdate {
    /// The build installed now.
    pub installed_build: Option<u64>,
    /// The build the launcher wants to move to. It can equal or be lower than
    /// the installed build (a content change or a branch switch), so do not
    /// describe it as "newer".
    pub target_build: Option<u64>,
    /// Bytes still to download, as measured by the launcher.
    pub download_bytes: Option<u64>,
    /// When the launcher plans to apply the update by itself. It only does so
    /// while running, so this can be in the past.
    pub scheduled_for: Option<SystemTime>,
    /// When the launcher last wrote this game's record.
    pub recorded_at: Option<SystemTime>,
}

impl PendingUpdate {
    /// True if the launcher planned to apply this update by itself before
    /// `as_of` (a time it was still running) and has not. The update is still
    /// recorded as waiting, but the launcher is holding it back, for example
    /// a playtest or demo whose access has ended. Show it as held since
    /// `scheduled_for` rather than promising it.
    pub fn overdue(&self, as_of: Option<SystemTime>) -> bool {
        matches!((self.scheduled_for, as_of), (Some(s), Some(a)) if s < a)
    }
}

/// Something the caller can open to hand the user over to the launcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandOff {
    pub target: HandOffTarget,
    pub effect: HandOffEffect,
    /// Whether opening this target was tried and seen to do what `effect`
    /// says. Every hand-off in this crate is `false` so far: the targets come
    /// from public documentation and the handlers are registered, but none
    /// was opened during development.
    pub verified: bool,
}

/// What to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HandOffTarget {
    /// A URI for the shell to open, such as `steam://...`.
    Uri(String),
    /// A program to run with these arguments.
    Program { path: PathBuf, args: Vec<String> },
}

/// What opening a [`HandOff`] is expected to do (see [`HandOff::verified`]).
/// None of these start an update by themselves: the user presses the
/// launcher's own button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandOffEffect {
    /// Shows the game's page in the launcher, where its Update button is.
    OpensGamePage,
    /// Shows the launcher's downloads list.
    OpensDownloads,
    /// Just opens the launcher.
    OpensLauncher,
}

/// Scans this PC. Reads files and registry values only.
pub fn scan() -> Report {
    let mut platforms = Vec::with_capacity(Platform::ALL.len());
    for platform in Platform::ALL {
        let status = match platform {
            Platform::Steam => match steam::find_steam_root() {
                Some(root) => steam::scan_steam(&root, sys::steam_running()),
                None => PlatformStatus::NotInstalled,
            },
            other => others::status(other),
        };
        platforms.push(PlatformReport { platform, status });
    }
    Report { platforms }
}
