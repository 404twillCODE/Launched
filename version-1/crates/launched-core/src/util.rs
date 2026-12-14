//! Windows helpers: drives, shortcuts, executable metadata, sizes.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, UNIX_EPOCH};

pub fn human_bytes(b: u64) -> String {
    const U: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = b as f64;
    let mut i = 0;
    while v >= 1024.0 && i < U.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if i == 0 {
        format!("{b} B")
    } else if v >= 100.0 {
        format!("{:.0} {}", v, U[i])
    } else {
        format!("{:.1} {}", v, U[i])
    }
}

pub fn human_duration(secs: i64) -> String {
    let secs = secs.max(0);
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    if h >= 100 {
        format!("{h} h")
    } else if h > 0 {
        format!("{h} h {m:02} m")
    } else if m > 0 {
        format!("{m} m")
    } else {
        format!("{secs} s")
    }
}

pub fn mtime_secs(p: &Path) -> i64 {
    std::fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn ctime_secs(p: &Path) -> Option<i64> {
    std::fs::metadata(p)
        .and_then(|m| m.created())
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
}

/// True for symlinks/junctions/other reparse points (used to avoid loops).
pub fn is_reparse(meta: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    meta.file_type().is_symlink() || meta.file_attributes() & 0x400 != 0
}

/// Total size of regular files below `dir`, not following links. Stops early after
/// `budget` so one huge tree cannot stall a background worker.
pub fn dir_size(dir: &Path, budget: Duration) -> Option<u64> {
    let start = Instant::now();
    let mut total = 0u64;
    let mut stack = vec![dir.to_path_buf()];
    let mut n = 0usize;
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            n += 1;
            if n.is_multiple_of(512) && start.elapsed() > budget {
                return None;
            }
            let Ok(md) = e.metadata() else { continue };
            if is_reparse(&md) {
                continue;
            }
            if md.is_dir() {
                stack.push(e.path());
            } else {
                total += md.len();
            }
        }
    }
    Some(total)
}

