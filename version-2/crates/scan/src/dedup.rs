//! Merging what several detectors found. A launcher's record always beats a standalone
//! find of the same files; among standalone finds the most specific source wins.

use crate::model::{dir_key, key_within, Install, Platform, Source};
use crate::titles;
use crate::REVIEW_THRESHOLD;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

pub fn merge(all: Vec<Install>, exclusions: &[PathBuf]) -> Vec<Install> {
    let excluded: Vec<String> = exclusions.iter().map(|e| dir_key(e)).collect();
    let is_excluded = |i: &Install| {
        let places = [
            i.install_dir.as_deref().map(dir_key),
            i.exe.as_deref().map(dir_key),
            (i.platform == Platform::Emulator)
                .then(|| i.external_id.clone())
                .flatten(),
        ];
        places
            .iter()
            .flatten()
            .any(|p| excluded.iter().any(|e| key_within(p, e)))
    };
    let mut items: Vec<Install> = all
        .into_iter()
        .filter(|i| {
            i.confidence >= REVIEW_THRESHOLD && !i.title.trim().is_empty() && !is_excluded(i)
        })
        .collect();

    // the same launcher record reported twice (two registry views, two library lists)
    let mut by_key: HashMap<String, usize> = HashMap::new();
    let mut keep = vec![true; items.len()];
    for (n, i) in items.iter().enumerate() {
        if i.platform == Platform::Standalone {
            continue;
        }
        let k = i.key();
        match by_key.get(&k) {
            Some(&prev) if better(i, &items[prev]) => {
                keep[prev] = false;
                by_key.insert(k, n);
            }
            Some(_) => keep[n] = false,
            None => {
                by_key.insert(k, n);
            }
        }
    }
    let mut n = 0;
    items.retain(|_| {
        n += 1;
        keep[n - 1]
    });

    // standalone finds inside (or around) a launcher's install folder, or named like a launcher game
    let managed_dirs: Vec<String> = items
        .iter()
        .filter(|i| i.platform.is_managed() && i.platform != Platform::Emulator)
        .filter_map(|i| i.install_dir.as_deref().map(dir_key))
        .collect();
    let managed_titles: HashSet<String> = items
        .iter()
        .filter(|i| i.platform.is_managed() && i.platform != Platform::Emulator)
        .map(|i| titles::normalize(&i.title))
        .collect();
    items.retain(|i| {
        if i.platform != Platform::Standalone {
            return true;
        }
        let Some(d) = i.install_dir.as_deref().map(dir_key) else {
            return true;
        };
        let overlaps = managed_dirs
            .iter()
            .any(|m| key_within(&d, m) || key_within(m, &d));
        let copy = matches!(i.source, Source::DeepScan | Source::KnownFolder)
            && managed_titles.contains(&titles::normalize(&i.title));
        !overlaps && !copy
    });

    // standalone finds of the same folder, or of a folder inside another find
    let mut standalone: Vec<usize> = (0..items.len())
        .filter(|&i| items[i].platform == Platform::Standalone)
        .collect();
    standalone.sort_by(|&a, &b| {
        let ka = items[a]
            .install_dir
            .as_deref()
            .map(dir_key)
            .unwrap_or_default();
        let kb = items[b]
            .install_dir
            .as_deref()
            .map(dir_key)
            .unwrap_or_default();
        ka.len()
            .cmp(&kb.len())
            .then_with(|| rank(&items[a]).cmp(&rank(&items[b])))
    });
    let mut kept_dirs: Vec<(String, usize)> = Vec::new();
    let mut drop = HashSet::new();
    for idx in standalone {
        let Some(d) = items[idx].install_dir.as_deref().map(dir_key) else {
            continue;
        };
        match kept_dirs.iter().find(|(k, _)| key_within(&d, k)) {
            Some(&(_, outer)) => {
                drop.insert(idx);
                // the kept entry inherits the highest certainty seen for the same game
                let c = items[idx].confidence;
                if c > items[outer].confidence {
                    items[outer].confidence = c;
                }
            }
            None => kept_dirs.push((d, idx)),
        }
    }
    let mut n = 0;
    items.retain(|_| {
        n += 1;
        !drop.contains(&(n - 1))
    });

    items.sort_by(|a, b| {
        a.platform
            .cmp(&b.platform)
            .then_with(|| a.title.to_lowercase().cmp(&b.title.to_lowercase()))
            .then_with(|| a.key().cmp(&b.key()))
    });
    items
}

