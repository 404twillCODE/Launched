//! The helper side: waits for the app to close, swaps the executable and starts it again.
//! Runs from a copy of the old executable, before any window, database or WebView2.

use crate::stage::{Plan, StagedUpdate, UPDATES_DIR};
use crate::verify::verify_file;
use std::ffi::OsString;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// `launched.exe --apply-update <plan> [--no-restart]` runs the helper. The same
/// arguments as Launched 1.
pub const APPLY_FLAG: &str = "--apply-update";
pub const NO_RESTART_FLAG: &str = "--no-restart";

/// Starts the helper. Exit the app straight away afterwards: the helper waits up to two
/// minutes for it to close. `restart`: reopen Launched once the new version is in place;
/// `false` installs quietly while the app is closing.
pub fn start(staged: &StagedUpdate, restart: bool) -> Result<(), String> {
    let mut cmd = Command::new(&staged.helper);
    cmd.arg(APPLY_FLAG).arg(&staged.plan);
    if !restart {
        cmd.arg(NO_RESTART_FLAG);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Could not start the updater: {e}"))
}

/// The plan path and whether to restart, when these arguments ask for the helper.
fn helper_args(args: &[OsString]) -> Option<Result<(PathBuf, bool), String>> {
    if args.get(1).is_none_or(|a| a != APPLY_FLAG) {
        return None;
    }
    let restart = !args.iter().skip(2).any(|a| a == NO_RESTART_FLAG);
    Some(
        args.get(2)
            .filter(|p| *p != NO_RESTART_FLAG)
            .map(|p| (PathBuf::from(p), restart))
            .ok_or_else(|| "Missing update plan".to_string()),
    )
}

/// Call first in `main`. Returns the exit code when this process is the update helper,
/// `None` for a normal start. Shows a message for a failed update unless it was a quiet
/// install on close.
pub fn run_helper_if_requested() -> Option<i32> {
    let args: Vec<OsString> = std::env::args_os().collect();
    let request = helper_args(&args)?;
    let restart = request.as_ref().map(|(_, r)| *r).unwrap_or(true);
    match request.and_then(|(plan, restart)| apply_update(&plan, restart)) {
        Ok(()) => Some(0),
        Err(e) => {
            if restart {
                crate::win::error_box("Launched update", &e);
            }
            Some(1)
        }
    }
}

fn read_plan(plan: &Path) -> Result<Plan, String> {
    let bytes = fs::read(plan).map_err(|e| e.to_string())?;
    let p: Plan = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    let is_exe = p
        .target
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("exe"));
    if !p.target.is_absolute()
        || !p.download.is_absolute()
        || !p.data_root.is_absolute()
        || !is_exe
        || !p.download.starts_with(p.data_root.join(UPDATES_DIR))
    {
        return Err("Invalid update paths".into());
    }
    Ok(p)
}

/// Applies a staged update. Normally reached through [`run_helper_if_requested`].
pub fn apply_update(plan: &Path, restart: bool) -> Result<(), String> {
    let p = read_plan(plan)?;
    verify_file(&p.download, &p.sha256)?;
    wait_for_parent(p.parent_pid)?;
    let backup = match replace(&p.download, &p.target, &p.sha256) {
        Ok(backup) => backup,
        Err(error) => {
            // The app has already closed. Reopen the unchanged one.
            if restart {
                let _ = launch(&p.target);
            }
            return Err(error);
        }
    };
    if !restart {
        let _ = fs::remove_file(backup);
        let _ = fs::remove_file(&p.download);
        let _ = fs::remove_file(plan);
        return Ok(());
    }
    if let Err(e) = launch(&p.target) {
        let _ = fs::remove_file(&p.target);
        fs::rename(&backup, &p.target).map_err(|r| {
            format!(
                "Restart failed: {e}. Restore {} manually: {r}",
                backup.display()
            )
        })?;
        let _ = launch(&p.target);
        return Err(format!(
            "The new app could not start. The previous version was restored: {e}"
        ));
    }
    let _ = fs::remove_file(backup);
    let _ = fs::remove_file(&p.download);
    let _ = fs::remove_file(plan);
    Ok(())
}

