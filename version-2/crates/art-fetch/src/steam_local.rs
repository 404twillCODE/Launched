//! Steam's own image cache on this PC: `<Steam>/appcache/librarycache`. It works offline
//! and needs no request at all.
//!
//! Steam has used three layouts over time, all handled:
//! `<id>_library_600x900.jpg` (flat), `<id>/library_600x900.jpg`, and
//! `<id>/<content hash>/library_capsule.jpg` (current). A file's extension does not
//! always match its format, which [`crate::image_check`] sorts out.

use crate::model::Slot;
use std::path::{Path, PathBuf};

/// Steam's install folder: the `SteamPath` the Steam client registers, else the
/// standard location when it exists.
pub fn steam_root() -> Option<PathBuf> {
    #[cfg(windows)]
    if let Some(p) = registry_steam_path() {
        if p.is_dir() {
            return Some(p);
        }
    }
    let fallback = if cfg!(windows) {
        PathBuf::from(r"C:\Program Files (x86)\Steam")
    } else {
        PathBuf::from(std::env::var_os("HOME")?).join(".steam/steam")
    };
    fallback.is_dir().then_some(fallback)
}

#[cfg(windows)]
fn registry_steam_path() -> Option<PathBuf> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let key = wide(r"Software\Valve\Steam");
    let value = wide("SteamPath");
    let mut buf = vec![0u16; 1024];
    let mut size = (buf.len() * 2) as u32;
    // SAFETY: the strings are NUL-terminated and `buf` is `size` bytes long.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            value.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if status != 0 {
        return None;
    }
    let len = (size as usize / 2).min(buf.len());
    let s = String::from_utf16_lossy(&buf[..len]);
    let s = s.trim_end_matches('\0').trim();
    (!s.is_empty()).then(|| PathBuf::from(s.replace('/', "\\")))
}

/// The image cache folder inside a Steam install.
pub fn library_cache(steam_root: &Path) -> PathBuf {
    steam_root.join("appcache").join("librarycache")
}

/// File names Steam uses for each slot, best first.
fn names(slot: Slot) -> &'static [&'static str] {
    match slot {
        Slot::Cover => &[
            "library_capsule_2x.jpg",
            "library_600x900_2x.jpg",
            "library_capsule.jpg",
            "library_600x900.jpg",
            "library_600x900.png",
            "library_600x900.webp",
        ],
        Slot::Background => &[
            "library_hero.jpg",
            "library_hero_2x.jpg",
            "library_hero.png",
            "library_hero.webp",
        ],
        Slot::Logo => &["logo.png", "logo_2x.png", "logo.webp"],
        Slot::Icon => &[],
    }
}

/// Every cached file for a slot, in preference order. Within one name, a newer content
/// folder comes first.
pub fn candidates(cache: &Path, appid: u32, slot: Slot) -> Vec<PathBuf> {
    let dir = cache.join(appid.to_string());
    let mut subdirs: Vec<(std::time::SystemTime, PathBuf)> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| {
            let t = e
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(std::time::UNIX_EPOCH);
            (t, e.path())
        })
        .collect();
    subdirs.sort_by(|a, b| b.0.cmp(&a.0));
    let mut out = Vec::new();
    for name in names(slot) {
        for (_, sub) in &subdirs {
            out.push(sub.join(name));
        }
        out.push(dir.join(name));
        out.push(cache.join(format!("{appid}_{name}")));
    }
    out.retain(|p| p.is_file());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_three_layouts_are_found() {
        let tmp = tempfile::tempdir().unwrap();
        let cache = tmp.path();
        std::fs::write(cache.join("123_library_600x900.jpg"), b"x").unwrap();
        let nested = cache.join("456").join("0123abcd");
        std::fs::create_dir_all(&nested).unwrap();
        for f in ["library_capsule.jpg", "library_hero.jpg", "logo.png"] {
            std::fs::write(nested.join(f), b"x").unwrap();
        }
        std::fs::write(cache.join("456").join("library_600x900.jpg"), b"x").unwrap();

        assert_eq!(
            candidates(cache, 123, Slot::Cover),
            vec![cache.join("123_library_600x900.jpg")]
        );
        let covers = candidates(cache, 456, Slot::Cover);
        assert_eq!(covers.len(), 2);
        assert_eq!(covers[0], nested.join("library_capsule.jpg"));
        assert_eq!(candidates(cache, 456, Slot::Background).len(), 1);
        assert_eq!(candidates(cache, 456, Slot::Logo).len(), 1);
        assert!(candidates(cache, 789, Slot::Cover).is_empty());
        assert!(candidates(cache, 456, Slot::Icon).is_empty());
    }
}
