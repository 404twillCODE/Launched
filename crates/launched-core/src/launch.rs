//! Launching games and a few safe shell helpers. No shell strings are ever built from data.

use crate::detect::is_safe_uri;
use crate::model::*;
use crate::util;
use std::path::{Path, PathBuf};

mod battlestate;

#[derive(Debug, Clone)]
pub struct LaunchOutcome {
    pub pid: Option<u32>,
    pub note: Option<String>,
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// `ShellExecuteW "open"`. Returns a human error on failure.
pub fn shell_open(target: &str, args: Option<&str>, cwd: Option<&Path>) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    let verb = wide("open");
    let file = wide(target);
    let a = args.map(wide);
    let d = cwd.map(|c| wide(&c.to_string_lossy()));
    let r = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            a.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
            d.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
            1,
        )
    } as isize;
    if r > 32 {
        return Ok(());
    }
    Err(match r {
        2 | 3 => "The file or program could not be found.".into(),
        5 => "Windows denied access to this program.".into(),
        26..=31 => {
            "Windows has no program registered for this launch link. The game's launcher may not be installed.".into()
        }
        other => format!("Windows could not start it (code {other})."),
    })
}

/// Starts an install. Validates everything first and returns plain-language errors.
pub fn launch(install: &Install) -> Result<LaunchOutcome, String> {
    if !install.available {
        return Err(
            match install.install_dir.as_deref().or(install.exe.as_deref()) {
                Some(p) if !crate::db::drive_root_present(p) => {
                    format!(
                        "The drive for {} is not connected. Reconnect it and try again.",
                        p.display()
                    )
                }
                Some(p) => format!(
                    "The game files are no longer at {}. It may have been uninstalled or moved.",
                    p.display()
                ),
                None => "This game is marked as unavailable.".into(),
            },
        );
    }
    if let Some((redirected, note)) = battlestate::redirect(install)? {
        let mut outcome = launch(&redirected)?;
        outcome.note = Some(note);
        return Ok(outcome);
    }
    match &install.launch {
        Launch::Uri(u) => {
            if !is_safe_uri(u) {
                return Err(
                    "This launch link is not on the list of supported launcher protocols.".into(),
                );
            }
            let note = match shell_open(u, None, None) {
                Ok(()) => format!("Opened through {}", install.platform.label()),
                Err(_) if install.platform == Platform::Epic => {
                    open_launcher(Platform::Epic)?;
                    "Opened Epic Games Launcher. Select the game and press Play there.".into()
                }
                Err(error) => {
                    return Err(format!(
                        "{error} ({} launcher link)",
                        install.platform.label()
                    ))
                }
            };
            Ok(LaunchOutcome {
                pid: None,
                note: Some(note),
            })
        }
        Launch::Exe(p) => {
            util::validate_exe_path(p)
                .map_err(|e| format!("Cannot launch {}: {e}", p.display()))?;
            let args = util::split_args(&install.launch_args);
            let cwd: PathBuf = match &install.working_dir {
                Some(w) if w.is_dir() => w.clone(),
                Some(w) => {
                    return Err(format!(
                        "The configured working directory {} does not exist.",
                        w.display()
                    ))
                }
                None => p
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| PathBuf::from("C:\\")),
            };
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if ext == "lnk" {
                shell_open(&p.to_string_lossy(), None, Some(&cwd))?;
                return Ok(LaunchOutcome {
                    pid: None,
                    note: None,
                });
            }
            match std::process::Command::new(p)
                .args(&args)
                .current_dir(&cwd)
                .spawn()
            {
                Ok(child) => Ok(LaunchOutcome {
                    pid: Some(child.id()),
                    note: None,
                }),
                Err(e) if e.raw_os_error() == Some(740) => {
                    // The game manifest requires administrator rights; let Windows show its own UAC prompt.
                    let joined = install.launch_args.clone();
                    shell_open(
                        &p.to_string_lossy(),
                        if joined.is_empty() {
                            None
                        } else {
                            Some(&joined)
                        },
                        Some(&cwd),
                    )?;
                    Ok(LaunchOutcome {
                        pid: None,
                        note: Some(
                            "Windows asked for administrator approval for this game.".into(),
                        ),
                    })
                }
                Err(e) => Err(format!("Could not start {}: {e}", p.display())),
            }
        }
    }
}

/// Opens the launcher application of a platform (used by the Platforms page).
pub fn open_launcher(platform: Platform) -> Result<(), String> {
    if platform == Platform::Epic {
        if let Some(path) = crate::detect::launcher_status()
            .into_iter()
            .find(|s| s.platform == platform)
            .and_then(|s| s.path)
        {
            return shell_open(&path.to_string_lossy(), None, None);
        }
    }
    if let Some(uri) = crate::detect::launcher_launch_uri(platform) {
        return shell_open(uri, None, None);
    }
    crate::detect::launcher_status()
        .into_iter()
        .find(|l| l.platform == platform)
        .and_then(|l| l.path)
        .ok_or_else(|| format!("{} does not appear to be installed.", platform.label()))
        .and_then(|p| shell_open(&p.to_string_lossy(), None, None))
}