/// Lower is preferred among standalone finds of one folder.
fn rank(i: &Install) -> (u8, i32) {
    (i.source.rank(), -(i.confidence * 1000.0) as i32)
}

fn better(a: &Install, b: &Install) -> bool {
    (
        a.install_dir.is_some(),
        a.confidence,
        a.size_bytes.is_some(),
    ) > (
        b.install_dir.is_some(),
        b.confidence,
        b.size_bytes.is_some(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Launch;
    use std::path::Path;

    fn inst(p: Platform, title: &str, dir: &str, source: Source, conf: f32) -> Install {
        let mut i = Install::new(p, title, Launch::uri("x://y"), source).with_dir(Path::new(dir));
        i.confidence = conf;
        if p != Platform::Standalone {
            i.external_id = Some(format!("{title}-id"));
        }
        i
    }

    #[test]
    fn launcher_beats_standalone_for_same_or_nested_folder() {
        let all = vec![
            inst(
                Platform::Standalone,
                "Brass Bell",
                "D:\\Brass Bell",
                Source::UninstallRegistry,
                0.9,
            ),
            inst(
                Platform::Epic,
                "Brass Bell",
                "D:\\Brass Bell",
                Source::EpicJournal,
                1.0,
            ),
            inst(
                Platform::Standalone,
                "Brass Bell",
                "D:\\Brass Bell\\Game",
                Source::DeepScan,
                0.8,
            ),
            inst(
                Platform::Xbox,
                "Kite",
                "D:\\Lib\\Kite\\Content",
                Source::XboxLibrary,
                1.0,
            ),
            inst(
                Platform::Standalone,
                "Kite Stuff",
                "D:\\Lib\\Kite",
                Source::DeepScan,
                0.8,
            ),
            inst(
                Platform::Standalone,
                "Kite",
                "E:\\Copies\\Kite",
                Source::DeepScan,
                0.8,
            ),
        ];
        let out = merge(all, &[]);
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(out.iter().all(|i| i.platform != Platform::Standalone));
    }

    #[test]
    fn standalone_duplicates_keep_the_best_source() {
        let all = vec![
            inst(
                Platform::Standalone,
                "Folder Title",
                "D:\\Games\\Moth",
                Source::DeepScan,
                0.9,
            ),
            inst(
                Platform::Standalone,
                "Moth Deluxe",
                "d:\\games\\moth\\",
                Source::UninstallRegistry,
                0.6,
            ),
            inst(
                Platform::Standalone,
                "Moth",
                "D:\\Games\\Moth\\Binaries",
                Source::Shortcut,
                0.7,
            ),
            inst(
                Platform::Standalone,
                "Moth 2",
                "D:\\Games\\Moth 2",
                Source::KnownFolder,
                0.75,
            ),
        ];
        let out = merge(all, &[]);
        assert_eq!(out.len(), 2, "{out:?}");
        let moth = out.iter().find(|i| i.title == "Moth Deluxe").unwrap();
        assert_eq!(moth.confidence, 0.9);
    }

    #[test]
    fn exclusions_weak_entries_and_repeated_records() {
        let mut dup = inst(
            Platform::Steam,
            "Gale",
            "D:\\S\\Gale",
            Source::SteamManifest,
            1.0,
        );
        dup.size_bytes = Some(5);
        let all = vec![
            inst(
                Platform::Steam,
                "Gale",
                "D:\\S\\Gale",
                Source::SteamManifest,
                1.0,
            ),
            dup,
            inst(Platform::Standalone, "Weak", "D:\\W", Source::DeepScan, 0.2),
            inst(
                Platform::Standalone,
                "Private",
                "D:\\Private\\Thing",
                Source::DeepScan,
                0.9,
            ),
        ];
        let out = merge(all, &[PathBuf::from("d:\\private")]);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].size_bytes, Some(5));
    }
}
