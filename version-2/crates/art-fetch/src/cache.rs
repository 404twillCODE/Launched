//! The on-disk cache: one folder per game holding its images and a small `record.json`
//! that says which file is current for each slot, where it came from, and when the game
//! was last looked up. The record is what makes runs resumable.
//!
//! Files are written under a temporary name and renamed into place, so a crash never
//! leaves a half-written image or record behind. A replaced image is deleted on a later
//! run (after [`SWEEP_AFTER`]), never while the caller may still be showing it.

use crate::model::{Details, Slot, Source};
use crate::text::fnv64;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const RECORD: &str = "record.json";
const RECORD_VERSION: u32 = 1;
/// A file no longer named by the record is removed once it is this old.
pub const SWEEP_AFTER: Duration = Duration::from_secs(10 * 60);
/// Largest local image file read.
pub const MAX_LOCAL_FILE: u64 = 25 << 20;

/// One stored image.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtEntry {
    /// File name inside the game's folder.
    pub file: String,
    pub source: Source,
    /// The address it was downloaded from, when it came from the network.
    pub url: Option<String>,
    pub width: u32,
    pub height: u32,
    pub low_res: bool,
    /// FNV-1a of the bytes, to notice an identical download.
    pub hash: u64,
    /// Unix seconds when stored.
    pub at: u64,
}

/// Everything remembered about one game.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub version: u32,
    /// The title the lookups were made for. A changed title starts the lookups again.
    pub title: String,
    /// Cover, background, logo, icon.
    pub art: [Option<ArtEntry>; 4],
    pub details: Option<Details>,
    /// A Steam app id found by title search (or the full game of a demo).
    pub resolved_appid: Option<u32>,
    /// Unix seconds of the last title search, found or not.
    pub searched_at: u64,
    /// SteamGridDB's own game id, once found.
    pub sgdb_id: Option<u64>,
    /// Unix seconds of the last finished online lookup. 0 = never.
    pub checked_at: u64,
}

impl Record {
    pub fn entry(&self, slot: Slot) -> Option<&ArtEntry> {
        self.art[slot.index()].as_ref()
    }

    /// Absolute path of a slot's current file.
    pub fn path(&self, dir: &Path, slot: Slot) -> Option<PathBuf> {
        self.entry(slot).map(|e| dir.join(&e.file))
    }

    /// Cover, background and logo present and good, and details found.
    pub fn complete(&self) -> bool {
        Slot::ART
            .iter()
            .all(|s| self.entry(*s).is_some_and(|e| !e.low_res))
            && self.details.as_ref().is_some_and(Details::complete)
    }
}

/// The folder for a game key. Plain keys (letters, digits, `-`, `_`, up to 64) are used
/// as they are; anything else is replaced by a stable hash.
pub fn game_dir(cache_dir: &Path, key: &str) -> PathBuf {
    let plain = !key.is_empty()
        && key.len() <= 64
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
    if plain {
        cache_dir.join(key)
    } else {
        cache_dir.join(format!("k{:016x}", fnv64(key.as_bytes())))
    }
}

/// The record of a game, if it has one.
pub fn load_record(cache_dir: &Path, key: &str) -> Option<Record> {
    read_record(&game_dir(cache_dir, key))
}

pub(crate) fn read_record(dir: &Path) -> Option<Record> {
    let path = dir.join(RECORD);
    if fs::metadata(&path).ok()?.len() > 1 << 20 {
        return None;
    }
    let mut rec: Record = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    if rec.version != RECORD_VERSION {
        return None;
    }
    // A file deleted by hand is simply missing.
    for slot in &mut rec.art {
        if slot.as_ref().is_some_and(|e| !dir.join(&e.file).is_file()) {
            *slot = None;
        }
    }
    Some(rec)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension("part");
    fs::write(&tmp, bytes)?;
    fs::rename(&tmp, path).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

pub(crate) fn save_record(dir: &Path, rec: &mut Record) -> io::Result<()> {
    rec.version = RECORD_VERSION;
    fs::create_dir_all(dir)?;
    let json = serde_json::to_vec_pretty(rec).map_err(io::Error::other)?;
    write_atomic(&dir.join(RECORD), &json)
}

pub(crate) fn now() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Writes image bytes as `<slot>-<n>.<ext>` and returns the file name. The name is new
/// each time, so anything caching by path sees the change.
pub(crate) fn write_image(dir: &Path, slot: Slot, ext: &str, bytes: &[u8]) -> io::Result<String> {
    fs::create_dir_all(dir)?;
    let stamp = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let mut n = stamp;
    loop {
        let name = format!("{}-{n}.{ext}", slot.name());
        let path = dir.join(&name);
        if !path.exists() {
            write_atomic(&path, bytes)?;
            return Ok(name);
        }
        n += 1;
    }
}

/// Removes old files that the record no longer names, and abandoned temporary files.
pub(crate) fn sweep(dir: &Path, rec: &Record) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let keep: Vec<&str> = rec.art.iter().flatten().map(|e| e.file.as_str()).collect();
    for e in entries.flatten() {
        let name = e.file_name();
        let Some(name) = name.to_str() else { continue };
        if name == RECORD || keep.contains(&name) || !is_ours(name) {
            continue;
        }
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age >= SWEEP_AFTER);
        if old {
            let _ = fs::remove_file(e.path());
        }
    }
}

