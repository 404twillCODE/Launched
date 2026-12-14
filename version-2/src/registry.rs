//! Read-only lookups in the Windows registry.

use std::path::PathBuf;
use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY, RRF_RT_REG_SZ,
};

const UNINSTALL: &str = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall";

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

fn string_value(key: HKEY, sub: &[u16], name: &str) -> Option<String> {
    let name = wide(name);
    let mut buf = vec![0u16; 1024];
    let mut len = (buf.len() * 2) as u32;
    // SAFETY: `key` is an open key, the names are NUL-terminated and `buf` holds `len` bytes.
    let rc = unsafe {
        RegGetValueW(
            key,
            sub.as_ptr(),
            name.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut len,
        )
    };
    if rc != ERROR_SUCCESS {
        return None;
    }
    let chars = (len as usize / 2).min(buf.len());
    let s = String::from_utf16_lossy(&buf[..chars]);
    Some(s.trim_end_matches('\0').to_string())
}

/// Install folders of programs whose display name starts with `name_prefix`
/// (compared case-insensitively), from Windows' list of installed programs.
pub fn installed_locations(name_prefix: &str) -> Vec<PathBuf> {
    let prefix = name_prefix.to_ascii_lowercase();
    let mut out = Vec::new();
    for (hive, view) in [
        (HKEY_CURRENT_USER, 0),
        (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY),
        (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY),
    ] {
        let mut root: HKEY = std::ptr::null_mut();
        let path = wide(UNINSTALL);
        // SAFETY: opening a predefined hive with a NUL-terminated path; closed below.
        if unsafe { RegOpenKeyExW(hive, path.as_ptr(), 0, KEY_READ | view, &mut root) }
            != ERROR_SUCCESS
        {
            continue;
        }
        for i in 0.. {
            let mut name = [0u16; 256];
            let mut len = name.len() as u32;
            // SAFETY: `root` is open and `name` holds `len` UTF-16 units.
            let rc = unsafe {
                RegEnumKeyExW(
                    root,
                    i,
                    name.as_mut_ptr(),
                    &mut len,
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            if rc != ERROR_SUCCESS {
                break;
            }
            let mut sub = name[..len as usize].to_vec();
            sub.push(0);
            let shown = string_value(root, &sub, "DisplayName").unwrap_or_default();
            if !shown.to_ascii_lowercase().starts_with(&prefix) {
                continue;
            }
            if let Some(dir) = string_value(root, &sub, "InstallLocation") {
                let dir = dir.trim().trim_matches('"');
                if !dir.is_empty() {
                    out.push(PathBuf::from(dir));
                }
            }
        }
        // SAFETY: `root` was opened above.
        unsafe { RegCloseKey(root) };
    }
    out
}
