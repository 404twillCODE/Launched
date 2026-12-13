//! GitHub release updates and a native Rust replacement helper. No shell scripts.

use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

const RELEASES: &str = "https://api.github.com/repos/404twillCODE/Launched/releases/latest";
const DOWNLOADS: &str = "https://github.com/404twillCODE/Launched/releases/download/";
/// The repository was renamed; releases published before the rename keep this address.
const LEGACY_DOWNLOADS: &str = "https://github.com/404twillCODE/stowaway/releases/download/";
const MAX_DOWNLOAD: u64 = 150 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct Release {
    pub version: Version,
    pub page: String,
    asset_url: String,
    asset_name: String,
    asset_size: u64,
    checksums_url: String,
}

#[derive(Debug)]
pub struct StagedUpdate {
    pub helper: PathBuf,
    pub plan: PathBuf,
}

#[derive(Serialize, Deserialize)]
struct Plan {
    parent_pid: u32,
    target: PathBuf,
    download: PathBuf,
    sha256: String,
    data_root: PathBuf,
}

fn agent(timeout: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(timeout)))
        .user_agent("Launched-GameLauncher")
        .build()
        .into()
}

fn release_from_json(v: &Value, current: &str) -> Result<Option<Release>, String> {
    if v["draft"].as_bool() == Some(true) || v["prerelease"].as_bool() == Some(true) {
        return Ok(None);
    }
    let tag = v["tag_name"].as_str().ok_or("Release has no version")?;
    let version = Version::parse(tag.trim_start_matches('v')).map_err(|e| e.to_string())?;
    let current = Version::parse(current).map_err(|e| e.to_string())?;
    if version <= current || !version.pre.is_empty() {
        return Ok(None);
    }
    let new_name = format!("launched-{version}-x64.exe");
    let legacy_name = format!("stowaway-{version}-x64.exe");
    let assets = v["assets"].as_array().ok_or("Release has no downloads")?;
    let asset = |name: &str| {
        assets
            .iter()
            .find(|a| a["name"].as_str() == Some(name))
            .ok_or_else(|| format!("Release is missing {name}"))
    };
    let (asset_name, executable) = match asset(&new_name) {
        Ok(executable) => (new_name, executable),
        Err(_) => (legacy_name.clone(), asset(&legacy_name)?),
    };
    let trusted_url = |a: &Value| -> Result<String, String> {
        let url = a["browser_download_url"]
            .as_str()
            .ok_or("Download has no URL")?;
        if ![DOWNLOADS, LEGACY_DOWNLOADS]
            .iter()
            .any(|base| url.starts_with(&format!("{base}{tag}/")))
        {
            return Err("Release download is outside the Launched repository".into());
        }
        Ok(url.to_string())
    };
    let asset_size = executable["size"]
        .as_u64()
        .filter(|s| *s > 0 && *s <= MAX_DOWNLOAD)
        .ok_or("Release executable has an invalid size")?;
    Ok(Some(Release {
        page: format!("https://github.com/404twillCODE/Launched/releases/tag/{tag}"),
        version,
        asset_url: trusted_url(executable)?,
        asset_name,
        asset_size,
        checksums_url: trusted_url(asset("SHA256SUMS.txt")?)?,
    }))
}

pub fn check() -> Result<Option<Release>, String> {
    let mut response = agent(10)
        .get(RELEASES)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| match e {
            ureq::Error::StatusCode(404) => "No releases have been published yet.".into(),
            other => other.to_string(),
        })?;
    let value: Value = response
        .body_mut()
        .with_config()
        .limit(2 * 1024 * 1024)
        .read_json()
        .map_err(|e| e.to_string())?;
    release_from_json(&value, env!("CARGO_PKG_VERSION"))
}

fn checksum(text: &str, name: &str) -> Result<String, String> {
    text.lines()
        .find_map(|line| {
            let mut fields = line.split_whitespace();
            let digest = fields.next()?;
            let file = fields.next()?.trim_start_matches('*');
            (file == name && digest.len() == 64 && digest.bytes().all(|b| b.is_ascii_hexdigit()))
                .then(|| digest.to_ascii_lowercase())
        })
        .ok_or_else(|| format!("No valid SHA-256 checksum for {name}"))
}

