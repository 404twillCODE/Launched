//! Thin wrappers over the Windows APIs the scanner needs: registry reads, drive list,
//! executable version resources and background thread priority. All read-only.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Registry root plus view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Hive {
    CurrentUser,
    /// HKEY_LOCAL_MACHINE, 64-bit view.
    LocalMachine,
    /// HKEY_LOCAL_MACHINE, 32-bit view (what 32-bit installers write to `WOW6432Node`).
    LocalMachine32,
}

/// Read-only registry access. Swappable so detectors can be tested with fixtures.
pub trait Registry: Send + Sync {
    /// Names of the direct subkeys of `path` (empty when the key is missing).
    fn subkeys(&self, hive: Hive, path: &str) -> Vec<String>;
    /// A string value (REG_SZ / REG_EXPAND_SZ, not expanded). `name` "" is the default value.
    fn string(&self, hive: Hive, path: &str, name: &str) -> Option<String>;
    fn dword(&self, hive: Hive, path: &str, name: &str) -> Option<u32>;
    /// `true` when the key exists.
    fn exists(&self, hive: Hive, path: &str) -> bool;
}

/// The live Windows registry.
pub struct WinRegistry;

struct Key(windows_sys::Win32::System::Registry::HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::System::Registry::RegCloseKey(self.0);
        }
    }
}

fn open_key(hive: Hive, path: &str) -> Option<Key> {
    use windows_sys::Win32::System::Registry::*;
    let (root, view) = match hive {
        Hive::CurrentUser => (HKEY_CURRENT_USER, 0),
        Hive::LocalMachine => (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY),
        Hive::LocalMachine32 => (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY),
    };
    let w = wide(path);
    let mut out: HKEY = std::ptr::null_mut();
    let rc = unsafe { RegOpenKeyExW(root, w.as_ptr(), 0, KEY_READ | view, &mut out) };
    (rc == 0).then_some(Key(out))
}

fn query(key: &Key, name: &str) -> Option<(u32, Vec<u8>)> {
    use windows_sys::Win32::System::Registry::RegQueryValueExW;
    let w = wide(name);
    let mut ty = 0u32;
    let mut len = 0u32;
    let rc = unsafe {
        RegQueryValueExW(
            key.0,
            w.as_ptr(),
            std::ptr::null(),
            &mut ty,
            std::ptr::null_mut(),
            &mut len,
        )
    };
    if rc != 0 || len > 1 << 20 {
        return None;
    }
    let mut buf = vec![0u8; len as usize + 2];
    let mut len2 = len;
    let rc = unsafe {
        RegQueryValueExW(
            key.0,
            w.as_ptr(),
            std::ptr::null(),
            &mut ty,
            buf.as_mut_ptr(),
            &mut len2,
        )
    };
    if rc != 0 {
        return None;
    }
    buf.truncate(len2 as usize);
    Some((ty, buf))
}

impl Registry for WinRegistry {
    fn subkeys(&self, hive: Hive, path: &str) -> Vec<String> {
        use windows_sys::Win32::System::Registry::RegEnumKeyExW;
        let Some(key) = open_key(hive, path) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut buf = [0u16; 512];
        for i in 0u32.. {
            let mut len = buf.len() as u32;
            let rc = unsafe {
                RegEnumKeyExW(
                    key.0,
                    i,
                    buf.as_mut_ptr(),
                    &mut len,
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            match rc {
                0 => out.push(String::from_utf16_lossy(&buf[..len as usize])),
                234 => continue, // ERROR_MORE_DATA: absurdly long name, skip it
                _ => break,      // ERROR_NO_MORE_ITEMS or a real failure
            }
        }
        out
    }

    fn string(&self, hive: Hive, path: &str, name: &str) -> Option<String> {
        use windows_sys::Win32::System::Registry::{REG_EXPAND_SZ, REG_SZ};
        let key = open_key(hive, path)?;
        let (ty, data) = query(&key, name)?;
        if ty != REG_SZ && ty != REG_EXPAND_SZ {
            return None;
        }
        let units: Vec<u16> = data
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&c| c != 0)
            .collect();
        Some(String::from_utf16_lossy(&units))
    }

    fn dword(&self, hive: Hive, path: &str, name: &str) -> Option<u32> {
        use windows_sys::Win32::System::Registry::REG_DWORD;
        let key = open_key(hive, path)?;
        let (ty, data) = query(&key, name)?;
        (ty == REG_DWORD && data.len() >= 4)
            .then(|| u32::from_le_bytes([data[0], data[1], data[2], data[3]]))
    }

    fn exists(&self, hive: Hive, path: &str) -> bool {
        open_key(hive, path).is_some()
    }
}

/// An in-memory registry for tests and fixtures. Paths and names are case-insensitive;
/// `subkeys` returns names with the casing they were first written with.
#[derive(Default, Clone)]
pub struct MemRegistry {
    keys: HashMap<(Hive, String), MemKey>,
}

#[derive(Default, Clone)]
struct MemKey {
    name: String,
    values: HashMap<String, MemValue>,
}

#[derive(Clone)]
enum MemValue {
    Str(String),
    Dword(u32),
}

impl MemRegistry {
    pub fn new() -> MemRegistry {
        MemRegistry::default()
    }

