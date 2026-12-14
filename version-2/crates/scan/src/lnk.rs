//! Minimal reader for Windows shortcut (`.lnk`) files: target path, arguments and
//! working folder. Shortcuts to shell objects (store apps, control panel) give `None`.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shortcut {
    pub target: PathBuf,
    pub args: String,
    pub working_dir: Option<PathBuf>,
}

const HAS_ID_LIST: u32 = 0x1;
const HAS_LINK_INFO: u32 = 0x2;
const HAS_NAME: u32 = 0x4;
const HAS_RELATIVE_PATH: u32 = 0x8;
const HAS_WORKING_DIR: u32 = 0x10;
const HAS_ARGUMENTS: u32 = 0x20;
const HAS_ICON: u32 = 0x40;
const IS_UNICODE: u32 = 0x80;
const ENV_BLOCK: u32 = 0xA000_0001;

struct Reader<'a> {
    b: &'a [u8],
}

impl Reader<'_> {
    fn u16(&self, at: usize) -> Option<usize> {
        Some(u16::from_le_bytes(self.b.get(at..at + 2)?.try_into().ok()?) as usize)
    }
    fn u32(&self, at: usize) -> Option<usize> {
        Some(u32::from_le_bytes(self.b.get(at..at + 4)?.try_into().ok()?) as usize)
    }
    fn ansi_z(&self, at: usize) -> Option<String> {
        let s = self.b.get(at..)?;
        let end = s.iter().position(|&c| c == 0)?;
        Some(String::from_utf8_lossy(&s[..end]).into_owned())
    }
    fn wide_z(&self, at: usize, max_units: usize) -> Option<String> {
        let s = self.b.get(at..)?;
        let units: Vec<u16> = s
            .chunks_exact(2)
            .take(max_units)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&c| c != 0)
            .collect();
        Some(String::from_utf16_lossy(&units))
    }
}

pub fn read(path: &Path) -> Option<Shortcut> {
    let md = std::fs::metadata(path).ok()?;
    if md.len() > 1 << 20 {
        return None;
    }
    parse(&std::fs::read(path).ok()?, path.parent())
}

/// `base` is the folder the shortcut lives in (for relative targets).
pub fn parse(b: &[u8], base: Option<&Path>) -> Option<Shortcut> {
    let r = Reader { b };
    if r.u32(0)? != 0x4C || b.get(4..20)? != [1, 20, 2, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46]
    {
        return None;
    }
    let flags = r.u32(0x14)? as u32;
    let mut at = 0x4C;
    if flags & HAS_ID_LIST != 0 {
        at += 2 + r.u16(at)?;
    }
    let mut target: Option<String> = None;
    if flags & HAS_LINK_INFO != 0 {
        let size = r.u32(at)?;
        let header = r.u32(at + 4)?;
        let info_flags = r.u32(at + 8)?;
        if info_flags & 1 != 0 {
            let suffix = r.ansi_z(at + r.u32(at + 24)?).unwrap_or_default();
            let mut local = None;
            if header >= 0x24 {
                let off = r.u32(at + 28)?;
                if off != 0 {
                    local = r.wide_z(at + off, 1024);
                }
            }
            let local = local.or_else(|| r.ansi_z(at + r.u32(at + 16)?))?;
            target = Some(format!("{local}{suffix}"));
        }
        at += size;
    }
    // StringData: name, relative path, working dir, arguments, icon location
    let unicode = flags & IS_UNICODE != 0;
    let mut strings: [Option<String>; 5] = Default::default();
    for (slot, bit) in [
        HAS_NAME,
        HAS_RELATIVE_PATH,
        HAS_WORKING_DIR,
        HAS_ARGUMENTS,
        HAS_ICON,
    ]
    .iter()
    .enumerate()
    {
        if flags & bit == 0 {
            continue;
        }
        let count = r.u16(at)?;
        at += 2;
        let bytes = if unicode { count * 2 } else { count };
        let raw = b.get(at..at + bytes)?;
        strings[slot] = Some(if unicode {
            let u: Vec<u16> = raw
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            String::from_utf16_lossy(&u)
        } else {
            String::from_utf8_lossy(raw).into_owned()
        });
        at += bytes;
    }
    // ExtraData: an environment-variable target ("%ProgramFiles%\...") when LinkInfo is missing
    if target.is_none() {
        let mut p = at;
        while let (Some(size), Some(sig)) = (r.u32(p), r.u32(p + 4)) {
            if size < 8 {
                break;
            }
            if sig as u32 == ENV_BLOCK && size >= 0x314 {
                let t = r
                    .wide_z(p + 8 + 260, 260)
                    .filter(|s| !s.is_empty())
                    .or_else(|| r.ansi_z(p + 8));
                target = t.map(|t| expand_env(&t));
                break;
            }
            p += size;
        }
    }
    if target.is_none() {
        if let (Some(rel), Some(base)) = (&strings[1], base) {
            target = Some(base.join(rel).to_string_lossy().into_owned());
        }
    }
    let target = target.filter(|t| !t.trim().is_empty())?;
    Some(Shortcut {
        target: PathBuf::from(target),
        args: strings[3].take().unwrap_or_default(),
        working_dir: strings[2]
            .take()
            .filter(|w| !w.is_empty())
            .map(|w| PathBuf::from(expand_env(&w))),
    })
}

