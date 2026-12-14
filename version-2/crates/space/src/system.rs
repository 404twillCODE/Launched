//! Read-only facts about this PC: Windows' list of installed programs, registered link
//! handlers, installed Store packages, and drives. Nothing here writes or starts anything.

use crate::entries::{Hive, UninstallEntry};
use crate::space::Disk;
use std::path::PathBuf;
use windows_sys::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS};
use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives,
};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CLASSES_ROOT,
    HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY,
    RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
};

const UNINSTALL: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall";
const PACKAGES: &str = "Software\\Classes\\Local Settings\\Software\\Microsoft\\Windows\\CurrentVersion\\AppModel\\Repository\\Packages";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// An open registry key, closed on drop.
struct Key(HKEY);

impl Key {
    fn open(parent: HKEY, path: &str, view: u32) -> Result<Key, u32> {
        let mut key: HKEY = std::ptr::null_mut();
        let path = wide(path);
        // SAFETY: `parent` is a predefined or open key and `path` is NUL-terminated.
        let rc = unsafe { RegOpenKeyExW(parent, path.as_ptr(), 0, KEY_READ | view, &mut key) };
        if rc == ERROR_SUCCESS {
            Ok(Key(key))
        } else {
            Err(rc)
        }
    }

    /// A string value (`REG_SZ`, or `REG_EXPAND_SZ` with variables expanded), any length.
    fn string(&self, name: &str) -> Option<String> {
        let name = wide(name);
        let mut len: u32 = 0;
        // SAFETY: a size query: no buffer, `len` receives the byte count.
        let rc = unsafe {
            RegGetValueW(
                self.0,
                std::ptr::null(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut len,
            )
        };
        if rc != ERROR_SUCCESS && rc != ERROR_MORE_DATA {
            return None;
        }
        // expanded values can grow between the two calls; retry a few times
        for _ in 0..4 {
            let mut buf = vec![0u16; (len as usize).div_ceil(2) + 1];
            let mut bytes = (buf.len() * 2) as u32;
            // SAFETY: `buf` holds `bytes` bytes; the names are NUL-terminated.
            let rc = unsafe {
                RegGetValueW(
                    self.0,
                    std::ptr::null(),
                    name.as_ptr(),
                    RRF_RT_REG_SZ,
                    std::ptr::null_mut(),
                    buf.as_mut_ptr().cast(),
                    &mut bytes,
                )
            };
            if rc == ERROR_MORE_DATA {
                len = bytes;
                continue;
            }
            if rc != ERROR_SUCCESS {
                return None;
            }
            let chars = (bytes as usize / 2).min(buf.len());
            let s = String::from_utf16_lossy(&buf[..chars]);
            let s = s.trim_end_matches('\0').to_string();
            return Some(s).filter(|s| !s.trim().is_empty());
        }
        None
    }

    fn dword(&self, name: &str) -> Option<u32> {
        let name = wide(name);
        let mut v: u32 = 0;
        let mut len = 4u32;
        // SAFETY: `v` holds the 4 bytes a DWORD needs.
        let rc = unsafe {
            RegGetValueW(
                self.0,
                std::ptr::null(),
                name.as_ptr(),
                RRF_RT_REG_DWORD,
                std::ptr::null_mut(),
                (&mut v as *mut u32).cast(),
                &mut len,
            )
        };
        (rc == ERROR_SUCCESS).then_some(v)
    }

    fn subkeys(&self) -> Vec<String> {
        let mut out = Vec::new();
        for i in 0.. {
            let mut name = [0u16; 256];
            let mut len = name.len() as u32;
            // SAFETY: the key is open and `name` holds `len` UTF-16 units.
            let rc = unsafe {
                RegEnumKeyExW(
                    self.0,
                    i,
                    name.as_mut_ptr(),
                    &mut len,
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            if rc == ERROR_MORE_DATA {
                continue;
            }
            if rc != ERROR_SUCCESS {
                break;
            }
            out.push(String::from_utf16_lossy(&name[..len as usize]));
        }
        out
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: the key was opened by `Key::open` and is closed once.
        unsafe { RegCloseKey(self.0) };
    }
}

const VIEWS: [(Hive, HKEY, u32); 3] = [
    (Hive::CurrentUser, HKEY_CURRENT_USER, 0),
    (Hive::Machine64, HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY),
    (Hive::Machine32, HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY),
];

fn read_entry(root: &Key, hive: Hive, view: u32, name: &str) -> Option<UninstallEntry> {
    let k = Key::open(root.0, name, view).ok()?;
    Some(UninstallEntry {
        hive: Some(hive),
        key: name.to_string(),
        display_name: k.string("DisplayName"),
        publisher: k.string("Publisher"),
        install_location: k.string("InstallLocation"),
        uninstall_string: k.string("UninstallString"),
        display_icon: k.string("DisplayIcon"),
        system_component: k.dword("SystemComponent") == Some(1),
        estimated_size_kb: k.dword("EstimatedSize").map(u64::from),
    })
}

/// Every entry in Windows' list of installed programs (per-user, then 64-bit and 32-bit
/// machine-wide). Takes a few tens of milliseconds; call it off the main thread.
pub fn uninstall_entries() -> Vec<UninstallEntry> {
    let mut out = Vec::new();
    for (hive, root, view) in VIEWS {
        let Ok(k) = Key::open(root, UNINSTALL, view) else {
            continue;
        };
        for name in k.subkeys() {
            if let Some(e) = read_entry(&k, hive, view, &name) {
                out.push(e);
            }
        }
    }
    out
}

/// Just the entries with this key name; cheap enough to poll while an uninstall runs.
pub fn uninstall_entry(key_name: &str) -> Vec<UninstallEntry> {
    VIEWS
        .iter()
        .filter_map(|&(hive, root, view)| {
            let k = Key::open(root, UNINSTALL, view).ok()?;
            read_entry(&k, hive, view, key_name)
        })
        .collect()
}

/// A registered link handler.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkHandler {
    pub scheme: String,
    /// The handler's open command, as registered.
    pub command: String,
    /// The program it starts, when the command names one by full path.
    pub program: Option<PathBuf>,
}

/// The handler registered for `scheme` (such as `steam`), if it is a URL protocol with
/// an open command.
pub fn link_handler(scheme: &str) -> Option<LinkHandler> {
    if scheme.is_empty()
        || !scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '+'))
    {
        return None;
    }
    let k = Key::open(HKEY_CLASSES_ROOT, scheme, 0).ok()?;
    // the marker value is usually empty, so only its presence is checked
    let name = wide("URL Protocol");
    let mut len = 0u32;
    // SAFETY: a size query for a value of any type.
    let rc = unsafe {
        RegGetValueW(
            k.0,
            std::ptr::null(),
            name.as_ptr(),
            0x0000_ffff,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut len,
        )
    };
    if rc != ERROR_SUCCESS && rc != ERROR_MORE_DATA {
        return None;
    }
    let cmd = Key::open(k.0, "shell\\open\\command", 0).ok()?.string("")?;
    let program = crate::entries::UninstallEntry {
        uninstall_string: Some(cmd.clone()),
        ..Default::default()
    }
    .uninstaller_key()
    .map(PathBuf::from);
    Some(LinkHandler {
        scheme: scheme.to_ascii_lowercase(),
        command: cmd,
        program,
    })
}

