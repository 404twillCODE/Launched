//! Read-only access to the registry and process list. Nothing here writes.

#[derive(Debug, Clone, Copy)]
pub(crate) enum Hive {
    CurrentUser,
    LocalMachine,
}

#[cfg(windows)]
mod imp {
    use super::Hive;
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, STILL_ACTIVE};
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegGetValueW, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE,
        KEY_READ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
    };
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn hkey(h: Hive) -> HKEY {
        match h {
            Hive::CurrentUser => HKEY_CURRENT_USER,
            Hive::LocalMachine => HKEY_LOCAL_MACHINE,
        }
    }

    pub(crate) fn reg_string(hive: Hive, key: &str, value: &str) -> Option<String> {
        let key_w = wide(key);
        let value_w = wide(value);
        let mut len: u32 = 0;
        // SAFETY: valid NUL-terminated strings; a null buffer asks for the size.
        let rc = unsafe {
            RegGetValueW(
                hkey(hive),
                key_w.as_ptr(),
                value_w.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut len,
            )
        };
        if rc != ERROR_SUCCESS || len < 2 {
            return None;
        }
        let mut buf = vec![0u16; (len as usize).div_ceil(2)];
        let mut len2 = (buf.len() * 2) as u32;
        // SAFETY: buf is len2 bytes long.
        let rc = unsafe {
            RegGetValueW(
                hkey(hive),
                key_w.as_ptr(),
                value_w.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut len2,
            )
        };
        if rc != ERROR_SUCCESS {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = String::from_utf16_lossy(&buf[..end]);
        if s.trim().is_empty() {
            None
        } else {
            Some(s)
        }
    }

    pub(crate) fn reg_dword(hive: Hive, key: &str, value: &str) -> Option<u32> {
        let key_w = wide(key);
        let value_w = wide(value);
        let mut out: u32 = 0;
        let mut len: u32 = 4;
        // SAFETY: out is 4 bytes, as declared in len.
        let rc = unsafe {
            RegGetValueW(
                hkey(hive),
                key_w.as_ptr(),
                value_w.as_ptr(),
                RRF_RT_REG_DWORD,
                std::ptr::null_mut(),
                (&mut out as *mut u32).cast(),
                &mut len,
            )
        };
        (rc == ERROR_SUCCESS).then_some(out)
    }

    pub(crate) fn reg_key_exists(hive: Hive, key: &str) -> bool {
        let key_w = wide(key);
        let mut h: HKEY = std::ptr::null_mut();
        // SAFETY: valid key path; read access only; handle is closed below.
        let rc = unsafe { RegOpenKeyExW(hkey(hive), key_w.as_ptr(), 0, KEY_READ, &mut h) };
        if rc != ERROR_SUCCESS {
            return false;
        }
        // SAFETY: h was opened above.
        unsafe { RegCloseKey(h) };
        true
    }

    pub(crate) fn process_alive(pid: u32) -> Option<bool> {
        if pid == 0 {
            return Some(false);
        }
        // SAFETY: query-only access; the handle is closed before returning.
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                // No such process (or no access, which for a launcher running
                // as this user is not expected). Treat as not running.
                return Some(false);
            }
            let mut code: u32 = 0;
            let ok = GetExitCodeProcess(h, &mut code);
            CloseHandle(h);
            if ok == 0 {
                return None;
            }
            Some(code == STILL_ACTIVE as u32)
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use super::Hive;
    pub(crate) fn reg_string(_: Hive, _: &str, _: &str) -> Option<String> {
        None
    }
    pub(crate) fn reg_dword(_: Hive, _: &str, _: &str) -> Option<u32> {
        None
    }
    pub(crate) fn reg_key_exists(_: Hive, _: &str) -> bool {
        false
    }
    pub(crate) fn process_alive(_: u32) -> Option<bool> {
        None
    }
}

pub(crate) use imp::{reg_dword, reg_key_exists, reg_string};

/// Whether the Steam client is running, from the process id it records in
/// `HKCU\Software\Valve\Steam\ActiveProcess\pid` (0 when it exits cleanly).
/// A stale id left by a crash is caught by checking the process is alive.
/// The process name is not compared, so a reused id could read as running.
pub(crate) fn steam_running() -> Option<bool> {
    let pid = reg_dword(
        Hive::CurrentUser,
        r"Software\Valve\Steam\ActiveProcess",
        "pid",
    )?;
    imp::process_alive(pid)
}