/// Starts the app with no arguments and this process's environment, so a data folder
/// override (`LAUNCHED_DATA` and the like) carries over.
fn launch(target: &Path) -> std::io::Result<()> {
    let mut cmd = Command::new(target);
    if let Some(dir) = target.parent() {
        cmd.current_dir(dir);
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
}

#[cfg(windows)]
fn wait_for_parent(pid: u32) -> Result<(), String> {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, ERROR_INVALID_PARAMETER, WAIT_OBJECT_0},
        System::Threading::{OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE},
    };
    if pid == std::process::id() {
        return Err("Updater cannot wait for itself".into());
    }
    // SYNCHRONIZE only: the parent is never terminated or changed.
    // SAFETY: plain Win32 call with no pointers.
    let handle = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
    if handle.is_null() {
        let error = std::io::Error::last_os_error();
        return if error.raw_os_error() == Some(ERROR_INVALID_PARAMETER as i32) {
            Ok(()) // already gone
        } else {
            Err(error.to_string())
        };
    }
    // SAFETY: `handle` is a valid process handle owned here and closed once.
    let status = unsafe { WaitForSingleObject(handle, 120_000) };
    unsafe {
        CloseHandle(handle);
    }
    if status == WAIT_OBJECT_0 {
        Ok(())
    } else {
        Err("Launched did not close in time. Your current app was kept.".into())
    }
}

#[cfg(not(windows))]
fn wait_for_parent(pid: u32) -> Result<(), String> {
    if pid == std::process::id() {
        return Err("Updater cannot wait for itself".into());
    }
    Ok(())
}

/// Copies the new file beside the app first, so a portable copy on another drive works,
/// and keeps the old executable until the swap has succeeded.
fn replace(download: &Path, target: &Path, expected: &str) -> Result<PathBuf, String> {
    replace_with(download, target, expected, |from, to| fs::rename(from, to))
}

fn replace_with(
    download: &Path,
    target: &Path,
    expected: &str,
    mut rename: impl FnMut(&Path, &Path) -> std::io::Result<()>,
) -> Result<PathBuf, String> {
    let fresh = target.with_extension(format!("update-{}.new", std::process::id()));
    let backup = target.with_extension(format!("update-{}.bak", std::process::id()));
    let mut src = File::open(download).map_err(|e| e.to_string())?;
    let mut dest = File::options()
        .write(true)
        .create_new(true)
        .open(&fresh)
        .map_err(|e| format!("Cannot write beside the app: {e}"))?;
    let copied = std::io::copy(&mut src, &mut dest).and_then(|_| dest.sync_all());
    drop(dest);
    if let Err(e) = copied {
        let _ = fs::remove_file(&fresh);
        return Err(e.to_string());
    }
    if let Err(e) = verify_file(&fresh, expected) {
        let _ = fs::remove_file(&fresh);
        return Err(e);
    }
    if let Err(e) = rename(target, &backup) {
        let _ = fs::remove_file(&fresh);
        return Err(format!(
            "Close other Launched windows and retry the update: {e}"
        ));
    }
    if let Err(e) = rename(&fresh, target) {
        let restored = rename(&backup, target);
        let _ = fs::remove_file(&fresh);
        return Err(match restored {
            Ok(()) => format!("Could not replace the app; the previous version was restored: {e}"),
            Err(r) => format!(
                "Could not replace the app: {e}. The previous executable is at {} ({r}).",
                backup.display()
            ),
        });
    }
    Ok(backup)
}