/// Whether a Store package family (`Name_PublisherId`) is installed for this user, from
/// the user's package repository (the list `Get-AppxPackage` reports). Matches any
/// version, so an updated game still counts. `None` when the list cannot be read.
pub fn package_installed(family: &str) -> Option<bool> {
    if family.is_empty() || family.contains(['\\', '/']) {
        return None;
    }
    let k = Key::open(HKEY_CURRENT_USER, PACKAGES, 0).ok()?;
    let names = k.subkeys();
    if names.is_empty() {
        return None;
    }
    Some(names.iter().any(|full| in_family(full, family)))
}

/// True when a full package name (`Name_Version_Arch_ResourceId_PublisherId`) belongs to
/// the family `Name_PublisherId`.
pub fn in_family(full: &str, family: &str) -> bool {
    let Some((name, publisher)) = family.rsplit_once('_') else {
        return false;
    };
    let full = full.to_ascii_lowercase();
    let (name, publisher) = (name.to_ascii_lowercase(), publisher.to_ascii_lowercase());
    let Some(rest) = full.strip_prefix(&format!("{name}_")) else {
        return false;
    };
    // version, architecture and resource id sit between the name and the publisher
    rest.ends_with(&format!("_{publisher}")) && rest.split('_').count() == 4
}

/// Connected drive letters, upper-case.
pub fn drives() -> Vec<char> {
    // SAFETY: no arguments; returns a bit mask.
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| char::from(b'A' + i))
        .collect()
}

/// Size and free space of a local fixed or removable drive.
pub fn disk_space(letter: char) -> Option<Disk> {
    let letter = letter.to_ascii_uppercase();
    if !letter.is_ascii_uppercase() {
        return None;
    }
    let root = wide(&format!("{letter}:\\"));
    // SAFETY: `root` is NUL-terminated.
    let kind = unsafe { GetDriveTypeW(root.as_ptr()) };
    // DRIVE_REMOVABLE = 2, DRIVE_FIXED = 3
    if kind != 2 && kind != 3 {
        return None;
    }
    let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
    // SAFETY: the outputs are valid u64s and `root` is NUL-terminated.
    let ok = unsafe { GetDiskFreeSpaceExW(root.as_ptr(), &mut avail, &mut total, &mut free) };
    (ok != 0).then_some(Disk {
        letter,
        total,
        free: avail,
    })
}

/// Size and free space of every connected local drive.
pub fn disks() -> Vec<Disk> {
    drives().into_iter().filter_map(disk_space).collect()
}

/// Windows' `System32` folder.
pub fn system_dir() -> PathBuf {
    std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .filter(|p| crate::paths::is_drive_path(p))
        .unwrap_or_else(|| PathBuf::from("C:\\Windows"))
        .join("System32")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_without_failing() {
        // these only read; on any Windows PC they return something sensible
        let _ = uninstall_entries();
        assert!(drives().contains(
            &system_dir()
                .to_string_lossy()
                .chars()
                .next()
                .unwrap()
                .to_ascii_uppercase()
        ));
        assert_ne!(
            package_installed("Not.A.Real.Package_0000000000000"),
            Some(true)
        );
        assert_eq!(link_handler("bad scheme"), None);
        assert!(uninstall_entry("No Such Entry For Launched Tests").is_empty());
    }

    #[test]
    fn package_names_match_their_family_in_any_version() {
        assert!(in_family(
            "Pub.Game_1.0.52.0_x64__abc123",
            "Pub.Game_abc123"
        ));
        assert!(in_family(
            "PUB.GAME_2.0.0.0_x64_ww_abc123",
            "Pub.Game_abc123"
        ));
        assert!(!in_family(
            "Pub.Game.Extra_1.0.0.0_x64__abc123",
            "Pub.Game_abc123"
        ));
        assert!(!in_family("Pub.Game_1.0.0.0_x64__other", "Pub.Game_abc123"));
        assert!(!in_family("Pub.Game_abc123", "Pub.Game_abc123"));
        assert!(!in_family("Pub.Game_1.0.0.0_x64__abc123", "nounderscore"));
    }
}