    fn touch(&mut self, hive: Hive, path: &str) -> &mut MemKey {
        let parts: Vec<&str> = path.split('\\').filter(|s| !s.is_empty()).collect();
        for i in 1..=parts.len() {
            let k = self
                .keys
                .entry((hive, parts[..i].join("\\").to_lowercase()))
                .or_default();
            if k.name.is_empty() {
                k.name = parts[i - 1].to_string();
            }
        }
        self.keys
            .entry((hive, parts.join("\\").to_lowercase()))
            .or_default()
    }

    pub fn set_str(&mut self, hive: Hive, path: &str, name: &str, value: &str) -> &mut Self {
        self.touch(hive, path)
            .values
            .insert(name.to_lowercase(), MemValue::Str(value.to_string()));
        self
    }

    pub fn set_dword(&mut self, hive: Hive, path: &str, name: &str, value: u32) -> &mut Self {
        self.touch(hive, path)
            .values
            .insert(name.to_lowercase(), MemValue::Dword(value));
        self
    }

    pub fn add_key(&mut self, hive: Hive, path: &str) -> &mut Self {
        self.touch(hive, path);
        self
    }

    fn value(&self, hive: Hive, path: &str, name: &str) -> Option<&MemValue> {
        let path = path.trim_matches('\\').to_lowercase();
        self.keys
            .get(&(hive, path))?
            .values
            .get(&name.to_lowercase())
    }
}

impl Registry for MemRegistry {
    fn subkeys(&self, hive: Hive, path: &str) -> Vec<String> {
        let prefix = format!("{}\\", path.trim_matches('\\').to_lowercase());
        let mut out: Vec<String> = self
            .keys
            .iter()
            .filter(|((h, k), _)| {
                *h == hive && k.starts_with(&prefix) && !k[prefix.len()..].contains('\\')
            })
            .map(|(_, v)| v.name.clone())
            .collect();
        out.sort();
        out
    }

    fn string(&self, hive: Hive, path: &str, name: &str) -> Option<String> {
        match self.value(hive, path, name)? {
            MemValue::Str(s) => Some(s.clone()),
            MemValue::Dword(_) => None,
        }
    }

    fn dword(&self, hive: Hive, path: &str, name: &str) -> Option<u32> {
        match self.value(hive, path, name)? {
            MemValue::Dword(d) => Some(*d),
            MemValue::Str(_) => None,
        }
    }

    fn exists(&self, hive: Hive, path: &str) -> bool {
        self.keys
            .contains_key(&(hive, path.trim_matches('\\').to_lowercase()))
    }
}

/// Local fixed and removable drives (`C:\`, `D:\` ...). Network, optical and empty drives are left out.
pub fn local_drives() -> Vec<PathBuf> {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_FIXED: u32 = 3;
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let root = format!("{}:\\", (b'A' + i as u8) as char);
        let w = wide(&root);
        let ty = unsafe { GetDriveTypeW(w.as_ptr()) };
        if (ty == DRIVE_FIXED || ty == DRIVE_REMOVABLE) && Path::new(&root).is_dir() {
            out.push(PathBuf::from(root));
        }
    }
    out
}

/// Strings from an executable's version resource. Reading it never runs the file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExeInfo {
    pub product_name: Option<String>,
    pub company: Option<String>,
    pub description: Option<String>,
}

