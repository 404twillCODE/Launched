//! Pulls the icon out of a program file so games with no artwork still get a recognisable tile.
//! Read-only: it asks Windows for the icon resource and never runs the program.

use std::path::Path;

/// The largest icon in `exe` as `(width, height, RGBA pixels)`.
pub fn exe_icon_rgba(exe: &Path) -> Option<(u32, u32, Vec<u8>)> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Graphics::Gdi::{
        DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DestroyIcon, GetIconInfo, PrivateExtractIconsW, HICON, ICONINFO,
    };

    let wide: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
    for size in [256i32, 128, 64, 48, 32] {
        let mut hicon: HICON = std::ptr::null_mut();
        let mut id = 0u32;
        // SAFETY: `wide` is NUL-terminated and outlives the call; one icon slot is provided.
        let n = unsafe {
            PrivateExtractIconsW(wide.as_ptr(), 0, size, size, &mut hicon, &mut id, 1, 0)
        };
        if n == 0 || n == u32::MAX || hicon.is_null() {
            continue;
        }
        // SAFETY: `hicon` is a valid icon handle owned by us until DestroyIcon below.
        let out = unsafe {
            let mut info: ICONINFO = std::mem::zeroed();
            let mut result = None;
            if GetIconInfo(hicon, &mut info) != 0 && !info.hbmColor.is_null() {
                let mut bm: BITMAP = std::mem::zeroed();
                GetObjectW(
                    info.hbmColor,
                    std::mem::size_of::<BITMAP>() as i32,
                    &mut bm as *mut _ as *mut _,
                );
                let (w, h) = (bm.bmWidth, bm.bmHeight);
                if w > 0 && h > 0 {
                    let read = |bitmap| -> Option<Vec<u8>> {
                        let mut bmi: BITMAPINFO = std::mem::zeroed();
                        bmi.bmiHeader = BITMAPINFOHEADER {
                            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                            biWidth: w,
                            biHeight: -h, // top-down
                            biPlanes: 1,
                            biBitCount: 32,
                            biCompression: BI_RGB,
                            ..std::mem::zeroed()
                        };
                        let mut buf = vec![0u8; (w * h * 4) as usize];
                        let dc = GetDC(std::ptr::null_mut());
                        let rows = GetDIBits(
                            dc,
                            bitmap,
                            0,
                            h as u32,
                            buf.as_mut_ptr() as *mut _,
                            &mut bmi,
                            DIB_RGB_COLORS,
                        );
                        ReleaseDC(std::ptr::null_mut(), dc);
                        (rows != 0).then_some(buf)
                    };
                    if let Some(mut px) = read(info.hbmColor) {
                        // BGRA -> RGBA
                        for p in px.chunks_exact_mut(4) {
                            p.swap(0, 2);
                        }
                        if px.chunks_exact(4).all(|p| p[3] == 0) {
                            // old-style icon without an alpha channel: use the AND mask
                            match (!info.hbmMask.is_null())
                                .then(|| read(info.hbmMask))
                                .flatten()
                            {
                                Some(mask) => {
                                    for (p, m) in px.chunks_exact_mut(4).zip(mask.chunks_exact(4)) {
                                        p[3] = if m[0] == 0 { 255 } else { 0 };
                                    }
                                }
                                None => px.chunks_exact_mut(4).for_each(|p| p[3] = 255),
                            }
                        }
                        result = Some((w as u32, h as u32, px));
                    }
                }
                DeleteObject(info.hbmColor);
                if !info.hbmMask.is_null() {
                    DeleteObject(info.hbmMask);
                }
            }
            DestroyIcon(hicon);
            result
        };
        if out.is_some() {
            return out;
        }
    }
    None
}

/// The icon as PNG bytes, or `None` when the program has no usable icon.
pub fn exe_icon_png(exe: &Path) -> Option<Vec<u8>> {
    let (w, h, px) = exe_icon_rgba(exe)?;
    // a fully transparent result is useless
    if px.chunks_exact(4).all(|p| p[3] == 0) {
        return None;
    }
    let img = image::RgbaImage::from_raw(w, h, px)?;
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_an_icon_from_a_system_program() {
        let exe = Path::new(r"C:\Windows\System32\notepad.exe");
        if !exe.exists() {
            return;
        }
        let png = exe_icon_png(exe).expect("notepad has an icon");
        assert!(png.starts_with(&[0x89, b'P', b'N', b'G']));
    }

    #[test]
    fn missing_file_gives_none() {
        assert!(exe_icon_png(Path::new(r"C:\no\such\program.exe")).is_none());
    }
}