/// Removes staging folders in `data_root\updates` older than an hour, including the one
/// a finished helper leaves behind. Returns how many were removed. Never touches the
/// executable or its backups.
pub fn cleanup(data_root: &Path) -> usize {
    let Ok(entries) = fs::read_dir(data_root.join(UPDATES_DIR)) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|e| {
            e.metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age > Duration::from_secs(3600))
        })
        .filter(|e| fs::remove_dir_all(e.path()).is_ok())
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    fn os(args: &[&str]) -> Vec<OsString> {
        args.iter().map(OsString::from).collect()
    }

    #[test]
    fn helper_arguments_match_launched_1() {
        assert!(helper_args(&os(&["launched.exe"])).is_none());
        assert!(helper_args(&os(&["launched.exe", "--minimized"])).is_none());
        assert!(helper_args(&os(&["launched.exe", "x", APPLY_FLAG])).is_none());
        let (plan, restart) = helper_args(&os(&["a.exe", APPLY_FLAG, "C:\\p.json"]))
            .unwrap()
            .unwrap();
        assert_eq!(plan, PathBuf::from("C:\\p.json"));
        assert!(restart);
        let (_, restart) = helper_args(&os(&["a.exe", APPLY_FLAG, "C:\\p.json", NO_RESTART_FLAG]))
            .unwrap()
            .unwrap();
        assert!(!restart);
        assert!(helper_args(&os(&["a.exe", APPLY_FLAG])).unwrap().is_err());
        assert!(helper_args(&os(&["a.exe", APPLY_FLAG, NO_RESTART_FLAG]))
            .unwrap()
            .is_err());
    }

    #[test]
    fn plans_must_stay_inside_the_staging_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("data");
        let write = |target: &Path, download: &Path| {
            let plan = dir.path().join("update.json");
            let body = serde_json::json!({"parent_pid":1,"target":target,"download":download,
                "sha256":"00","data_root":root});
            fs::write(&plan, body.to_string()).unwrap();
            read_plan(&plan)
        };
        let target = dir.path().join("launched.exe");
        let staged = root.join("updates/2.0.0-1-1/download.exe");
        assert!(write(&target, &staged).is_ok());
        assert!(write(&target, &dir.path().join("elsewhere.exe")).is_err());
        assert!(write(&dir.path().join("launched.dll"), &staged).is_err());
        assert!(write(Path::new("launched.exe"), &staged).is_err());
    }

    #[test]
    fn replacement_keeps_a_backup_and_leaves_data_alone() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("launched.exe");
        let source = dir.path().join("download.exe");
        let library = dir.path().join("data/library.db");
        fs::create_dir_all(library.parent().unwrap()).unwrap();
        fs::write(&library, b"my library").unwrap();
        fs::write(dir.path().join("portable.flag"), b"").unwrap();
        fs::write(&target, b"old executable").unwrap();
        fs::write(&source, b"MZnew executable").unwrap();
        let hash = format!("{:x}", Sha256::digest(b"MZnew executable"));
        let backup = replace(&source, &target, &hash).unwrap();
        assert_eq!(fs::read(&target).unwrap(), b"MZnew executable");
        assert_eq!(fs::read(backup).unwrap(), b"old executable");
        assert_eq!(fs::read(library).unwrap(), b"my library");
        assert!(dir.path().join("portable.flag").is_file());
    }

    #[test]
    fn a_bad_download_never_replaces_the_app() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("launched.exe");
        fs::write(&target, b"old executable").unwrap();
        assert!(replace(&dir.path().join("missing.exe"), &target, "bad").is_err());
        let source = dir.path().join("download.exe");
        fs::write(&source, b"MZsomething else").unwrap();
        assert!(replace(&source, &target, &"0".repeat(64)).is_err());
        assert_eq!(fs::read(&target).unwrap(), b"old executable");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn a_failed_swap_restores_the_previous_executable() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("launched.exe");
        let source = dir.path().join("download.exe");
        fs::write(&target, b"previous version").unwrap();
        fs::write(&source, b"MZnew version").unwrap();
        let hash = format!("{:x}", Sha256::digest(b"MZnew version"));
        let mut moves = 0;
        let result = replace_with(&source, &target, &hash, |from, to| {
            moves += 1;
            if moves == 2 {
                Err(std::io::Error::other("fixture: replacement failed"))
            } else {
                fs::rename(from, to)
            }
        });
        assert!(result
            .unwrap_err()
            .contains("previous version was restored"));
        assert_eq!(moves, 3);
        assert_eq!(fs::read(target).unwrap(), b"previous version");
    }

    #[test]
    fn cleanup_keeps_recent_staging_folders() {
        let dir = tempfile::tempdir().unwrap();
        let stage = dir.path().join("updates/2.0.0-1-1");
        fs::create_dir_all(&stage).unwrap();
        assert_eq!(cleanup(dir.path()), 0);
        assert!(stage.is_dir());
        assert_eq!(cleanup(&dir.path().join("missing")), 0);
    }
}
