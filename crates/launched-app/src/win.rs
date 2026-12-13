//! Minimal Win32 helpers for hiding/showing the main window (needed for the tray, because a
//! hidden window receives no redraws and so cannot service its own "show" request).

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub const TITLE: &str = "Launched";

fn find() -> HWND {
    let t = wide(TITLE);
    unsafe { FindWindowW(std::ptr::null(), t.as_ptr()) }
}

pub fn hide_window() {
    let h = find();
    if !h.is_null() {
        unsafe { ShowWindow(h, SW_HIDE) };
    }
}

pub fn show_window() {
    let h = find();
    if !h.is_null() {
        unsafe {
            ShowWindow(h, SW_SHOW);
            ShowWindow(h, SW_RESTORE);
            SetForegroundWindow(h);
        }
    }
}

/// The highest refresh rate among all connected monitors, in Hz (60 when none can be read).
pub fn refresh_rate_hz() -> u32 {
    use windows_sys::Win32::Foundation::{LPARAM, RECT};
    use windows_sys::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, EnumDisplaySettingsW, GetMonitorInfoW, DEVMODEW,
        ENUM_CURRENT_SETTINGS, HDC, HMONITOR, MONITORINFOEXW,
    };
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, best: LPARAM) -> i32 {
        // SAFETY: `best` points at the u32 owned by the caller for the duration of the call.
        unsafe {
            let mut mi: MONITORINFOEXW = std::mem::zeroed();
            mi.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
            if GetMonitorInfoW(m, &mut mi as *mut _ as *mut _) != 0 {
                let mut dm: DEVMODEW = std::mem::zeroed();
                dm.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
                if EnumDisplaySettingsW(mi.szDevice.as_ptr(), ENUM_CURRENT_SETTINGS, &mut dm) != 0 {
                    let best = &mut *(best as *mut u32);
                    *best = (*best).max(dm.dmDisplayFrequency);
                }
            }
        }
        1
    }
    let mut best = 0u32;
    // SAFETY: the callback only runs during this call.
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(each),
            &mut best as *mut u32 as LPARAM,
        );
    }
    if best > 1 {
        best
    } else {
        60
    }
}
