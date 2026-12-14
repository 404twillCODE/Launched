//! Downloading and staging an update: the new executable, a helper copy of the running
//! one, and the plan the helper follows.

use crate::feed::{agent, Release, MAX_DOWNLOAD};
use crate::verify::{checksum_for, verify_file};
use semver::Version;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Staging folders live in `<data folder>\updates`.
pub const UPDATES_DIR: &str = "updates";
pub(crate) const HELPER_NAME: &str = "launched-updater.exe";
pub(crate) const PLAN_NAME: &str = "update.json";

/// A verified update, ready for [`crate::start`].
#[derive(Debug, Clone)]
pub struct StagedUpdate {
    pub version: Version,
    pub helper: PathBuf,
    pub plan: PathBuf,
}

/// What the helper does. The same fields, in the same JSON, as the Launched 1 plan.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Plan {
    pub parent_pid: u32,
    pub target: PathBuf,
    pub download: PathBuf,
    pub sha256: String,
    pub data_root: PathBuf,
}

/// Downloads and checks `release` for the running executable. `data_root` is the app's own
/// data folder; the download is staged in `data_root\updates`. `progress` gets
/// (bytes received, total bytes).
pub fn download(
    release: &Release,
    data_root: &Path,
    progress: impl Fn(u64, u64),
) -> Result<StagedUpdate, String> {
    let target = std::env::current_exe().map_err(|e| e.to_string())?;
    download_for(release, data_root, &target, progress)
}

/// [`download`] for a given executable. The helper is a copy of `target`, so `target`
/// must be a Launched 2 executable (normally the running one).
pub fn download_for(
    release: &Release,
    data_root: &Path,
    target: &Path,
    progress: impl Fn(u64, u64),
) -> Result<StagedUpdate, String> {
    if !target.is_absolute() || !data_root.is_absolute() {
        return Err("Invalid update paths".into());
    }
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
    let digest = checksum_for(&sums, &release.asset_name)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let stage = data_root.join(UPDATES_DIR).join(format!(
        "{}-{}-{}",
        release.version,
        now,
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
        let mut buffer = vec![0u8; 64 * 1024];
        let mut received = 0u64;
        loop {
            let n = reader.read(&mut buffer).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            received += n as u64;
            if received > release.asset_size {
                return Err("Update exceeded its expected size".to_string());
            }
            out.write_all(&buffer[..n]).map_err(|e| e.to_string())?;
            progress(received, release.asset_size);
        }
        out.sync_all().map_err(|e| e.to_string())?;
        drop(out);
        if received != release.asset_size {
            return Err("Update download was incomplete. Please retry.".into());
        }
        verify_file(&part, &digest)?;
        fs::rename(&part, &downloaded).map_err(|e| e.to_string())?;
        let helper = stage.join(HELPER_NAME);
        fs::copy(target, &helper).map_err(|e| e.to_string())?;
        let plan = stage.join(PLAN_NAME);
        let contents = serde_json::to_vec(&Plan {
            parent_pid: std::process::id(),
            target: target.to_path_buf(),
            download: downloaded.clone(),
            sha256: digest.clone(),
            data_root: data_root.to_path_buf(),
        })
        .map_err(|e| e.to_string())?;
        fs::write(&plan, contents).map_err(|e| e.to_string())?;
        Ok(StagedUpdate {
            version: release.version.clone(),
            helper,
            plan,
        })
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(&stage);
    }
    result
}