#[derive(Debug, Clone)]
pub struct DriveInfo {
    pub root: PathBuf,
    pub letter: char,
    pub label: String,
    pub kind: DriveKind,
    pub total: u64,
    pub free: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveKind {
    Fixed,
    Removable,
    Network,
    Optical,
    Other,
}

impl DriveKind {
    pub fn label(self) -> &'static str {
        match self {
            DriveKind::Fixed => "Local disk",
            DriveKind::Removable => "Removable / external",
            DriveKind::Network => "Network",
            DriveKind::Optical => "Optical",
            DriveKind::Other => "Other",
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Every mounted drive. Network and optical drives are listed but flagged so callers
/// can skip them for scanning.
pub fn list_drives() -> Vec<DriveInfo> {
    use windows_sys::Win32::Storage::FileSystem::*;
    let mut out = Vec::new();
    let mask = unsafe { GetLogicalDrives() };
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let letter = (b'A' + i as u8) as char;
        let root = format!("{letter}:\\");
        let w = wide(&root);
        let kind = match unsafe { GetDriveTypeW(w.as_ptr()) } {
            3 => DriveKind::Fixed,
            2 => DriveKind::Removable,
            4 => DriveKind::Network,
            5 => DriveKind::Optical,
            _ => DriveKind::Other,
        };
        let (mut free, mut total, mut _tf) = (0u64, 0u64, 0u64);
        let ok = unsafe { GetDiskFreeSpaceExW(w.as_ptr(), &mut free, &mut total, &mut _tf) };
        if ok == 0 && kind != DriveKind::Fixed && kind != DriveKind::Removable {
            continue;
        }
        let mut label_buf = [0u16; 261];
        let got = unsafe {
            GetVolumeInformationW(
                w.as_ptr(),
                label_buf.as_mut_ptr(),
                label_buf.len() as u32,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
            )
        };
        if got == 0 && ok == 0 {
            continue; // empty card reader etc.
        }
        let len = label_buf.iter().position(|&c| c == 0).unwrap_or(0);
        out.push(DriveInfo {
            root: PathBuf::from(root),
            letter,
            label: String::from_utf16_lossy(&label_buf[..len]),
            kind,
            total,
            free,
        });
    }
    out
}

/// Drives suitable for scanning (local fixed + removable).
pub fn scannable_drives() -> Vec<DriveInfo> {
    list_drives()
        .into_iter()
        .filter(|d| matches!(d.kind, DriveKind::Fixed | DriveKind::Removable))
        .collect()
}

pub fn drive_letter_of(p: &Path) -> Option<char> {
    let s = p.to_string_lossy();
    let mut c = s.chars();
    let l = c.next()?;
    (c.next()? == ':' && l.is_ascii_alphabetic()).then(|| l.to_ascii_uppercase())
}

/// Parses a `.lnk` and returns the target path and arguments (best effort; `None` for
/// shortcuts that point at shell objects/UWP apps).
pub fn parse_lnk(path: &Path) -> Option<(PathBuf, String)> {
    let b = std::fs::read(path).ok()?;
    if b.len() < 0x4C || u32::from_le_bytes(b[0..4].try_into().ok()?) != 0x4C {
        return None;
    }
    let flags = u32::from_le_bytes(b[0x14..0x18].try_into().ok()?);
    let mut off = 0x4Cusize;
    let u16at = |o: usize| -> Option<usize> {
        Some(u16::from_le_bytes(b.get(o..o + 2)?.try_into().ok()?) as usize)
    };
    let u32at = |o: usize| -> Option<usize> {
        Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?) as usize)
    };
    if flags & 0x1 != 0 {
        off += 2 + u16at(off)?; // LinkTargetIDList
    }
    let mut target: Option<PathBuf> = None;
    if flags & 0x2 != 0 {
        let li = off;
        let size = u32at(li)?;
        let hdr = u32at(li + 4)?;
        let lflags = u32at(li + 8)?;
        if lflags & 1 != 0 {
            let local_off = u32at(li + 16)?;
            let suffix_off = u32at(li + 24)?;
            let read_ansi = |o: usize| -> Option<String> {
                let s = b.get(o..)?;
                let end = s.iter().position(|&c| c == 0)?;
                Some(String::from_utf8_lossy(&s[..end]).into_owned())
            };
            let mut base = None;
            if hdr >= 0x24 {
                let uni_off = u32at(li + 28)?;
                if uni_off != 0 {
                    let s = b.get(li + uni_off..)?;
                    let units: Vec<u16> = s
                        .chunks_exact(2)
                        .map(|c| u16::from_le_bytes([c[0], c[1]]))
                        .take_while(|&c| c != 0)
                        .collect();
                    base = Some(String::from_utf16_lossy(&units));
                }
            }
            let base = base.or_else(|| read_ansi(li + local_off))?;
            let suffix = read_ansi(li + suffix_off).unwrap_or_default();
            target = Some(PathBuf::from(format!("{base}{suffix}")));
        }
        off += size;
    }
    let target = target?;
    // Optional StringData: name, relative path, working dir, arguments, icon
    let mut args = String::new();
    let mut idx = 0;
    for bit in [0x4u32, 0x8, 0x10, 0x20, 0x40] {
        if flags & bit == 0 {
            idx += 1;
            continue;
        }
        let count = u16at(off)?;
        off += 2;
        let unicode = flags & 0x80 != 0;
        let bytes = if unicode { count * 2 } else { count };
        let raw = b.get(off..off + bytes)?;
        if idx == 3 {
            args = if unicode {
                let u: Vec<u16> = raw
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                String::from_utf16_lossy(&u)
            } else {
                String::from_utf8_lossy(raw).into_owned()
            };
        }
        off += bytes;
        idx += 1;
    }
    Some((target, args))
}

#[derive(Debug, Clone, Default)]
pub struct ExeInfo {
    pub product_name: Option<String>,
    pub file_description: Option<String>,
    pub company: Option<String>,
    pub original_filename: Option<String>,
}

