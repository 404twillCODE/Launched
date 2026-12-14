//! Native message boxes, opening a web page and reading the registry. No window, WebView2
//! or Tauri is needed, so these work before the app starts.

#[cfg(windows)]
mod imp {
    use windows_sys::Win32::System::Registry::{
        RegGetValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ,
        RRF_SUBKEY_WOW6432KEY, RRF_SUBKEY_WOW6464KEY,
    };
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MessageBoxW, IDOK, MB_ICONERROR, MB_ICONWARNING, MB_OK, MB_OKCANCEL, MB_SETFOREGROUND,
        SW_SHOWNORMAL,
    };

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub fn error_box(title: &str, text: &str) {
        let (t, m) = (wide(title), wide(text));
        // SAFETY: both strings are NUL-terminated and outlive the call.
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                m.as_ptr(),
                t.as_ptr(),
                MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
            );
        }
    }

    pub fn ok_cancel_box(title: &str, text: &str) -> bool {
        let (t, m) = (wide(title), wide(text));
        // SAFETY: both strings are NUL-terminated and outlive the call.
        let answer = unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                m.as_ptr(),
                t.as_ptr(),
                MB_OKCANCEL | MB_ICONWARNING | MB_SETFOREGROUND,
            )
        };
        answer == IDOK
    }

    pub fn open_url(url: &str) {
        let (verb, url) = (wide("open"), wide(url));
        // SAFETY: NUL-terminated strings that outlive the call; null for the rest.
        unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                url.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            );
        }
    }

    fn read_sz(root: HKEY, key: &str, name: &str, view: u32) -> Option<String> {
        let (key, name) = (wide(key), wide(name));
        let mut buffer = [0u16; 256];
        let mut size = std::mem::size_of_val(&buffer) as u32;
        // SAFETY: the buffer and its size in bytes are passed together; strings are NUL-terminated.
        let status = unsafe {
            RegGetValueW(
                root,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ | view,
                std::ptr::null_mut(),
                buffer.as_mut_ptr().cast(),
                &mut size,
            )
        };
        if status != 0 {
            return None;
        }
        let len = (size as usize / 2).min(buffer.len());
        let text = String::from_utf16_lossy(&buffer[..len]);
        Some(text.trim_end_matches('\0').to_string())
    }

    /// `pv` of the WebView2 client key: per-machine (32-bit view, where the runtime
    /// registers on 64-bit Windows, also read by its literal `WOW6432Node` path, then the
    /// 64-bit view) and per-user. `key` starts with `SOFTWARE\`.
    pub fn webview2_registry_versions(key: &str) -> Vec<String> {
        let literal = key.replacen(r"SOFTWARE\", r"SOFTWARE\WOW6432Node\", 1);
        [
            (HKEY_LOCAL_MACHINE, key, RRF_SUBKEY_WOW6432KEY),
            (HKEY_LOCAL_MACHINE, literal.as_str(), 0),
            (HKEY_LOCAL_MACHINE, key, RRF_SUBKEY_WOW6464KEY),
            (HKEY_CURRENT_USER, key, 0),
        ]
        .into_iter()
        .filter_map(|(root, key, view)| read_sz(root, key, "pv", view))
        .collect()
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn error_box(title: &str, text: &str) {
        eprintln!("{title}: {text}");
    }
    pub fn ok_cancel_box(title: &str, text: &str) -> bool {
        eprintln!("{title}: {text}");
        false
    }
    pub fn open_url(_url: &str) {}
    pub fn webview2_registry_versions(_key: &str) -> Vec<String> {
        Vec::new()
    }
}

pub(crate) use imp::*;
