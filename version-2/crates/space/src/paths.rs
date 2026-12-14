//! Comparing Windows paths as text, so decisions stay pure and testable.
//!
//! A *key* is a full local-drive path, lower-cased, with backslashes, no `\\?\` prefix,
//! and no trailing backslash (except for a drive root such as `c:\`).

use std::path::Path;

/// The comparison key for a path, or `None` if it is not a full path on a drive letter.
pub fn key(raw: &str) -> Option<String> {
    let s = raw.trim().trim_matches('"').trim();
    if s.contains('\0') || s.len() > 32_000 {
        return None;
    }
    let s = s.replace('/', "\\");
    let s = s.strip_prefix("\\\\?\\").unwrap_or(&s);
    let mut chars = s.chars();
    let letter = chars.next()?;
    if !letter.is_ascii_alphabetic() || chars.next()? != ':' {
        return None;
    }
    let rest = &s[2..];
    if !rest.starts_with('\\') {
        return None;
    }
    // collapse repeated separators and resolve `.` / `..` textually
    let mut parts: Vec<&str> = Vec::new();
    for part in rest.split('\\') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    let mut out = format!("{}:\\", letter.to_ascii_lowercase());
    out.push_str(&parts.join("\\").to_lowercase());
    Some(out)
}

/// [`key`] for a [`Path`].
pub fn path_key(p: &Path) -> Option<String> {
    key(&p.to_string_lossy())
}

/// True for `c:\`.
pub fn is_drive_root(key: &str) -> bool {
    key.len() == 3
}

/// The drive letter of a key, upper-case.
pub fn drive(key: &str) -> Option<char> {
    key.chars()
        .next()
        .filter(char::is_ascii_alphabetic)
        .map(|c| c.to_ascii_uppercase())
}

/// True when `inner` is `outer` or lies inside it.
pub fn within(inner: &str, outer: &str) -> bool {
    if inner == outer {
        return true;
    }
    if is_drive_root(outer) {
        return inner.starts_with(outer);
    }
    inner.len() > outer.len() && inner.starts_with(outer) && inner.as_bytes()[outer.len()] == b'\\'
}

/// The parent of a key, if it has one.
pub fn parent(key: &str) -> Option<String> {
    if is_drive_root(key) {
        return None;
    }
    let cut = key.rfind('\\')?;
    Some(if cut == 2 {
        key[..3].to_string()
    } else {
        key[..cut].to_string()
    })
}

/// True only for a full path on a local drive letter (`C:\…`). Network shares, device
/// paths and any other kind of prefix are refused.
pub fn is_drive_path(p: &Path) -> bool {
    use std::path::{Component, Prefix};
    let s = p.as_os_str().to_string_lossy();
    if s.contains('\0') || s.len() > 32_000 {
        return false;
    }
    match p.components().next() {
        Some(Component::Prefix(prefix)) => {
            matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)) && p.is_absolute()
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_normalise_slashes_case_and_prefixes() {
        assert_eq!(key("D:/Games/Some Game/").unwrap(), "d:\\games\\some game");
        assert_eq!(key("\"C:\\A\\\\B\\.\\c\\..\\\"").unwrap(), "c:\\a\\b");
        assert_eq!(key("\\\\?\\E:\\X").unwrap(), "e:\\x");
        assert_eq!(key("d:").as_deref(), None);
        assert_eq!(key("D:\\").unwrap(), "d:\\");
        assert_eq!(key("D:/").unwrap(), "d:\\");
        for bad in ["", "Games\\x", "\\\\server\\share", "C:relative", "1:\\x"] {
            assert_eq!(key(bad), None, "{bad}");
        }
    }

    #[test]
    fn containment_respects_folder_boundaries() {
        assert!(within("d:\\games\\a", "d:\\games"));
        assert!(within("d:\\games", "d:\\games"));
        assert!(!within("d:\\games2\\a", "d:\\games"));
        assert!(within("d:\\anything", "d:\\"));
        assert!(!within("c:\\x", "d:\\"));
        assert_eq!(parent("d:\\a\\b").as_deref(), Some("d:\\a"));
        assert_eq!(parent("d:\\a").as_deref(), Some("d:\\"));
        assert_eq!(parent("d:\\"), None);
        assert_eq!(drive("d:\\a"), Some('D'));
    }

    #[test]
    fn only_local_drive_paths_are_accepted() {
        for ok in ["C:\\Games\\a.exe", "d:/x/y", "\\\\?\\C:\\Games\\a.exe"] {
            assert!(is_drive_path(Path::new(ok)), "{ok}");
        }
        for bad in [
            "\\\\server\\share\\a.exe",
            "\\\\?\\UNC\\server\\share\\a.exe",
            "\\\\.\\PhysicalDrive0",
            "C:relative.exe",
            "Games\\a.exe",
            "",
        ] {
            assert!(!is_drive_path(Path::new(bad)), "{bad}");
        }
    }
}