/// Reads the version resource of an executable without running it.
pub fn exe_info(path: &Path) -> ExeInfo {
    use windows_sys::Win32::Storage::FileSystem::*;
    let mut info = ExeInfo::default();
    let w = wide(&path.to_string_lossy());
    unsafe {
        let mut handle = 0u32;
        let size = GetFileVersionInfoSizeW(w.as_ptr(), &mut handle);
        if size == 0 || size > 4 * 1024 * 1024 {
            return info;
        }
        let mut buf = vec![0u8; size as usize];
        if GetFileVersionInfoW(w.as_ptr(), 0, size, buf.as_mut_ptr() as *mut _) == 0 {
            return info;
        }
        let mut lang = 0x040904B0u32;
        let mut p: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut len = 0u32;
        let tq = wide("\\VarFileInfo\\Translation");
        if VerQueryValueW(buf.as_ptr() as *const _, tq.as_ptr(), &mut p, &mut len) != 0
            && len >= 4
            && !p.is_null()
        {
            let t = std::slice::from_raw_parts(p as *const u16, 2);
            lang = ((t[0] as u32) << 16) | t[1] as u32;
        }
        let q = |name: &str| -> Option<String> {
            let key = wide(&format!("\\StringFileInfo\\{lang:08x}\\{name}"));
            let mut p: *mut core::ffi::c_void = std::ptr::null_mut();
            let mut len = 0u32;
            if VerQueryValueW(buf.as_ptr() as *const _, key.as_ptr(), &mut p, &mut len) == 0
                || len == 0
                || p.is_null()
            {
                return None;
            }
            let s = std::slice::from_raw_parts(p as *const u16, len as usize);
            let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
            let t = String::from_utf16_lossy(&s[..end]).trim().to_string();
            (!t.is_empty()).then_some(t)
        };
        info.product_name = q("ProductName");
        info.file_description = q("FileDescription");
        info.company = q("CompanyName");
        info.original_filename = q("OriginalFilename");
    }
    info
}

/// Validates a path the user or a manifest handed us before we act on it.
pub fn validate_exe_path(p: &Path) -> Result<(), String> {
    let s = p.to_string_lossy();
    if s.contains('\0') || s.len() > 32_000 {
        return Err("path is not valid".into());
    }
    if !p.is_absolute() {
        return Err("path must be absolute".into());
    }
    if s.starts_with("\\\\") && !s.starts_with("\\\\?\\") {
        return Err("network paths are not launched for safety".into());
    }
    let ext = p
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if !matches!(ext.as_str(), "exe" | "bat" | "cmd" | "com" | "lnk") {
        return Err(format!("'.{ext}' files cannot be launched directly"));
    }
    if !p.is_file() {
        return Err("file does not exist".into());
    }
    Ok(())
}

/// Splits a command line into arguments honouring double quotes. Never goes through a shell.
pub fn split_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_q = false;
    let mut any = false;
    for c in s.chars() {
        match c {
            '"' => {
                in_q = !in_q;
                any = true;
            }
            c if c.is_whitespace() && !in_q => {
                if any || !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => cur.push(c),
        }
    }
    if any || !cur.is_empty() {
        out.push(cur);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_and_durations() {
        assert_eq!(human_bytes(0), "0 B");
        assert_eq!(human_bytes(1536), "1.5 KB");
        assert_eq!(human_bytes(5 * 1024 * 1024 * 1024), "5.0 GB");
        assert_eq!(human_duration(45), "45 s");
        assert_eq!(human_duration(3720), "1 h 02 m");
    }

    #[test]
    fn arg_splitting() {
        assert_eq!(split_args("-a \"b c\" d"), vec!["-a", "b c", "d"]);
        assert_eq!(split_args("   "), Vec::<String>::new());
        assert_eq!(split_args("\"\""), vec![""]);
    }

    #[test]
    fn exe_validation() {
        assert!(validate_exe_path(Path::new("relative.exe")).is_err());
        assert!(validate_exe_path(Path::new("C:\\nope\\x.exe")).is_err());
        assert!(validate_exe_path(Path::new("C:\\Windows\\notepad.txt")).is_err());
        assert!(validate_exe_path(Path::new("\\\\server\\share\\a.exe")).is_err());
        assert!(validate_exe_path(Path::new("C:\\Windows\\System32\\notepad.exe")).is_ok());
    }

    #[test]
    fn drives_include_system_drive() {
        let d = list_drives();
        assert!(d.iter().any(|d| d.letter == 'C'));
        assert!(d.iter().find(|d| d.letter == 'C').unwrap().total > 0);
    }

    #[test]
    fn reads_version_info_of_a_system_exe() {
        let i = exe_info(Path::new("C:\\Windows\\System32\\notepad.exe"));
        assert!(i.product_name.is_some() || i.file_description.is_some());
    }
}
