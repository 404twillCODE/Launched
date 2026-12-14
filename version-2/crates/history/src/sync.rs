//! "Sync now": read every supported launcher's local history in one pass, and the
//! "Open launcher" targets used to sign in.

use crate::model::{now, Observation};
use crate::platform::Platform;
use crate::source::ReadError;
use serde::Serialize;
use std::path::PathBuf;

/// Where each launcher keeps its history. `None` skips that launcher.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Locations {
    /// Steam install folder (the one holding `userdata` and `steamapps`).
    pub steam_root: Option<PathBuf>,
    /// `%LOCALAPPDATA%\com.epicgames.eglv2`.
    pub epic_root: Option<PathBuf>,
    /// `%LOCALAPPDATA%\Packages\Microsoft.GamingApp_8wekyb3d8bbwe\LocalState\AsyncCache.db`.
    pub xbox_db: Option<PathBuf>,
    /// `%PROGRAMDATA%\GOG.com\Galaxy\storage\galaxy-2.0.db`.
    pub gog_db: Option<PathBuf>,
}

impl Locations {
    /// Default Windows locations from environment variables. The host should replace
    /// `steam_root` with the path from the registry when it knows it.
    pub fn from_env() -> Locations {
        let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
        let local = env("LOCALAPPDATA");
        let steam_root = ["ProgramFiles(x86)", "ProgramFiles"]
            .iter()
            .filter_map(|k| env(k))
            .map(|p| p.join("Steam"))
            .find(|p| p.join("userdata").is_dir());
        Locations {
            steam_root,
            epic_root: local.as_ref().map(|l| l.join("com.epicgames.eglv2")),
            xbox_db: local.as_ref().map(|l| {
                l.join("Packages")
                    .join("Microsoft.GamingApp_8wekyb3d8bbwe")
                    .join("LocalState")
                    .join("AsyncCache.db")
            }),
            gog_db: env("PROGRAMDATA").map(|p| {
                p.join("GOG.com")
                    .join("Galaxy")
                    .join("storage")
                    .join("galaxy-2.0.db")
            }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Status {
    /// Read successfully.
    Read {
        records: usize,
        with_time: usize,
        with_last_played: usize,
    },
    /// Not installed here, or never signed in on this Windows account.
    NotFound,
    /// Installed and signed in, but nothing saved yet: open the launcher's library or the
    /// game's statistics, then sync again.
    NoData,
    Unreadable {
        reason: String,
    },
}

impl From<&ReadError> for Status {
    fn from(e: &ReadError) -> Status {
        match e {
            ReadError::NotFound => Status::NotFound,
            ReadError::NoData => Status::NoData,
            ReadError::Unreadable(r) => Status::Unreadable { reason: r.clone() },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LauncherResult {
    pub platform: Platform,
    pub status: Status,
}

#[derive(Debug, Clone, Default)]
pub struct SyncResult {
    pub launchers: Vec<LauncherResult>,
    pub observations: Vec<Observation>,
}

/// Reads all four launchers. Never starts a launcher and never contacts a service; a
/// failure in one launcher does not stop the others.
pub fn sync(locations: &Locations) -> SyncResult {
    sync_at(locations, now())
}

pub fn sync_at(locations: &Locations, now: i64) -> SyncResult {
    let mut result = SyncResult::default();
    let read = |p: Platform| -> Result<Vec<Observation>, ReadError> {
        match p {
            Platform::Steam => crate::steam::read(
                locations.steam_root.as_deref().ok_or(ReadError::NotFound)?,
                now,
            ),
            Platform::Epic => crate::epic::read(
                locations.epic_root.as_deref().ok_or(ReadError::NotFound)?,
                now,
            ),
            Platform::Xbox => crate::xbox::read(
                locations.xbox_db.as_deref().ok_or(ReadError::NotFound)?,
                now,
            ),
            Platform::Gog => {
                crate::gog::read(locations.gog_db.as_deref().ok_or(ReadError::NotFound)?, now)
            }
            _ => Err(ReadError::NotFound),
        }
    };
    for platform in Platform::SYNCED {
        let status = match read(platform) {
            Ok(list) => {
                let status = Status::Read {
                    records: list.len(),
                    with_time: list.iter().filter(|o| o.seconds.is_some()).count(),
                    with_last_played: list.iter().filter(|o| o.last_played.is_some()).count(),
                };
                result.observations.extend(list);
                status
            }
            Err(e) => Status::from(&e),
        };
        result.launchers.push(LauncherResult { platform, status });
    }
    result
}

/// What "Open launcher" hands to the Windows shell, so the user can sign in there.
/// Launched never asks for or sees the password.
pub fn open_target(platform: Platform) -> Option<&'static str> {
    Some(match platform {
        // Same targets version 1 opens.
        Platform::Steam => "steam://open/main",
        // Prefer the Epic launcher's executable when the host knows it.
        Platform::Epic => "com.epicgames.launcher://",
        Platform::Xbox => "shell:AppsFolder\\Microsoft.GamingApp_8wekyb3d8bbwe!Microsoft.Xbox.App",
        Platform::Gog => "goggalaxy://",
        _ => return None,
    })
}

/// One line telling the user how to get history saved on this PC.
pub fn sign_in_hint(platform: Platform) -> &'static str {
    match platform {
        Platform::Steam => {
            "Sign in to Steam. Hours and last-played dates are saved for every game you have played on this PC's account."
        }
        Platform::Epic => {
            "Sign in to the Epic Games launcher and open your Library. It saves total hours, but no last-played date."
        }
        Platform::Xbox => {
            "Sign in to the Xbox app and open a game's page or its statistics. Only games that publish minutes played have hours."
        }
        Platform::Gog => {
            "Sign in to GOG Galaxy and let it finish syncing. It saves hours, and last-played dates where it has them."
        }
        _ => "Import a JSON or CSV file with the hours this launcher shows.",
    }
}
