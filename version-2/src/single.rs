//! One Launched window per data folder: starting it again brings the open window forward.

use std::path::Path;

/// Holds the claim for as long as it is alive.
pub struct Instance {
    #[cfg(windows)]
    handle: windows_sys::Win32::Foundation::HANDLE,
}

impl Drop for Instance {
    fn drop(&mut self) {
        #[cfg(windows)]
        // SAFETY: the handle came from CreateMutexW and is closed exactly once.
        unsafe {
            windows_sys::Win32::Foundation::CloseHandle(self.handle);
        }
    }
}

/// The name of the claim for a data folder. Two copies using different folders (for
/// example a test copy) may run side by side; two using the same folder may not.
pub fn claim_name(root: &Path) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    root.to_string_lossy().to_lowercase().hash(&mut h);
    format!("Local\\Launched2-{:016x}", h.finish())
}

/// Claims the data folder, or returns `None` if another Launched already has it.
#[cfg(windows)]
pub fn claim(root: &Path) -> Option<Instance> {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    let name: Vec<u16> = claim_name(root).encode_utf16().chain(Some(0)).collect();
    // SAFETY: a NUL-terminated name and default security; the handle is owned by Instance.
    let handle = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    // SAFETY: reads this thread's last error right after the call above.
    let existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    if handle.is_null() {
        // could not tell; better to open than to refuse
        return Some(Instance { handle });
    }
    let instance = Instance { handle };
    if existed {
        return None;
    }
    Some(instance)
}

#[cfg(not(windows))]
pub fn claim(_root: &Path) -> Option<Instance> {
    Some(Instance {})
}

fn show_name(root: &Path) -> Vec<u16> {
    claim_name(root)
        .replace("Launched2-", "Launched2-show-")
        .encode_utf16()
        .chain(Some(0))
        .collect()
}

/// Asks the Launched that has this data folder to show its window, also when it is hidden
/// in the tray. Returns whether it was reached.
#[cfg(windows)]
pub fn signal(root: &Path) -> bool {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenEventW, SetEvent, EVENT_MODIFY_STATE};
    use windows_sys::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};
    let name = show_name(root);
    // SAFETY: a NUL-terminated name; the handle is closed below.
    unsafe {
        let ev = OpenEventW(EVENT_MODIFY_STATE, 0, name.as_ptr());
        if ev.is_null() {
            return false;
        }
        // this copy was just started by the user, so it may hand the foreground on
        AllowSetForegroundWindow(ASFW_ANY);
        let ok = SetEvent(ev) != 0;
        CloseHandle(ev);
        ok
    }
}

/// Calls `show` whenever another start of Launched asks for the window.
#[cfg(windows)]
pub fn listen(root: &Path, show: impl Fn() + Send + 'static) {
    use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject, INFINITE};
    let name = show_name(root);
    // SAFETY: default security, auto-reset, not signalled, NUL-terminated name. The handle
    // lives as long as the process.
    let ev = unsafe { CreateEventW(std::ptr::null(), 0, 0, name.as_ptr()) };
    if ev.is_null() {
        return;
    }
    let ev = ev as usize;
    std::thread::spawn(move || loop {
        // SAFETY: the event handle is never closed.
        let r = unsafe { WaitForSingleObject(ev as _, INFINITE) };
        if r != 0 {
            return;
        }
        show();
    });
}

#[cfg(not(windows))]
pub fn signal(_root: &Path) -> bool {
    false
}

#[cfg(not(windows))]
pub fn listen(_root: &Path, _show: impl Fn() + Send + 'static) {}

/// Restores and focuses the window of the Launched that is already running: a visible
/// top-level window titled "Launched" whose process is this same program.
#[cfg(windows)]
pub fn bring_forward() {
    use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible,
        SetForegroundWindow, ShowWindow, SW_RESTORE,
    };

    struct Search {
        exe: String,
        me: u32,
        found: HWND,
    }

    fn image_of(pid: u32) -> Option<String> {
        // SAFETY: a query-only handle, closed below; the buffer length is passed in.
        unsafe {
            let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if p.is_null() {
                return None;
            }
            let mut buf = [0u16; 1024];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len);
            CloseHandle(p);
            (ok != 0).then(|| String::from_utf16_lossy(&buf[..len as usize]).to_lowercase())
        }
    }

    unsafe extern "system" fn each(hwnd: HWND, data: LPARAM) -> i32 {
        // SAFETY: `data` is the &mut Search passed to EnumWindows below, alive for the call.
        let search = unsafe { &mut *(data as *mut Search) };
        // SAFETY: hwnd comes from EnumWindows; the buffers are sized as passed.
        unsafe {
            if IsWindowVisible(hwnd) == 0 && IsIconic(hwnd) == 0 {
                return 1;
            }
            let mut title = [0u16; 64];
            let n = GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32);
            if String::from_utf16_lossy(&title[..n.max(0) as usize]) != "Launched" {
                return 1;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(hwnd, &mut pid);
            if pid != search.me && image_of(pid).as_deref() == Some(search.exe.as_str()) {
                search.found = hwnd;
                return 0;
            }
        }
        1
    }

    let Some(exe) = std::env::current_exe()
        .ok()
        .map(|p| p.to_string_lossy().to_lowercase())
    else {
        return;
    };
    let mut search = Search {
        exe,
        me: std::process::id(),
        found: std::ptr::null_mut(),
    };
    // SAFETY: the callback only uses `search` for the duration of EnumWindows.
    unsafe {
        EnumWindows(Some(each), &mut search as *mut Search as LPARAM);
        if !search.found.is_null() {
            if IsIconic(search.found) != 0 {
                ShowWindow(search.found, SW_RESTORE);
            }
            SetForegroundWindow(search.found);
        }
    }
}

#[cfg(not(windows))]
pub fn bring_forward() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_claim_per_data_folder() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let first = claim(a.path()).expect("first claim");
        assert!(claim(a.path()).is_none(), "second claim on the same folder");
        let other = claim(b.path()).expect("a different folder is separate");
        drop(first);
        assert!(claim(a.path()).is_some(), "free again once released");
        drop(other);
        assert_eq!(
            claim_name(Path::new("C:\\Data")),
            claim_name(Path::new("c:\\data"))
        );
    }
}
