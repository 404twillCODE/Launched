//! Small file and text helpers shared by the detectors.

use crate::sys;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// Largest text file a detector will read (manifests are tiny; this guards against junk).
const MAX_TEXT: u64 = 32 << 20;

/// Reads a text file as UTF-8 or UTF-16 (by BOM), without the BOM. Invalid UTF-8 is replaced.
pub fn read_text(p: &Path) -> Option<String> {
    let md = std::fs::metadata(p).ok()?;
    if !md.is_file() || md.len() > MAX_TEXT {
        return None;
    }
    let b = std::fs::read(p).ok()?;
    Some(decode_text(&b))
}

pub fn decode_text(b: &[u8]) -> String {
    if let Some(rest) = b.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        return String::from_utf8_lossy(rest).into_owned();
    }
    let utf16 = |rest: &[u8], le: bool| {
        let units: Vec<u16> = rest
            .chunks_exact(2)
            .map(|c| {
                if le {
                    u16::from_le_bytes([c[0], c[1]])
                } else {
                    u16::from_be_bytes([c[0], c[1]])
                }
            })
            .collect();
        String::from_utf16_lossy(&units)
    };
    if let Some(rest) = b.strip_prefix(&[0xFF, 0xFE]) {
        return utf16(rest, true);
    }
    if let Some(rest) = b.strip_prefix(&[0xFE, 0xFF]) {
        return utf16(rest, false);
    }
    String::from_utf8_lossy(b).into_owned()
}

/// Seconds since the Unix epoch of the last modification (0 when unknown).
pub fn mtime(p: &Path) -> i64 {
    std::fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs() as i64)
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// One directory entry, with links already filtered out.
pub struct Entry {
    /// Lower-case file name.
    pub name: String,
    pub path: PathBuf,
    pub is_dir: bool,
    pub len: u64,
}

/// Entries of `dir` except symlinks and junctions. Errors (access denied...) give an empty list.
pub fn list_dir(dir: &Path) -> Vec<Entry> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    rd.flatten()
        .filter_map(|e| {
            let md = e.metadata().ok()?;
            if sys::is_link(&md) {
                return None;
            }
            Some(Entry {
                name: e.file_name().to_string_lossy().to_lowercase(),
                path: e.path(),
                is_dir: md.is_dir(),
                len: md.len(),
            })
        })
        .collect()
}

/// Sub-folders of `dir` (no links), sorted by name for stable output.
pub fn subdirs(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = list_dir(dir)
        .into_iter()
        .filter(|e| e.is_dir)
        .map(|e| e.path)
        .collect();
    v.sort();
    v
}

pub fn file_name_lower(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

pub fn ext_lower(p: &Path) -> String {
    p.extension()
        .map(|x| x.to_string_lossy().to_lowercase())
        .unwrap_or_default()
}

/// A path read from a launcher record: trimmed, unquoted, forward slashes turned around.
pub fn path_from_record(s: &str) -> Option<PathBuf> {
    let t = s.trim().trim_matches('"').trim();
    if t.is_empty() || t.contains('\0') {
        return None;
    }
    Some(crate::model::clean_path(Path::new(&t.replace('/', "\\"))))
}

/// Percent-encodes everything except unreserved URI characters.
pub fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Value of `name="..."` inside an XML start tag (entities decoded).
pub fn xml_attr(tag: &str, name: &str) -> Option<String> {
    let mut rest = tag;
    loop {
        let i = rest.find(name)?;
        let before_ok = i == 0 || rest.as_bytes()[i - 1].is_ascii_whitespace();
        let after = rest[i + name.len()..].trim_start();
        if before_ok {
            if let Some(v) = after.strip_prefix('=') {
                let v = v.trim_start();
                let q = v.chars().next()?;
                if q == '"' || q == '\'' {
                    let body = &v[1..];
                    let end = body.find(q)?;
                    return Some(xml_unescape(&body[..end]));
                }
            }
        }
        rest = &rest[i + name.len()..];
    }
}

/// Text of the first `<tag>...</tag>` in `xml` (entities decoded, trimmed, CDATA unwrapped).
pub fn xml_text(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let mut from = 0;
    loop {
        let i = from + xml[from..].find(&open)?;
        let after = &xml[i + open.len()..];
        let c = after.chars().next()?;
        if c == '>' || c.is_whitespace() || c == '/' {
            let gt = after.find('>')?;
            if after[..gt].ends_with('/') {
                return None;
            }
            let body = &after[gt + 1..];
            let end = body.find(&format!("</{tag}>"))?;
            let mut t = body[..end].trim();
            if let Some(inner) = t
                .strip_prefix("<![CDATA[")
                .and_then(|x| x.strip_suffix("]]>"))
            {
                t = inner.trim();
                return (!t.is_empty()).then(|| t.to_string());
            }
            let t = xml_unescape(t);
            return (!t.is_empty()).then_some(t);
        }
        from = i + open.len();
    }
}

pub fn xml_unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let tail = &rest[i..];
        let Some(semi) = tail.find(';').filter(|&j| j <= 10) else {
            out.push('&');
            rest = &tail[1..];
            continue;
        };
        let ent = &tail[1..semi];
        let ch = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => ent
                .strip_prefix("#x")
                .or_else(|| ent.strip_prefix("#X"))
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| ent.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &tail[semi + 1..];
            }
            None => {
                out.push('&');
                rest = &tail[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_boms() {
        assert_eq!(decode_text(b"\xEF\xBB\xBFhi"), "hi");
        assert_eq!(decode_text(&[0xFF, 0xFE, b'h', 0, b'i', 0]), "hi");
        assert_eq!(decode_text(b"plain"), "plain");
    }

    #[test]
    fn xml_helpers() {
        let x = r#"<a><Name lang="en">Fish &amp; Chips</Name><e/><b x='1' y = "two &lt;3"/></a>"#;
        assert_eq!(xml_text(x, "Name").as_deref(), Some("Fish & Chips"));
        assert_eq!(xml_text(x, "e"), None);
        assert_eq!(
            xml_attr(r#"<b x='1' y = "two &lt;3"/>"#, "y").as_deref(),
            Some("two <3")
        );
        assert_eq!(xml_attr(r#"<b xy="1" y="2"/>"#, "y").as_deref(), Some("2"));
        assert_eq!(xml_unescape("&#233;t&#xE9; & co"), "\u{e9}t\u{e9} & co");
    }

    #[test]
    fn record_paths_are_normalised() {
        assert_eq!(
            path_from_record(" \"D:/Games/X/\" "),
            Some(PathBuf::from("D:\\Games\\X"))
        );
        assert_eq!(path_from_record("  "), None);
    }

    #[test]
    fn url_encoding() {
        assert_eq!(url_encode("a b:c"), "a%20b%3Ac");
    }
}
