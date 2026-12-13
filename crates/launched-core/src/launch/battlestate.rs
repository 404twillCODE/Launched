//! Tarkov needs the official launcher to prepare authentication and BattlEye.
//! Resolve at launch time so existing library entries also receive the fix.

use crate::model::{Install, Launch};
use std::path::{Path, PathBuf};
use winreg::{enums::*, RegKey};

fn game_name(path: &Path) -> Option<&'static str> {
    match path.file_name()?.to_str()?.to_ascii_lowercase().as_str() {
        "escapefromtarkov.exe" | "escapefromtarkov_be.exe" => Some("Escape from Tarkov"),
        "escapefromtarkovarena.exe" | "escapefromtarkovarena_be.exe" => {
            Some("Escape from Tarkov: Arena")
        }
        _ => None,
    }
}

fn launcher_candidates(game: &Path) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(dir) = game.parent() {
        // Steam bundles its own launcher; standalone installs commonly share a parent.
        candidates.push(dir.join("launcher/BsgLauncher.exe"));
        if let Some(parent) = dir.parent() {
            candidates.push(parent.join("BsgLauncher/BsgLauncher.exe"));
        }
    }
    for (hive, view) in [
        (HKEY_CURRENT_USER, KEY_READ),
        (HKEY_LOCAL_MACHINE, KEY_READ | KEY_WOW64_32KEY),
        (HKEY_LOCAL_MACHINE, KEY_READ | KEY_WOW64_64KEY),
    ] {
        let Ok(root) = RegKey::predef(hive).open_subkey_with_flags(
            "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall",
            view,
        ) else {
            continue;
        };
        for key in root.enum_keys().flatten() {
            let Ok(k) = root.open_subkey(key) else {
                continue;
            };
            let name: String = k.get_value("DisplayName").unwrap_or_default();
            if name
                .to_ascii_lowercase()
                .starts_with("battlestate games launcher")
            {
                if let Ok(dir) = k.get_value::<String, _>("InstallLocation") {
                    candidates
                        .push(Path::new(dir.trim().trim_matches('"')).join("BsgLauncher.exe"));
                }
            }
        }
    }
    candidates
}

fn redirect_to(install: &Install, launcher: &Path) -> Install {
    let mut redirected = install.clone();
    redirected.launch = Launch::Exe(launcher.to_path_buf());
    redirected.working_dir = launcher.parent().map(Path::to_path_buf);
    // Game arguments (including authentication arguments) do not belong to the launcher.
    redirected.launch_args.clear();
    redirected
}

pub(super) fn redirect(install: &Install) -> Result<Option<(Install, String)>, String> {
    let Launch::Exe(game) = &install.launch else {
        return Ok(None);
    };
    let Some(name) = game_name(game) else {
        return Ok(None);
    };
    crate::util::validate_exe_path(game)
        .map_err(|e| format!("Cannot launch {}: {e}", game.display()))?;
    let launcher = launcher_candidates(game)
        .into_iter()
        .find(|p| p.is_file())
        .ok_or_else(|| {
            format!(
            "{name} needs the Battlestate Games Launcher to start authentication and BattlEye. \
             Install or repair the official launcher, then try again."
        )
        })?;
    Ok(Some((
        redirect_to(install, &launcher),
        format!("Opened Battlestate Games Launcher. Select {name} and press Play there to start BattlEye."),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_both_games_and_battleye_bootstraps_only() {
        for exe in [
            "EscapeFromTarkov.exe",
            "ESCAPEFROMTARKOV_BE.EXE",
            "EscapeFromTarkovArena.exe",
            "EscapeFromTarkovArena_BE.exe",
        ] {
            assert!(game_name(Path::new(exe)).is_some(), "{exe}");
        }
        for exe in ["BsgLauncher.exe", "TarkovTool.exe", "OtherGame.exe"] {
            assert!(game_name(Path::new(exe)).is_none(), "{exe}");
        }
    }

    #[test]
    fn redirects_existing_entry_without_changing_tracking_paths() {
        let mut install = super::super::tests::install(
            Launch::Exe("D:/Games/EFT/EscapeFromTarkov.exe".into()),
            true,
        );
        install.exe = Some("D:/Games/EFT/EscapeFromTarkov.exe".into());
        install.launch_args = "-some-game-argument".into();
        let launcher = Path::new("D:/Games/BsgLauncher/BsgLauncher.exe");
        let redirected = redirect_to(&install, launcher);
        assert!(matches!(redirected.launch, Launch::Exe(ref p) if p == launcher));
        assert_eq!(redirected.exe, install.exe);
        assert_eq!(redirected.install_dir, install.install_dir);
        assert_eq!(redirected.working_dir.as_deref(), launcher.parent());
        assert!(redirected.launch_args.is_empty());
    }
}