pub fn exe_info(path: &Path) -> ExeInfo {
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
    };
    let mut info = ExeInfo::default();
    let w = wide(&path.to_string_lossy());
    let mut handle = 0u32;
    let size = unsafe { GetFileVersionInfoSizeW(w.as_ptr(), &mut handle) };
    if size == 0 || size > 8 << 20 {
        return info;
    }
    let mut buf = vec![0u8; size as usize];
    if unsafe { GetFileVersionInfoW(w.as_ptr(), 0, size, buf.as_mut_ptr().cast()) } == 0 {
        return info;
    }
    let read = |sub: &str| -> Option<(*const u8, usize)> {
        let q = wide(sub);
        let mut p: *mut core::ffi::c_void = std::ptr::null_mut();
        let mut len = 0u32;
        let ok = unsafe { VerQueryValueW(buf.as_ptr().cast(), q.as_ptr(), &mut p, &mut len) };
        (ok != 0 && !p.is_null() && len > 0).then_some((p as *const u8, len as usize))
    };
    // language/codepage pairs: try the file's own first, then US English Unicode
    let mut langs: Vec<u32> = Vec::new();
    if let Some((p, len)) = read("\\VarFileInfo\\Translation") {
        let bytes = unsafe { std::slice::from_raw_parts(p, len) };
        for c in bytes.chunks_exact(4) {
            let lang = u16::from_le_bytes([c[0], c[1]]) as u32;
            let cp = u16::from_le_bytes([c[2], c[3]]) as u32;
            langs.push((lang << 16) | cp);
        }
    }
    langs.push(0x0409_04B0);
    langs.push(0x0409_04E4);
    let text = |name: &str| -> Option<String> {
        langs.iter().find_map(|l| {
            let (p, len) = read(&format!("\\StringFileInfo\\{l:08x}\\{name}"))?;
            // `len` counts UTF-16 units for string values
            let units = unsafe { std::slice::from_raw_parts(p as *const u16, len) };
            let end = units.iter().position(|&c| c == 0).unwrap_or(units.len());
            let s = String::from_utf16_lossy(&units[..end]).trim().to_string();
            (!s.is_empty()).then_some(s)
        })
    };
    info.product_name = text("ProductName");
    info.company = text("CompanyName");
    info.description = text("FileDescription");
    info
}

/// Puts the calling thread into background mode: lowest CPU scheduling and low I/O and
/// memory priority, so a scan never makes the PC feel slow. Only for threads the crate owns.
pub fn enter_background_mode() {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
    };
    unsafe {
        SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
    }
}

/// Symlinks, junctions and other reparse points are never followed (no loops, no double counting).
pub fn is_link(md: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    md.file_type().is_symlink() || md.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mem_registry_lists_and_reads() {
        let mut r = MemRegistry::new();
        r.set_str(
            Hive::LocalMachine,
            "SOFTWARE\\Vendor\\Games\\One",
            "Path",
            "C:\\One",
        );
        r.set_dword(
            Hive::LocalMachine,
            "SOFTWARE\\Vendor\\Games\\Two",
            "Flag",
            1,
        );
        r.add_key(Hive::LocalMachine, "SOFTWARE\\Vendor\\Games\\MixedCase");
        let subs = r.subkeys(Hive::LocalMachine, "software\\vendor\\games");
        assert_eq!(subs, vec!["MixedCase", "One", "Two"]);
        assert_eq!(
            r.string(Hive::LocalMachine, "software\\vendor\\games\\one", "path")
                .as_deref(),
            Some("C:\\One")
        );
        assert_eq!(
            r.dword(Hive::LocalMachine, "SOFTWARE\\Vendor\\Games\\Two", "Flag"),
            Some(1)
        );
        assert!(r
            .subkeys(Hive::CurrentUser, "SOFTWARE\\Vendor\\Games")
            .is_empty());
    }

    #[test]
    fn real_registry_reads_a_value_every_windows_has() {
        let r = WinRegistry;
        let v = r.string(
            Hive::LocalMachine,
            "SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion",
            "ProductName",
        );
        assert!(v.is_some());
        assert!(!r.subkeys(Hive::LocalMachine, "SOFTWARE").is_empty());
    }

    #[test]
    fn version_resource_of_a_system_exe() {
        let windir = std::env::var_os("WINDIR").map(PathBuf::from).unwrap();
        let info = exe_info(&windir.join("explorer.exe"));
        assert!(info.company.unwrap_or_default().contains("Microsoft"));
    }
}
