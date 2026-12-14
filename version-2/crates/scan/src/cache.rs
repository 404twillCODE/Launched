//! What a scan remembers between runs so the next one does less work: classifier verdicts
//! per folder and measured folder sizes. The app stores it as an opaque JSON string.

use crate::classify::{self, Verdict, RULES_REVISION};
use crate::model::dir_key;
use crate::util;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const FORMAT: u32 = 1;
/// A verdict is re-checked after this long even if the folder looks unchanged
/// (an in-place update can change an executable without touching the folder's own time).
const VERDICT_MAX_AGE: i64 = 30 * 24 * 3600;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScanCache {
    #[serde(default)]
    format: u32,
    #[serde(default)]
    verdicts: HashMap<String, CachedVerdict>,
    #[serde(default)]
    sizes: HashMap<String, CachedSize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedVerdict {
    mtime: i64,
    checked_at: i64,
    rules: u32,
    /// `None`: the folder has no usable executable.
    hit: Option<(f32, String, PathBuf)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedSize {
    bytes: u64,
    mtime: i64,
    measured_at: i64,
}

impl ScanCache {
    pub fn new() -> ScanCache {
        ScanCache {
            format: FORMAT,
            ..Default::default()
        }
    }

    /// Restores a cache written by [`ScanCache::to_json`]. Anything unreadable or from
    /// another format version gives an empty cache (the next scan just does more work).
    pub fn from_json(s: &str) -> ScanCache {
        match serde_json::from_str::<ScanCache>(s) {
            Ok(c) if c.format == FORMAT => c,
            _ => ScanCache::new(),
        }
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn is_empty(&self) -> bool {
        self.verdicts.is_empty() && self.sizes.is_empty()
    }

    /// Number of cached folder verdicts and sizes.
    pub fn len(&self) -> (usize, usize) {
        (self.verdicts.len(), self.sizes.len())
    }
}

/// The cache while a scan runs: shared by worker threads, tracks what was used.
pub(crate) struct Live {
    inner: Mutex<ScanCache>,
    used_verdicts: Mutex<HashSet<String>>,
    pub hits: std::sync::atomic::AtomicU64,
}

impl Live {
    pub fn new(mut c: ScanCache) -> Live {
        c.format = FORMAT;
        Live {
            inner: Mutex::new(c),
            used_verdicts: Mutex::new(HashSet::new()),
            hits: Default::default(),
        }
    }

    /// Classifies `dir`, reusing an earlier verdict when the folder is unchanged.
    pub fn classify(&self, dir: &Path) -> Option<Verdict> {
        let key = dir_key(dir);
        let mtime = util::mtime(dir);
        let now = util::now();
        self.used_verdicts.lock().unwrap().insert(key.clone());
        if let Some(c) = self.inner.lock().unwrap().verdicts.get(&key) {
            if c.mtime == mtime && c.rules == RULES_REVISION && now - c.checked_at < VERDICT_MAX_AGE
            {
                let still_there = c.hit.as_ref().is_none_or(|(_, _, exe)| exe.is_file());
                if still_there {
                    self.hits.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    return c
                        .hit
                        .clone()
                        .map(|(score, title, exe)| Verdict { score, title, exe });
                }
            }
        }
        let v = classify::classify(dir);
        self.inner.lock().unwrap().verdicts.insert(
            key,
            CachedVerdict {
                mtime,
                checked_at: now,
                rules: RULES_REVISION,
                hit: v
                    .as_ref()
                    .map(|v| (v.score, v.title.clone(), v.exe.clone())),
            },
        );
        v
    }

    /// A remembered size for `dir` if the folder looks unchanged and the value is younger than `max_age` seconds.
    pub fn size(&self, dir: &Path, max_age: i64) -> Option<u64> {
        let c = self.inner.lock().unwrap();
        let s = c.sizes.get(&dir_key(dir))?;
        (s.mtime == util::mtime(dir) && util::now() - s.measured_at < max_age).then_some(s.bytes)
    }

    pub fn put_size(&self, dir: &Path, bytes: u64) {
        self.inner.lock().unwrap().sizes.insert(
            dir_key(dir),
            CachedSize {
                bytes,
                mtime: util::mtime(dir),
                measured_at: util::now(),
            },
        );
    }

    /// Ends the run. When the whole machine was walked, verdicts for folders that were not
    /// visited are dropped; sizes are kept only for `keep_sizes` folders.
    pub fn finish(self, prune_verdicts: bool, keep_sizes: &HashSet<String>) -> ScanCache {
        let used = self.used_verdicts.into_inner().unwrap();
        let mut c = self.inner.into_inner().unwrap();
        if prune_verdicts {
            c.verdicts.retain(|k, _| used.contains(k));
        }
        c.sizes.retain(|k, _| keep_sizes.contains(k));
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verdicts_are_reused_until_the_folder_changes() {
        let t = tempfile::tempdir().unwrap();
        let g = t.path().join("Games").join("Paper Crane");
        std::fs::create_dir_all(g.join("Paper Crane_Data")).unwrap();
        std::fs::write(g.join("Paper Crane.exe"), b"x").unwrap();
        std::fs::write(g.join("UnityPlayer.dll"), b"x").unwrap();
        let live = Live::new(ScanCache::new());
        let a = live.classify(&g).unwrap();
        let b = live.classify(&g).unwrap();
        assert_eq!(a, b);
        assert_eq!(live.hits.load(std::sync::atomic::Ordering::Relaxed), 1);
        let json = live.finish(true, &HashSet::new()).to_json();
        let back = ScanCache::from_json(&json);
        assert_eq!(back.len().0, 1);
        // a removed executable invalidates the remembered verdict
        std::fs::remove_file(g.join("Paper Crane.exe")).unwrap();
        let live = Live::new(back);
        assert!(live.classify(&g).is_none());
    }

    #[test]
    fn junk_json_gives_an_empty_cache() {
        assert!(ScanCache::from_json("{not json").is_empty());
        assert!(ScanCache::from_json("{\"format\":999}").is_empty());
    }

    #[test]
    fn sizes_expire() {
        let t = tempfile::tempdir().unwrap();
        let live = Live::new(ScanCache::new());
        live.put_size(t.path(), 1234);
        assert_eq!(live.size(t.path(), 3600), Some(1234));
        assert_eq!(live.size(t.path(), 0), None);
        let keep: HashSet<String> = [dir_key(t.path())].into();
        assert_eq!(live.finish(false, &keep).len().1, 1);
    }
}
