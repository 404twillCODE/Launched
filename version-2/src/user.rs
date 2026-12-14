//! The name used in the Home greeting.

/// The chosen name if there is one, otherwise the first name of the Windows account.
pub fn greeting_name(chosen: Option<&str>) -> String {
    if let Some(name) = chosen.map(str::trim).filter(|n| !n.is_empty()) {
        return name.to_string();
    }
    windows_display_name()
        .or_else(|| std::env::var("USERNAME").ok())
        .as_deref()
        .and_then(first_name)
        .unwrap_or_else(|| "Player".to_string())
}

/// "Ada Lovelace" → "Ada"; "DOMAIN\ada" → "ada".
fn first_name(full: &str) -> Option<String> {
    let full = full.rsplit('\\').next().unwrap_or(full).trim();
    full.split_whitespace().next().map(str::to_string)
}

#[cfg(windows)]
fn windows_display_name() -> Option<String> {
    use windows_sys::Win32::Security::Authentication::Identity::{GetUserNameExW, NameDisplay};
    let mut buf = [0u16; 256];
    let mut len = buf.len() as u32;
    // SAFETY: the buffer and its length describe valid writable memory.
    let ok = unsafe { GetUserNameExW(NameDisplay, buf.as_mut_ptr(), &mut len) };
    if !ok || len == 0 {
        return None;
    }
    let name = String::from_utf16_lossy(&buf[..(len as usize).min(buf.len())]);
    Some(name).filter(|n| !n.trim().is_empty())
}

#[cfg(not(windows))]
fn windows_display_name() -> Option<String> {
    None
}

/// Windows' region setting as a locale name, such as `en-GB`.
#[cfg(windows)]
pub fn locale() -> Option<String> {
    use windows_sys::Win32::Globalization::GetUserDefaultLocaleName;
    let mut buf = [0u16; 85];
    // SAFETY: the buffer and its length describe valid writable memory.
    let n = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
    (n > 1).then(|| String::from_utf16_lossy(&buf[..n as usize - 1]))
}

#[cfg(not(windows))]
pub fn locale() -> Option<String> {
    None
}

/// Asks the user to pick a program (Add game). Blocks until the dialog closes.
#[cfg(windows)]
pub fn pick_program(owner: isize) -> Option<std::path::PathBuf> {
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_DONTADDTORECENT, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR,
        OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };
    let filter: Vec<u16> = "Programs (*.exe)\0*.exe\0\0".encode_utf16().collect();
    let title: Vec<u16> = "Add a game\0".encode_utf16().collect();
    let mut file = vec![0u16; 4096];
    // SAFETY: an all-zero OPENFILENAMEW is a valid starting point; fields are set below.
    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = owner as _;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = file.as_mut_ptr();
    ofn.nMaxFile = file.len() as u32;
    ofn.lpstrTitle = title.as_ptr();
    ofn.Flags = OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_DONTADDTORECENT;
    // SAFETY: every pointer in `ofn` refers to a live buffer owned by this function.
    if unsafe { GetOpenFileNameW(&mut ofn) } == 0 {
        return None;
    }
    let end = file.iter().position(|&c| c == 0).unwrap_or(file.len());
    Some(std::path::PathBuf::from(String::from_utf16_lossy(
        &file[..end],
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chosen_name_wins_and_full_names_shorten() {
        assert_eq!(greeting_name(Some("  Sam ")), "Sam");
        assert_eq!(first_name("Ada Lovelace").as_deref(), Some("Ada"));
        assert_eq!(first_name("WORK\\ada").as_deref(), Some("ada"));
        assert_eq!(first_name("   "), None);
        assert!(!greeting_name(None).is_empty());
    }
}
