//! Records read from launchers and history files, before they are matched to library games.

use crate::platform::Platform;
use serde::{Deserialize, Serialize};

/// Where a launcher figure came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Origin {
    /// Read from the launcher's own files on this PC during a sync.
    Launcher,
    /// Imported by the user from a JSON or CSV history file.
    File,
}

impl Origin {
    pub fn as_str(self) -> &'static str {
        match self {
            Origin::Launcher => "launcher",
            Origin::File => "file",
        }
    }

    pub fn from_id(id: &str) -> Option<Origin> {
        match id {
            "launcher" => Some(Origin::Launcher),
            "file" => Some(Origin::File),
            _ => None,
        }
    }
}

/// One game's history as one source reports it.
///
/// `None` means the source does not say. It is never the same as zero: an unknown total
/// stays unknown and is shown as unavailable.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Observation {
    pub platform: Platform,
    pub origin: Origin,
    /// The launcher's own id: Steam app id, Epic app name, Xbox title id, GOG product id.
    pub external_id: Option<String>,
    /// Other ids the same game is known by, such as an Xbox package family name or store id.
    pub aliases: Vec<String>,
    /// Display title from the source, or empty when the source has none.
    pub title: String,
    /// Total time played, in seconds.
    pub seconds: Option<u64>,
    /// When the game was last played, in Unix seconds.
    pub last_played: Option<i64>,
    /// When the source last refreshed this figure, in Unix seconds (0 when unknown).
    pub observed_at: i64,
}

impl Observation {
    pub fn new(platform: Platform, origin: Origin) -> Self {
        Observation {
            platform,
            origin,
            external_id: None,
            aliases: Vec::new(),
            title: String::new(),
            seconds: None,
            last_played: None,
            observed_at: 0,
        }
    }

    /// True when the record carries any history worth storing.
    pub fn has_history(&self) -> bool {
        self.seconds.is_some() || self.last_played.is_some()
    }
}

/// Upper bound for a single total: 100 years.
pub const MAX_SECONDS: u64 = 100 * 366 * 86_400;

/// Earliest believable last-played time (2003-01-01, before any of these launchers stored one).
pub const MIN_TIMESTAMP: i64 = 1_041_379_200;

/// Keeps a timestamp only when it is plausible: after 2003 and not more than a day ahead.
pub fn plausible_time(ts: i64, now: i64) -> Option<i64> {
    (MIN_TIMESTAMP..=now.saturating_add(86_400))
        .contains(&ts)
        .then_some(ts)
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