fn verify(path: &Path, expected: &str) -> Result<(), String> {
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let size = file.metadata().map_err(|e| e.to_string())?.len();
    if !(2..=MAX_DOWNLOAD).contains(&size) {
        return Err("Invalid update file size".into());
    }
    let mut magic = [0u8; 2];
    file.read_exact(&mut magic).map_err(|e| e.to_string())?;
    if magic != *b"MZ" {
        return Err("The download is not a Windows executable".into());
    }
    let mut hash = Sha256::new();
    hash.update(magic);
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buffer).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
    }
    if format!("{:x}", hash.finalize()) != expected {
        return Err("The update checksum did not match. Nothing was installed.".into());
    }
    Ok(())
}

pub fn download(
    release: &Release,
    root: &Path,
    progress: impl Fn(u64, u64),
) -> Result<StagedUpdate, String> {
    let ag = agent(180);
    let sums = ag
        .get(&release.checksums_url)
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .with_config()
        .limit(64 * 1024)
        .read_to_string()
        .map_err(|e| e.to_string())?;
    let digest = checksum(&sums, &release.asset_name)?;
    let target = std::env::current_exe().map_err(|e| e.to_string())?;
    let stage = root.join("updates").join(format!(
        "{}-{}-{}",
        release.version,
        stowaway_core::model::now_ts(),
        std::process::id()
    ));
    fs::create_dir_all(&stage).map_err(|e| e.to_string())?;
    let part = stage.join("download.part");
    let downloaded = stage.join("download.exe");
    let result = (|| {
        let mut response = ag
            .get(&release.asset_url)
            .call()
            .map_err(|e| e.to_string())?;
        let mut reader = response
            .body_mut()
            .with_config()
            .limit(MAX_DOWNLOAD)
            .reader();
        let mut out = File::options()
            .write(true)
            .create_new(true)
            .open(&part)
            .map_err(|e| e.to_string())?;
        let mut buffer = [0u8; 64 * 1024];
        let mut received = 0;
        loop {
            let n = reader.read(&mut buffer).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            received += n as u64;
            if received > release.asset_size {
                return Err("Update exceeded its expected size".into());
            }
            out.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
            progress(received, release.asset_size);
        }
        out.sync_all().map_err(|e| e.to_string())?;
        drop(out);
        if received != release.asset_size {
            return Err("Update download was incomplete. Please retry.".into());
        }
        verify(&part, &digest)?;
        fs::rename(&part, &downloaded).map_err(|e| e.to_string())?;
        let helper = stage.join("launched-updater.exe");
        fs::copy(&target, &helper).map_err(|e| e.to_string())?;
        let plan = stage.join("update.json");
        let contents = serde_json::to_vec(&Plan {
            parent_pid: std::process::id(),
            target,
            download: downloaded,
            sha256: digest,
            data_root: root.to_path_buf(),
        })
        .map_err(|e| e.to_string())?;
        fs::write(&plan, contents).map_err(|e| e.to_string())?;
        Ok(StagedUpdate { helper, plan })
    })();
    if result.is_err() {
        let _ = fs::remove_file(part);
    }
    result
}

