//! Launchers with no proven local update signal. They are detected only so
//! the screen can say "cannot check" for an installed launcher and offer to
//! open it, and say nothing for one that is not installed.
//!
//! What was looked at on the development PC, and why each is "cannot check":
//! - Epic: the launcher was not installed there, so nothing was examined.
//! - Xbox / Microsoft Store: no local record of waiting updates was found.
//! - Ubisoft Connect: its logs showed no per-game update state; its binary
//!   caches were not decoded.
//! - EA app: its install state files are binary and were not decoded.
//! - Riot Client: `<product>.update-status.json` has `updateAvailable`, but the
//!   copy examined was months older than its sibling files, so it is not kept
//!   current and is not used.
//! - Rockstar: its log showed update checks for the launcher itself only; its
//!   `titles.dat` was not decoded.
//! - Battle.net, GOG Galaxy: not installed there; nothing examined.
//!
//! Detection paths for Epic, Battle.net and GOG were not seen on a real
//! install, so a wrong path there reads as "not installed".

use std::path::{Path, PathBuf};

use crate::sys::{self, Hive};
use crate::{HandOff, HandOffEffect, HandOffTarget, Platform, PlatformStatus};

/// The plain-language reason shown for a platform that cannot be checked.
pub fn reason(platform: Platform) -> &'static str {
    match platform {
        Platform::Steam => "Steam's records could not be read.",
        Platform::Epic => "Epic's update records are not supported yet.",
        Platform::Xbox => {
            "No readable list of waiting game updates was found. Check Downloads in the Microsoft Store."
        }
        Platform::Ubisoft => "Ubisoft Connect's update records are not readable yet.",
        Platform::Ea => "The EA app's update records are not readable yet.",
        Platform::BattleNet => "Battle.net's update records are not supported yet.",
        Platform::Riot => {
            "The Riot Client checks for patches when it opens; its saved status is not kept current."
        }
        Platform::Rockstar => "The Rockstar launcher's per-game update records are not readable yet.",
        Platform::Gog => "GOG Galaxy's update records are not supported yet.",
    }
}

fn program_data() -> PathBuf {
    std::env::var_os("ProgramData")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\ProgramData"))
}

fn program_files_x86() -> PathBuf {
    std::env::var_os("ProgramFiles(x86)")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Program Files (x86)"))
}

fn open_program(path: PathBuf) -> HandOff {
    HandOff {
        target: HandOffTarget::Program {
            path,
            args: Vec::new(),
        },
        effect: HandOffEffect::OpensLauncher,
        verified: false,
    }
}

fn existing(path: PathBuf) -> Option<PathBuf> {
    path.is_file().then_some(path)
}

/// Reads one string value from a small JSON document without a JSON library.
/// Enough for `RiotClientInstalls.json`; returns `None` on anything unusual.
pub fn json_string_field(text: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let after = &text[text.find(&needle)? + needle.len()..];
    let after = after.trim_start().strip_prefix(':')?.trim_start();
    let body = after.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = body.chars();
    loop {
        match chars.next()? {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                '\\' => out.push('\\'),
                '/' => out.push('/'),
                '"' => out.push('"'),
                _ => return None,
            },
            c => out.push(c),
        }
    }
}

/// Finds the launcher for a platform, if installed. `Some(None)` means it is
/// installed but no program to open was found.
fn detect(platform: Platform) -> Option<Option<HandOff>> {
    let lm = Hive::LocalMachine;
    match platform {
        Platform::Steam => None,
        Platform::Epic => {
            let exe = program_files_x86()
                .join(r"Epic Games\Launcher\Portal\Binaries\Win64\EpicGamesLauncher.exe");
            let present = program_data().join(r"Epic\EpicGamesLauncher").is_dir()
                || sys::reg_key_exists(lm, r"SOFTWARE\WOW6432Node\Epic Games\EpicGamesLauncher")
                || exe.is_file();
            present.then(|| existing(exe).map(open_program))
        }
        Platform::Xbox => sys::reg_key_exists(
            lm,
            r"SOFTWARE\Microsoft\GamingServices\PackageRepository\Root",
        )
        .then(|| {
            Some(HandOff {
                target: HandOffTarget::Uri("ms-windows-store://downloadsandupdates".into()),
                effect: HandOffEffect::OpensDownloads,
                verified: false,
            })
        }),
        Platform::Ubisoft => {
            let dir = sys::reg_string(lm, r"SOFTWARE\WOW6432Node\Ubisoft\Launcher", "InstallDir")?;
            Some(existing(Path::new(&dir).join("UbisoftConnect.exe")).map(open_program))
        }
        Platform::Ea => {
            let exe = sys::reg_string(
                lm,
                r"SOFTWARE\WOW6432Node\Electronic Arts\EA Desktop",
                "DesktopAppPath",
            )?;
            Some(existing(PathBuf::from(exe)).map(open_program))
        }
        Platform::BattleNet => {
            let exe = program_files_x86().join(r"Battle.net\Battle.net Launcher.exe");
            let present = exe.is_file()
                || sys::reg_key_exists(
                    lm,
                    r"SOFTWARE\WOW6432Node\Blizzard Entertainment\Battle.net",
                );
            present.then(|| existing(exe).map(open_program))
        }
        Platform::Riot => {
            let json =
                std::fs::read(program_data().join(r"Riot Games\RiotClientInstalls.json")).ok()?;
            let text = String::from_utf8_lossy(&json);
            Some(
                json_string_field(&text, "rc_default")
                    .and_then(|p| existing(PathBuf::from(p)))
                    .map(open_program),
            )
        }
        Platform::Rockstar => {
            let dir = sys::reg_string(
                lm,
                r"SOFTWARE\WOW6432Node\Rockstar Games\Launcher",
                "InstallFolder",
            )?;
            Some(existing(Path::new(&dir).join("Launcher.exe")).map(open_program))
        }
        Platform::Gog => {
            let dir = sys::reg_string(
                lm,
                r"SOFTWARE\WOW6432Node\GOG.com\GalaxyClient\paths",
                "client",
            )?;
            Some(existing(Path::new(&dir).join("GalaxyClient.exe")).map(open_program))
        }
    }
}

/// The status of a platform that has no proven signal.
pub fn status(platform: Platform) -> PlatformStatus {
    match detect(platform) {
        None => PlatformStatus::NotInstalled,
        Some(open_launcher) => PlatformStatus::CannotCheck {
            reason: reason(platform),
            open_launcher,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_riot_client_path() {
        let text = "{\n    \"associated_client\": {\n        \"X:/Games/Product/live/\": \"X:/Riot/RiotClientServices.exe\"\n    },\n    \"rc_default\": \"X:/Riot/RiotClientServices.exe\"\n}";
        assert_eq!(
            json_string_field(text, "rc_default").as_deref(),
            Some("X:/Riot/RiotClientServices.exe")
        );
        assert_eq!(
            json_string_field("{\"a\": \"C:\\\\x\\/y\"}", "a").as_deref(),
            Some("C:\\x/y")
        );
        assert_eq!(json_string_field("{\"a\": 5}", "a"), None);
        assert_eq!(json_string_field("{\"a\": \"open", "a"), None);
    }

    #[test]
    fn every_platform_has_a_reason() {
        for p in Platform::ALL {
            assert!(!reason(p).is_empty());
            assert!(!reason(p).to_lowercase().contains("up to date"));
        }
    }

    #[test]
    fn non_steam_platforms_never_report_checked() {
        for p in Platform::ALL.into_iter().filter(|p| *p != Platform::Steam) {
            assert!(!matches!(status(p), PlatformStatus::Checked { .. }));
        }
    }
}
