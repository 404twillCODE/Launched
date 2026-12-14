//! Finding a newer release. The rules match the Launched 1 updater exactly.

use semver::Version;
use serde_json::Value;
use std::time::Duration;

/// The GitHub repository that publishes Launched.
pub const REPOSITORY: &str = "404twillCODE/Launched";
/// The checksum file every release carries.
pub const CHECKSUMS: &str = "SHA256SUMS.txt";
/// The largest executable either version will download.
pub const MAX_DOWNLOAD: u64 = 150 * 1024 * 1024;

pub(crate) const USER_AGENT: &str = "Launched-GameLauncher";

/// The name of the executable asset for a version, for example `launched-2.0.0-x64.exe`.
pub fn executable_asset(version: &Version) -> String {
    format!("launched-{version}-x64.exe")
}

/// Where releases are looked up. [`Feed::github`] is the real one; tests use a local server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Feed {
    /// Address that returns the latest release as GitHub's JSON.
    pub latest: String,
    /// Every download must start with this followed by `<tag>/`.
    pub downloads: String,
    /// Release pages are this followed by the tag.
    pub pages: String,
}

impl Feed {
    pub fn github() -> Feed {
        Feed {
            latest: format!("https://api.github.com/repos/{REPOSITORY}/releases/latest"),
            downloads: format!("https://github.com/{REPOSITORY}/releases/download/"),
            pages: format!("https://github.com/{REPOSITORY}/releases/tag/"),
        }
    }
}

impl Default for Feed {
    fn default() -> Feed {
        Feed::github()
    }
}

/// A newer release that has everything an update needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    pub tag: String,
    /// The release page, to show what changed.
    pub page: String,
    pub asset_name: String,
    pub asset_url: String,
    pub asset_size: u64,
    pub checksums_url: String,
}

pub(crate) fn agent(timeout_secs: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(timeout_secs)))
        .user_agent(USER_AGENT)
        .build()
        .into()
}

/// Reads one release from GitHub's JSON. `Ok(None)` when it is not newer than `current`,
/// is a draft or pre-release, or has a pre-release version. An error when it is newer but
/// unusable: a missing asset, a bad size or a download outside `feed.downloads`.
pub fn parse_release(v: &Value, current: &str, feed: &Feed) -> Result<Option<Release>, String> {
    if v["draft"].as_bool() == Some(true) || v["prerelease"].as_bool() == Some(true) {
        return Ok(None);
    }
    let tag = v["tag_name"].as_str().ok_or("Release has no version")?;
    let version = Version::parse(tag.trim_start_matches('v')).map_err(|e| e.to_string())?;
    let current = Version::parse(current).map_err(|e| e.to_string())?;
    if version <= current || !version.pre.is_empty() {
        return Ok(None);
    }
    let asset_name = executable_asset(&version);
    let assets = v["assets"].as_array().ok_or("Release has no downloads")?;
    let asset = |name: &str| {
        assets
            .iter()
            .find(|a| a["name"].as_str() == Some(name))
            .ok_or_else(|| format!("Release is missing {name}"))
    };
    let executable = asset(&asset_name)?;
    let prefix = format!("{}{tag}/", feed.downloads);
    let trusted_url = |a: &Value| -> Result<String, String> {
        let url = a["browser_download_url"]
            .as_str()
            .ok_or("Download has no URL")?;
        if !url.starts_with(&prefix) {
            return Err("Release download is outside the Launched repository".into());
        }
        Ok(url.to_string())
    };
    let asset_size = executable["size"]
        .as_u64()
        .filter(|s| *s > 0 && *s <= MAX_DOWNLOAD)
        .ok_or("Release executable has an invalid size")?;
    Ok(Some(Release {
        page: format!("{}{tag}", feed.pages),
        tag: tag.to_string(),
        version,
        asset_url: trusted_url(executable)?,
        asset_name,
        asset_size,
        checksums_url: trusted_url(asset(CHECKSUMS)?)?,
    }))
}

/// Asks GitHub for the latest release. Pass the app's own version, for example
/// `env!("CARGO_PKG_VERSION")` written in the app crate (not this one).
pub fn check(current: &str) -> Result<Option<Release>, String> {
    check_feed(&Feed::github(), current)
}