/// `restart`: reopen Launched once the new version is in place. Installing on close leaves it closed.
pub fn start(staged: &StagedUpdate, restart: bool) -> Result<(), String> {
    let mut cmd = Command::new(&staged.helper);
    cmd.arg("--apply-update").arg(&staged.plan);
    if !restart {
        cmd.arg("--no-restart");
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Could not start the updater: {e}"))
}

fn wait_for_parent(pid: u32) -> Result<(), String> {
    use windows_sys::Win32::{
        Foundation::CloseHandle,
        System::Threading::{OpenProcess, WaitForSingleObject},
    };
    if pid == std::process::id() {
        return Err("Updater cannot wait for itself".into());
    }
    // SYNCHRONIZE only: never terminates or modifies the parent process.
    let handle = unsafe { OpenProcess(0x0010_0000, 0, pid) };
    if handle.is_null() {
        let error = std::io::Error::last_os_error();
        return if error.raw_os_error() == Some(87) {
            Ok(())
        } else {
            Err(error.to_string())
        };
    }
    let status = unsafe { WaitForSingleObject(handle, 120_000) };
    unsafe {
        CloseHandle(handle);
    }
    if status == 0 {
        Ok(())
    } else {
        Err("Launched did not close in time. Your current app was kept.".into())
    }
}

/// Copy alongside the target first, so portable apps on other drives also work.
/// Keep the old executable until replacement and restart both succeed.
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
    if let Err(e) = verify(&fresh, expected) {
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

pub fn apply_update(plan: &Path, restart: bool) -> Result<(), String> {
    let bytes = fs::read(plan).map_err(|e| e.to_string())?;
    let p: Plan = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if !p.target.is_absolute()
        || !p.download.is_absolute()
        || !p.data_root.is_absolute()
        || p.target
            .extension()
            .and_then(|e| e.to_str())
            .is_none_or(|e| !e.eq_ignore_ascii_case("exe"))
    {
        return Err("Invalid update paths".into());
    }
    verify(&p.download, &p.sha256)?;
    wait_for_parent(p.parent_pid)?;
    let backup = match replace(&p.download, &p.target, &p.sha256) {
        Ok(backup) => backup,
        Err(error) => {
            // The app has already exited. Reopen the unchanged executable when
            // folder permissions or another instance prevent replacement.
            if restart {
                let _ = Command::new(&p.target)
                    .env("STOWAWAY_DATA", &p.data_root)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn();
            }
            return Err(error);
        }
    };
    if !restart {
        // installed on close: the old file goes, the next launch is the new version
        let _ = fs::remove_file(backup);
        let _ = fs::remove_file(&p.download);
        let _ = fs::remove_file(plan);
        return Ok(());
    }
    let restarted = Command::new(&p.target)
        .env("STOWAWAY_DATA", &p.data_root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    if let Err(e) = restarted {
        let _ = fs::remove_file(&p.target);
        fs::rename(&backup, &p.target).map_err(|r| {
            format!(
                "Restart failed: {e}. Restore {} manually: {r}",
                backup.display()
            )
        })?;
        let _ = Command::new(&p.target)
            .env("STOWAWAY_DATA", &p.data_root)
            .spawn();
        return Err(format!(
            "The new app could not start. The previous version was restored: {e}"
        ));
    }
    let _ = fs::remove_file(backup);
    let _ = fs::remove_file(&p.download);
    let _ = fs::remove_file(plan);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn release(tag: &str) -> Value {
        let version = tag.trim_start_matches('v');
        serde_json::json!({"tag_name":tag,"assets":[
            {"name":format!("stowaway-{version}-x64.exe"),"size":1234,
             "browser_download_url":format!("{DOWNLOADS}{tag}/stowaway-{version}-x64.exe")},
            {"name":"SHA256SUMS.txt","browser_download_url":format!("{DOWNLOADS}{tag}/SHA256SUMS.txt")}
        ]})
    }
    #[test]
    fn newer_versions_only_and_assets_must_be_from_this_repository() {
        assert!(release_from_json(&release("v0.10.0"), "0.9.0")
            .unwrap()
            .is_some());
        assert!(release_from_json(&release("v0.9.0"), "0.10.0")
            .unwrap()
            .is_none());
        assert!(release_from_json(&release("v0.10.0"), "0.10.0")
            .unwrap()
            .is_none());
        assert!(release_from_json(&release("v0.11.0-beta.1"), "0.10.0")
            .unwrap()
            .is_none());
        let mut bad = release("v1.0.0");
        bad["assets"][0]["browser_download_url"] =
            Value::String("https://example.com/app.exe".into());
        assert!(release_from_json(&bad, "0.1.0").is_err());
        bad["assets"] = serde_json::json!([]);
        assert!(release_from_json(&bad, "0.1.0").is_err());
    }
    #[test]
    fn downloads_from_the_renamed_and_the_old_repository_address_are_trusted() {
        let mut value = release("v0.2.0");
        let new = release_from_json(&value, "0.1.0").unwrap().unwrap();
        assert!(new.asset_url.contains("/Launched/"));
        for a in value["assets"].as_array_mut().unwrap() {
            let u = a["browser_download_url"]
                .as_str()
                .unwrap()
                .replace("/Launched/", "/stowaway/");
            a["browser_download_url"] = u.into();
        }
        assert!(release_from_json(&value, "0.1.0").unwrap().is_some());
        for a in value["assets"].as_array_mut().unwrap() {
            let u = a["browser_download_url"]
                .as_str()
                .unwrap()
                .replace("/stowaway/", "/elsewhere/");
            a["browser_download_url"] = u.into();
        }
        assert!(release_from_json(&value, "0.1.0").is_err());
    }

    #[test]
    fn renamed_assets_are_preferred_and_legacy_releases_still_work() {
        let mut value = release("v1.0.0");
        let legacy = release_from_json(&value, "0.1.3").unwrap().unwrap();
        assert_eq!(legacy.asset_name, "stowaway-1.0.0-x64.exe");
        let mut renamed = value["assets"][0].clone();
        renamed["name"] = Value::String("launched-1.0.0-x64.exe".into());
        renamed["browser_download_url"] =
            Value::String(format!("{DOWNLOADS}v1.0.0/launched-1.0.0-x64.exe"));
        value["assets"]
            .as_array_mut()
            .unwrap()
            .push(renamed.clone());
        let both = release_from_json(&value, "0.1.3").unwrap().unwrap();
        assert_eq!(both.asset_name, "launched-1.0.0-x64.exe");
        assert!(both.asset_url.ends_with("/launched-1.0.0-x64.exe"));
        value["assets"][0] = renamed;
        value["assets"].as_array_mut().unwrap().pop();
        assert_eq!(
            release_from_json(&value, "0.1.3")
                .unwrap()
                .unwrap()
                .asset_name,
            "launched-1.0.0-x64.exe"
        );
    }
    #[test]
    fn checksums_reject_missing_and_corrupt_downloads() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("app.exe");
        let bytes = b"MZfixture executable";
        fs::write(&file, bytes).unwrap();
        let hash = format!("{:x}", Sha256::digest(bytes));
        assert_eq!(
            checksum(&format!("{hash}  app.exe\n"), "app.exe").unwrap(),
            hash
        );
        assert!(checksum(&format!("{hash}  another.exe"), "app.exe").is_err());
        verify(&file, &hash).unwrap();
        fs::write(&file, b"MZchanged").unwrap();
        assert!(verify(&file, &hash).is_err());
        fs::write(&file, b"<html>error</html>").unwrap();
        assert!(verify(
            &file,
            &format!("{:x}", Sha256::digest(b"<html>error</html>"))
        )
        .is_err());
    }
    #[test]
    fn replacement_keeps_backup_and_does_not_touch_portable_data() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("stowaway.exe");
        let source = dir.path().join("download.exe");
        let library = dir.path().join("data/library.db");
        fs::create_dir_all(library.parent().unwrap()).unwrap();
        fs::write(&library, b"my library").unwrap();
        fs::write(&target, b"old executable").unwrap();
        fs::write(&source, b"MZnew executable").unwrap();
        let hash = format!("{:x}", Sha256::digest(b"MZnew executable"));
        let backup = replace(&source, &target, &hash).unwrap();
        assert_eq!(fs::read(target).unwrap(), b"MZnew executable");
        assert_eq!(fs::read(backup).unwrap(), b"old executable");
        assert_eq!(fs::read(library).unwrap(), b"my library");
    }
    #[test]
    fn failed_staging_preserves_existing_executable() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("stowaway.exe");
        fs::write(&target, b"old executable").unwrap();
        assert!(replace(&dir.path().join("missing.exe"), &target, "bad hash").is_err());
        assert_eq!(fs::read(target).unwrap(), b"old executable");
    }

    #[test]
    fn replacement_failure_rolls_back_to_previous_executable() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("stowaway.exe");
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
}