pub fn open_folder(path: &Path) -> Result<(), String> {
    let target = if path.is_dir() {
        path
    } else {
        path.parent().ok_or("no folder")?
    };
    if !target.is_dir() {
        return Err(format!("{} does not exist.", target.display()));
    }
    std::process::Command::new("explorer.exe")
        .arg(target)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub fn reveal_file(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err(format!("{} does not exist.", path.display()));
    }
    std::process::Command::new("explorer.exe")
        .arg(format!("/select,{}", path.display()))
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Creates `<Desktop>\<title>.lnk` that runs the current launcher with `--launch <game_id>`.
/// Data reaches PowerShell only through environment variables, never through the command text.
pub fn create_desktop_shortcut(
    title: &str,
    game_id: i64,
    launched_exe: &Path,
) -> Result<PathBuf, String> {
    let desktop = std::env::var_os("USERPROFILE")
        .map(|u| PathBuf::from(u).join("Desktop"))
        .filter(|d| d.is_dir())
        .ok_or("Could not find the Desktop folder")?;
    let safe: String = title
        .chars()
        .map(|c| {
            if "<>:\"/\\|?*".contains(c) || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let mut link = desktop.join(format!("{}.lnk", safe.trim()));
    let mut n = 2;
    while link.exists() {
        // never overwrite a shortcut that is already there (for example the installer's own)
        link = desktop.join(format!("{} ({n}).lnk", safe.trim()));
        n += 1;
    }
    let script = "$s=(New-Object -ComObject WScript.Shell).CreateShortcut($env:SW_LINK);\
        $s.TargetPath=$env:SW_EXE;$s.Arguments=$env:SW_ARGS;$s.WorkingDirectory=Split-Path $env:SW_EXE;\
        $s.IconLocation=$env:SW_EXE+',0';$s.Description=$env:SW_DESC;$s.Save()";
    let out = std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            script,
        ])
        .env("SW_LINK", &link)
        .env("SW_EXE", launched_exe)
        .env("SW_ARGS", format!("--launch {game_id}"))
        .env("SW_DESC", format!("Launch {safe} with Launched"))
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() && link.exists() {
        Ok(link)
    } else {
        Err(format!(
            "Shortcut creation failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ))
    }
}

/// Registers/unregisters the app to start with Windows (per-user Run key; no admin needed).
pub fn set_run_at_startup(enabled: bool, exe: &Path, minimized: bool) -> Result<(), String> {
    use winreg::enums::*;
    use winreg::RegKey;
    let k = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(
            "Software\\Microsoft\\Windows\\CurrentVersion\\Run",
            KEY_SET_VALUE,
        )
        .map_err(|e| e.to_string())?;
    if enabled {
        let mut v = format!("\"{}\"", exe.display());
        if minimized {
            v.push_str(" --minimized");
        }
        k.set_value("Launched", &v).map_err(|e| e.to_string())?;
        match k.delete_value("Stowaway") {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    } else {
        for name in ["Launched", "Stowaway"] {
            match k.delete_value(name) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.to_string()),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn install(launch: Launch, available: bool) -> Install {
        Install {
            id: 1,
            game_id: 1,
            platform: Platform::Standalone,
            external_id: None,
            install_dir: Some(PathBuf::from("Z:\\gone\\game")),
            exe: None,
            launch,
            launch_args: String::new(),
            working_dir: None,
            size_bytes: None,
            installed_at: None,
            confidence: 1.0,
            source: String::new(),
            status: InstallStatus::Confirmed,
            available,
            is_default: true,
            steam_appid: None,
        }
    }

    #[test]
    fn unavailable_explains_why() {
        let e = launch(&install(Launch::Exe("Z:\\gone\\game\\g.exe".into()), false)).unwrap_err();
        assert!(
            e.contains("not connected") || e.contains("no longer"),
            "{e}"
        );
    }

    #[test]
    fn rejects_unsafe_uri_and_missing_exe() {
        assert!(launch(&install(Launch::Uri("cmd://calc".into()), true)).is_err());
        let e = launch(&install(
            Launch::Exe("C:\\definitely\\missing.exe".into()),
            true,
        ))
        .unwrap_err();
        assert!(e.contains("does not exist"), "{e}");
    }

    #[test]
    fn launches_a_real_executable_with_args() {
        let mut i = install(Launch::Exe("C:\\Windows\\System32\\cmd.exe".into()), true);
        i.launch_args = "/c exit 0".into();
        let out = launch(&i).unwrap();
        assert!(out.pid.is_some());
    }

    #[test]
    fn bad_working_dir_is_reported() {
        let mut i = install(Launch::Exe("C:\\Windows\\System32\\cmd.exe".into()), true);
        i.working_dir = Some(PathBuf::from("C:\\no\\such\\dir"));
        assert!(launch(&i).unwrap_err().contains("working directory"));
    }
}
