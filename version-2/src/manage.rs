//! Opening an installed game's folder. Uninstalling is planned by the `space` crate
//! (see `care.rs`).

use crate::store::ManageRow;
use std::path::{Path, PathBuf};

/// Windows' Installed apps page.
pub const INSTALLED_APPS: &str = space::uninstall::INSTALLED_APPS;

/// The folder to show for a game, checked to be a real local folder.
pub fn folder(g: &ManageRow) -> Result<PathBuf, String> {
    let dir = g
        .install_dir
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            (g.launch_kind == "exe")
                .then(|| Path::new(&g.launch_target).parent().map(Path::to_path_buf))
                .flatten()
        })
        .ok_or("Launched does not know where this game is installed.")?;
    if !crate::paths::is_drive_path(&dir) {
        return Err("The game's folder is not a local folder.".into());
    }
    if !dir.is_dir() {
        return Err(format!("{} is no longer there.", dir.display()));
    }
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(platform: &str, target: &str) -> ManageRow {
        ManageRow {
            title: "Test Game".into(),
            platform: platform.into(),
            launch_kind: if target.contains("://") { "uri" } else { "exe" }.into(),
            launch_target: target.into(),
            ..Default::default()
        }
    }

    #[test]
    fn folders_are_checked() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("game.exe");
        let mut g = game("standalone", &exe.to_string_lossy());
        assert_eq!(folder(&g).unwrap(), dir.path());
        g.install_dir = Some(dir.path().to_string_lossy().into_owned());
        assert_eq!(folder(&g).unwrap(), dir.path());
        g.install_dir = Some("\\\\server\\share\\game".into());
        assert!(folder(&g).unwrap_err().contains("local"));
        g.install_dir = Some("C:/no/such/folder/here".into());
        assert!(folder(&g).unwrap_err().contains("no longer"));
        assert!(folder(&game("steam", "steam://rungameid/1")).is_err());
    }
}