/// Expands `%NAME%` from the process environment; unknown names are left as they are.
fn expand_env(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('%') {
        out.push_str(&rest[..i]);
        let tail = &rest[i + 1..];
        match tail.find('%') {
            Some(j) if j > 0 => {
                let name = &tail[..j];
                match std::env::var(name) {
                    Ok(v) => out.push_str(&v),
                    Err(_) => {
                        out.push('%');
                        out.push_str(name);
                        out.push('%');
                    }
                }
                rest = &tail[j + 1..];
            }
            _ => {
                out.push('%');
                rest = tail;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Builds a minimal shortcut with a LinkInfo local path (used by tests in several modules).
#[cfg(test)]
pub fn build(target: &str, args: &str) -> Vec<u8> {
    let mut b = vec![0u8; 0x4C];
    b[0] = 0x4C;
    b[4..20].copy_from_slice(&[1, 20, 2, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
    let flags = HAS_LINK_INFO | if args.is_empty() { 0 } else { HAS_ARGUMENTS } | IS_UNICODE;
    b[0x14..0x18].copy_from_slice(&flags.to_le_bytes());
    // LinkInfo with header size 0x1C, ANSI local base path + empty suffix
    let path = target.as_bytes();
    let header = 0x1Cusize;
    let local_off = header;
    let suffix_off = local_off + path.len() + 1;
    let size = suffix_off + 1;
    let mut li = vec![0u8; size];
    li[0..4].copy_from_slice(&(size as u32).to_le_bytes());
    li[4..8].copy_from_slice(&(header as u32).to_le_bytes());
    li[8..12].copy_from_slice(&1u32.to_le_bytes());
    li[16..20].copy_from_slice(&(local_off as u32).to_le_bytes());
    li[24..28].copy_from_slice(&(suffix_off as u32).to_le_bytes());
    li[local_off..local_off + path.len()].copy_from_slice(path);
    b.extend(li);
    if !args.is_empty() {
        let u: Vec<u16> = args.encode_utf16().collect();
        b.extend((u.len() as u16).to_le_bytes());
        for c in u {
            b.extend(c.to_le_bytes());
        }
    }
    b.extend([0, 0, 0, 0]);
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_target_and_arguments() {
        let b = build("C:\\Games\\Orbit\\orbit.exe", "-windowed -fps 60");
        let s = parse(&b, None).unwrap();
        assert_eq!(s.target, PathBuf::from("C:\\Games\\Orbit\\orbit.exe"));
        assert_eq!(s.args, "-windowed -fps 60");
    }

    #[test]
    fn rejects_other_files() {
        assert!(parse(
            b"not a shortcut at all, just text padding.........................................",
            None
        )
        .is_none());
        let mut b = build("C:\\x.exe", "");
        b.truncate(0x50);
        assert!(parse(&b, None).is_none());
    }

    #[test]
    fn expands_environment_names() {
        std::env::set_var("LAUNCHED_SCAN_TEST_DIR", "C:\\Somewhere");
        assert_eq!(
            expand_env("%LAUNCHED_SCAN_TEST_DIR%\\a.exe"),
            "C:\\Somewhere\\a.exe"
        );
        assert_eq!(expand_env("%NOPE_NOT_SET_XYZ%\\a"), "%NOPE_NOT_SET_XYZ%\\a");
        assert_eq!(expand_env("100%"), "100%");
    }
}
