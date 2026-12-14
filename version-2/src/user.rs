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
    pick_file(owner, "Add a game", &[("Programs (*.exe)", "*.exe")])
}

/// Asks for an emulator's program.
#[cfg(windows)]
pub fn pick_emulator(owner: isize) -> Option<std::path::PathBuf> {
    pick_file(owner, "Emulator program", &[("Programs (*.exe)", "*.exe")])
}

/// Asks the user to pick a picture (a game's cover, background or logo).
#[cfg(windows)]
pub fn pick_image(owner: isize, title: &str) -> Option<std::path::PathBuf> {
    pick_file(
        owner,
        title,
        &[(
            "Pictures (*.png, *.jpg, *.webp)",
            "*.png;*.jpg;*.jpeg;*.webp",
        )],
    )
}

/// Asks for a folder. Blocks until the dialog closes; `None` when the user cancelled.
#[cfg(windows)]
pub fn pick_folder(owner: isize, title: &str) -> Option<std::path::PathBuf> {
    use windows::core::{HSTRING, PWSTR};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{
        FileOpenDialog, IFileOpenDialog, FOS_DONTADDTORECENT, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS,
        SIGDN_FILESYSPATH,
    };
    let ask = || -> windows::core::Result<std::path::PathBuf> {
        // SAFETY: COM is initialised on this thread; the returned string is freed once read.
        unsafe {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            let options = dialog.GetOptions()?;
            dialog.SetOptions(
                options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_DONTADDTORECENT,
            )?;
            dialog.SetTitle(&HSTRING::from(title))?;
            dialog.Show(Some(HWND(owner as _)))?;
            let path: PWSTR = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let text = path.to_string();
            CoTaskMemFree(Some(path.0 as _));
            Ok(text?.into())
        }
    };
    // SAFETY: balanced below when it succeeded.
    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let chosen = ask().ok();
    if com.is_ok() {
        // SAFETY: matches the successful CoInitializeEx above.
        unsafe { CoUninitialize() };
    }
    chosen
}

/// A plain message box, for when there is no window (for example `--launch`).
#[cfg(windows)]
pub fn message(title: &str, text: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
    let title: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
    let text: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    // SAFETY: NUL-terminated strings that outlive the call; no owner window.
    unsafe {
        MessageBoxW(
            std::ptr::null_mut(),
            text.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONERROR,
        );
    }
}

/// Asks for a library export or backup file to read.
#[cfg(windows)]
pub fn pick_data(
    owner: isize,
    title: &str,
    label: &str,
    pattern: &str,
) -> Option<std::path::PathBuf> {
    pick_file(owner, title, &[(label, pattern)])
}

/// Windows' own Save dialog for a JSON file, starting with `name`. `None` when cancelled.
#[cfg(windows)]
pub fn save_json(owner: isize, title: &str, name: &str) -> Option<std::path::PathBuf> {
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetSaveFileNameW, OFN_DONTADDTORECENT, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT,
        OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };
    let filter: Vec<u16> = "Launched library (*.json)\0*.json\0\0"
        .encode_utf16()
        .collect();
    let title: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    let ext: Vec<u16> = "json\0".encode_utf16().collect();
    let mut file = vec![0u16; 4096];
    for (i, c) in name.encode_utf16().take(200).enumerate() {
        file[i] = c;
    }
    // SAFETY: an all-zero OPENFILENAMEW is a valid starting point; fields are set below.
    let mut ofn: OPENFILENAMEW = unsafe { std::mem::zeroed() };
    ofn.lStructSize = std::mem::size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = owner as _;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = file.as_mut_ptr();
    ofn.nMaxFile = file.len() as u32;
    ofn.lpstrTitle = title.as_ptr();
    ofn.lpstrDefExt = ext.as_ptr();
    ofn.Flags = OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR | OFN_DONTADDTORECENT;
    // SAFETY: every pointer in `ofn` refers to a live buffer owned by this function.
    if unsafe { GetSaveFileNameW(&mut ofn) } == 0 {
        return None;
    }
    let end = file.iter().position(|&c| c == 0).unwrap_or(file.len());
    Some(std::path::PathBuf::from(String::from_utf16_lossy(
        &file[..end],
    )))
}

/// Windows' own Open dialog. Blocks until it closes; `None` when the user cancelled.
#[cfg(windows)]
fn pick_file(owner: isize, title: &str, types: &[(&str, &str)]) -> Option<std::path::PathBuf> {
    use windows_sys::Win32::UI::Controls::Dialogs::{
        GetOpenFileNameW, OFN_DONTADDTORECENT, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR,
        OFN_PATHMUSTEXIST, OPENFILENAMEW,
    };
    let mut filter = String::new();
    for (label, pattern) in types {
        filter.push_str(&format!("{label}\0{pattern}\0"));
    }
    filter.push('\0');
    let filter: Vec<u16> = filter.encode_utf16().collect();
    let title: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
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
