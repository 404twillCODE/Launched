//! The icon inside a program file, as PNG bytes. Windows only; elsewhere there is none.
//! The program is never run: Windows reads the icon resource from the file.

use std::path::Path;

/// The largest icon in `exe` as PNG, or `None`.
pub fn program_icon_png(exe: &Path) -> Option<Vec<u8>> {
    if !exe.is_file() {
        return None;
    }
    let (w, h, rgba) = imp::largest_icon(exe)?;
    if rgba.chunks_exact(4).all(|p| p[3] == 0) {
        return None;
    }
    let img = image::RgbaImage::from_raw(w, h, rgba)?;
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

/// The company written into `exe`'s version details, if any.
pub fn company_name(exe: &Path) -> Option<String> {
    if !exe.is_file() {
        return None;
    }
    let name = imp::company(exe)?;
    let name = name.trim();
    (!name.is_empty() && name.len() <= 100).then(|| name.to_string())
}

#[cfg(not(windows))]
mod imp {
    pub fn company(_: &std::path::Path) -> Option<String> {
        None
    }

    pub fn largest_icon(_: &std::path::Path) -> Option<(u32, u32, Vec<u8>)> {
        None
    }
}

#[cfg(windows)]
mod imp {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows_sys::Win32::Graphics::Gdi::{
        DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DestroyIcon, GetIconInfo, PrivateExtractIconsW, HICON, ICONINFO,
    };

    /// Owns an icon handle and its two bitmaps, releasing them on drop.
    struct Icon {
        icon: HICON,
        info: ICONINFO,
    }

    impl Drop for Icon {
        fn drop(&mut self) {
            // SAFETY: the handles were returned by GetIconInfo/PrivateExtractIconsW and
            // are released exactly once here.
            unsafe {
                if !self.info.hbmColor.is_null() {
                    DeleteObject(self.info.hbmColor);
                }
                if !self.info.hbmMask.is_null() {
                    DeleteObject(self.info.hbmMask);
                }
                DestroyIcon(self.icon);
            }
        }
    }

    /// Top-down 32-bit pixels of a bitmap (BGRA order).
    unsafe fn pixels(bitmap: HBITMAP, w: i32, h: i32) -> Option<Vec<u8>> {
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..std::mem::zeroed()
        };
        let mut buf = vec![0u8; (w as usize) * (h as usize) * 4];
        let dc = GetDC(std::ptr::null_mut());
        let lines = GetDIBits(
            dc,
            bitmap,
            0,
            h as u32,
            buf.as_mut_ptr().cast(),
            &mut info,
            DIB_RGB_COLORS,
        );
        ReleaseDC(std::ptr::null_mut(), dc);
        (lines > 0).then_some(buf)
    }

    fn extract(wide: &[u16], size: i32) -> Option<Icon> {
        let mut icon: HICON = std::ptr::null_mut();
        let mut id = 0u32;
        // SAFETY: `wide` is NUL-terminated; space for exactly one icon is passed.
        let n =
            unsafe { PrivateExtractIconsW(wide.as_ptr(), 0, size, size, &mut icon, &mut id, 1, 0) };
        if n == 0 || n == u32::MAX || icon.is_null() {
            return None;
        }
        // SAFETY: `icon` is a valid handle; `info` is plain data filled by the call.
        let mut info: ICONINFO = unsafe { std::mem::zeroed() };
        let ok = unsafe { GetIconInfo(icon, &mut info) } != 0;
        let owned = Icon { icon, info };
        (ok && !owned.info.hbmColor.is_null()).then_some(owned)
    }

    pub fn company(exe: &Path) -> Option<String> {
        let wide: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
        // SAFETY: `wide` is NUL-terminated and the handle argument may be null.
        let size = unsafe { GetFileVersionInfoSizeW(wide.as_ptr(), std::ptr::null_mut()) };
        if size == 0 || size > 1 << 20 {
            return None;
        }
        let mut block = vec![0u8; size as usize];
        // SAFETY: `block` holds `size` bytes, as asked for above.
        if unsafe { GetFileVersionInfoW(wide.as_ptr(), 0, size, block.as_mut_ptr().cast()) } == 0 {
            return None;
        }
        let query = |path: &str| {
            let path: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
            let mut at = std::ptr::null_mut();
            let mut len = 0u32;
            // SAFETY: `path` is NUL-terminated; on success `at` points into `block`.
            let ok =
                unsafe { VerQueryValueW(block.as_ptr().cast(), path.as_ptr(), &mut at, &mut len) };
            (ok != 0 && !at.is_null() && len > 0).then_some((at as *const u16, len as usize))
        };
        // the first language the file lists: two words, language then code page
        let (lang, bytes) = query("\\VarFileInfo\\Translation")?;
        if bytes < 4 {
            return None;
        }
        // SAFETY: at least four bytes, checked above.
        let (l, c) = unsafe { (*lang, *lang.add(1)) };
        let (text, chars) = query(&format!("\\StringFileInfo\\{l:04x}{c:04x}\\CompanyName"))?;
        // a damaged file must not send the read outside the block
        let start = (text as usize).checked_sub(block.as_ptr() as usize)?;
        if start.checked_add(chars.checked_mul(2)?)? > block.len() {
            return None;
        }
        // SAFETY: for a string value the length is in characters; checked above.
        let text = unsafe { std::slice::from_raw_parts(text, chars) };
        Some(
            String::from_utf16_lossy(text)
                .trim_end_matches('\0')
                .to_string(),
        )
    }

    pub fn largest_icon(exe: &Path) -> Option<(u32, u32, Vec<u8>)> {
        let wide: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
        for size in [256, 128, 64, 48, 32] {
            let Some(icon) = extract(&wide, size) else {
                continue;
            };
            // SAFETY: the bitmaps belong to `icon`, which outlives these calls.
            let result = unsafe {
                let mut bm: BITMAP = std::mem::zeroed();
                let got = GetObjectW(
                    icon.info.hbmColor,
                    std::mem::size_of::<BITMAP>() as i32,
                    (&mut bm as *mut BITMAP).cast(),
                );
                let (w, h) = (bm.bmWidth, bm.bmHeight);
                if got == 0 || w <= 0 || h <= 0 || w > 1024 || h > 1024 {
                    None
                } else {
                    pixels(icon.info.hbmColor, w, h).map(|mut px| {
                        for p in px.chunks_exact_mut(4) {
                            p.swap(0, 2);
                        }
                        // Icons without an alpha channel carry transparency in the mask.
                        if px.chunks_exact(4).all(|p| p[3] == 0) {
                            let mask = (!icon.info.hbmMask.is_null())
                                .then(|| pixels(icon.info.hbmMask, w, h))
                                .flatten();
                            match mask {
                                Some(m) => {
                                    for (p, m) in px.chunks_exact_mut(4).zip(m.chunks_exact(4)) {
                                        p[3] = if m[0] == 0 { 255 } else { 0 };
                                    }
                                }
                                None => px.chunks_exact_mut(4).for_each(|p| p[3] = 255),
                            }
                        }
                        (w as u32, h as u32, px)
                    })
                }
            };
            if result.is_some() {
                return result;
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_system_program_has_an_icon() {
        let exe = Path::new(r"C:\Windows\System32\notepad.exe");
        if !cfg!(windows) || !exe.exists() {
            return;
        }
        let png = program_icon_png(exe).expect("icon");
        assert!(png.starts_with(b"\x89PNG"));
    }

    #[test]
    fn a_system_program_names_its_maker() {
        let exe = Path::new(r"C:\Windows\System32\notepad.exe");
        if !cfg!(windows) || !exe.exists() {
            return;
        }
        assert_eq!(company_name(exe).as_deref(), Some("Microsoft Corporation"));
    }

    #[test]
    fn a_missing_program_has_none() {
        assert!(program_icon_png(Path::new(r"C:\no\such\program.exe")).is_none());
    }
}