pub fn check_feed(feed: &Feed, current: &str) -> Result<Option<Release>, String> {
    let mut response = agent(10)
        .get(&feed.latest)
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
    parse_release(&value, current, feed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str) -> Value {
        let version = tag.trim_start_matches('v');
        let base = Feed::github().downloads;
        serde_json::json!({"tag_name":tag,"draft":false,"prerelease":false,"assets":[
            {"name":format!("launched-{version}-x64.exe"),"size":1234,
             "browser_download_url":format!("{base}{tag}/launched-{version}-x64.exe")},
            {"name":"SHA256SUMS.txt","size":300,
             "browser_download_url":format!("{base}{tag}/SHA256SUMS.txt")}
        ]})
    }

    fn parse(v: &Value, current: &str) -> Result<Option<Release>, String> {
        parse_release(v, current, &Feed::github())
    }

    #[test]
    fn only_newer_full_releases_are_offered() {
        assert!(parse(&release("v2.0.0"), "0.1.27").unwrap().is_some());
        assert!(parse(&release("v2.0.0"), "2.0.0-alpha.1")
            .unwrap()
            .is_some());
        assert!(parse(&release("v2.0.1"), "2.0.0").unwrap().is_some());
        // the first public Launched 2 is 1.9.x: it moves to 2.x, and from Launched 1 it is new
        assert!(parse(&release("v2.0.0"), "1.9.0").unwrap().is_some());
        assert!(parse(&release("v1.9.1"), "1.9.0").unwrap().is_some());
        assert!(parse(&release("v1.9.0"), "0.1.27").unwrap().is_some());
        assert!(parse(&release("v1.9.0"), "2.0.0").unwrap().is_none());
        assert!(parse(&release("v2.0.0"), "2.0.0").unwrap().is_none());
        assert!(parse(&release("v0.1.27"), "2.0.0").unwrap().is_none());
        assert!(parse(&release("v2.1.0-beta.1"), "2.0.0").unwrap().is_none());
        let mut pre = release("v2.1.0");
        pre["prerelease"] = true.into();
        assert!(parse(&pre, "2.0.0").unwrap().is_none());
        let mut draft = release("v2.1.0");
        draft["draft"] = true.into();
        assert!(parse(&draft, "2.0.0").unwrap().is_none());
    }

    #[test]
    fn the_published_preview_is_never_offered() {
        // The real v2-preview-1 release: a pre-release with only a zip.
        let preview = serde_json::json!({"tag_name":"v2-preview-1","draft":false,"prerelease":true,
            "assets":[{"name":"Launched-2.0.0-preview-1-x64.zip","size":6436467}]});
        assert!(parse(&preview, "0.1.27").unwrap().is_none());
        assert!(parse(&preview, "2.0.0").unwrap().is_none());
    }

    #[test]
    fn assets_are_named_and_located_like_launched_1_expects() {
        let r = parse(&release("v2.3.4"), "2.0.0").unwrap().unwrap();
        assert_eq!(r.asset_name, "launched-2.3.4-x64.exe");
        assert_eq!(
            r.asset_url,
            "https://github.com/404twillCODE/Launched/releases/download/v2.3.4/launched-2.3.4-x64.exe"
        );
        assert_eq!(
            r.page,
            "https://github.com/404twillCODE/Launched/releases/tag/v2.3.4"
        );
        assert_eq!(r.asset_size, 1234);
    }

    #[test]
    fn unusable_releases_are_errors() {
        let mut other_repo = release("v2.0.0");
        other_repo["assets"][0]["browser_download_url"] =
            "https://github.com/someone/Launched/releases/download/v2.0.0/launched-2.0.0-x64.exe"
                .into();
        assert!(parse(&other_repo, "0.1.27").is_err());
        let mut other_tag = release("v2.0.0");
        other_tag["assets"][1]["browser_download_url"] =
            "https://github.com/404twillCODE/Launched/releases/download/v1.0.0/SHA256SUMS.txt"
                .into();
        assert!(parse(&other_tag, "0.1.27").is_err());
        let mut no_sums = release("v2.0.0");
        no_sums["assets"].as_array_mut().unwrap().pop();
        assert!(parse(&no_sums, "0.1.27").is_err());
        let mut renamed = release("v2.0.0");
        renamed["assets"][0]["name"] = "Launched-2.0.0-setup-x64.exe".into();
        assert!(parse(&renamed, "0.1.27").is_err());
        for size in [Value::from(0), Value::from(MAX_DOWNLOAD + 1), Value::Null] {
            let mut bad = release("v2.0.0");
            bad["assets"][0]["size"] = size;
            assert!(parse(&bad, "0.1.27").is_err());
        }
    }
}