/// Names this crate writes: `cover-123.jpg`, `record.part`, and so on.
fn is_ours(name: &str) -> bool {
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return false;
    };
    if !["jpg", "png", "webp", "part"].contains(&ext) {
        return false;
    }
    if name == "record.part" {
        return true;
    }
    Slot::ALL.iter().any(|s| {
        stem.strip_prefix(s.name())
            .and_then(|r| r.strip_prefix('-'))
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    })
}

fn is_game_dir(path: &Path) -> bool {
    path.join(RECORD).is_file()
}

/// Deletes every game folder in the cache (those with a `record.json`). Other files in
/// `cache_dir` are left alone. Returns the bytes freed.
pub fn clear_cache(cache_dir: &Path) -> io::Result<u64> {
    let mut freed = 0;
    let entries = match fs::read_dir(cache_dir) {
        Ok(e) => e,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(e) => return Err(e),
    };
    for e in entries.flatten() {
        let path = e.path();
        if e.file_type().is_ok_and(|t| t.is_dir()) && is_game_dir(&path) {
            freed += dir_bytes(&path);
            fs::remove_dir_all(&path)?;
        }
    }
    Ok(freed)
}

/// Deletes one game's folder, so the next run starts it from scratch.
pub fn forget(cache_dir: &Path, key: &str) -> io::Result<()> {
    let dir = game_dir(cache_dir, key);
    if is_game_dir(&dir) {
        fs::remove_dir_all(dir)?;
    }
    Ok(())
}

/// Bytes used by game folders in the cache.
pub fn cache_size(cache_dir: &Path) -> u64 {
    fs::read_dir(cache_dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir() && is_game_dir(p))
        .map(|p| dir_bytes(&p))
        .sum()
}

fn dir_bytes(dir: &Path) -> u64 {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.metadata().ok())
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .sum()
}

/// Reads a local image file, refusing very large ones.
pub(crate) fn read_local(path: &Path) -> Option<Vec<u8>> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() > MAX_LOCAL_FILE {
        return None;
    }
    fs::read(path).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_map_to_safe_folders() {
        let root = Path::new("C:/cache");
        assert_eq!(game_dir(root, "42"), root.join("42"));
        let odd = game_dir(root, "../../etc");
        assert!(odd.starts_with(root));
        assert!(odd.file_name().unwrap().to_str().unwrap().starts_with('k'));
        assert_eq!(odd, game_dir(root, "../../etc"));
        assert_ne!(game_dir(root, ""), root);
    }

    #[test]
    fn records_round_trip_and_forget_missing_files() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = game_dir(tmp.path(), "7");
        let name = write_image(&dir, Slot::Cover, "png", b"x").unwrap();
        let mut rec = Record {
            title: "T".into(),
            ..Default::default()
        };
        rec.art[0] = Some(ArtEntry {
            file: name.clone(),
            source: Source::SteamStore,
            url: None,
            width: 1,
            height: 1,
            low_res: false,
            hash: 1,
            at: 1,
        });
        save_record(&dir, &mut rec).unwrap();
        assert_eq!(load_record(tmp.path(), "7"), Some(rec.clone()));
        fs::remove_file(dir.join(&name)).unwrap();
        assert_eq!(load_record(tmp.path(), "7").unwrap().art[0], None);
    }

    #[test]
    fn clearing_only_touches_game_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let mut rec = Record::default();
        save_record(&game_dir(tmp.path(), "1"), &mut rec).unwrap();
        fs::write(game_dir(tmp.path(), "1").join("cover-1.jpg"), b"abc").unwrap();
        fs::create_dir_all(tmp.path().join("user")).unwrap();
        fs::write(tmp.path().join("user/mine.png"), b"keep").unwrap();
        assert!(cache_size(tmp.path()) > 3);
        assert!(clear_cache(tmp.path()).unwrap() > 3);
        assert!(!game_dir(tmp.path(), "1").exists());
        assert!(tmp.path().join("user/mine.png").exists());
        assert_eq!(clear_cache(&tmp.path().join("nope")).unwrap(), 0);
    }

    #[test]
    fn sweep_names() {
        assert!(is_ours("cover-123.jpg"));
        assert!(is_ours("logo-1.png"));
        assert!(is_ours("icon-9.webp"));
        assert!(is_ours("cover-123.part"));
        assert!(!is_ours("cover.jpg"));
        assert!(!is_ours("notes.txt"));
        assert!(!is_ours("cover-12a.jpg"));
    }
}
