//! Checks image bytes before they are kept: a real JPEG, PNG or WebP, complete, of a
//! sensible size and shape for its slot. Only the header is decoded, so a large image
//! costs no more memory than its file.

use crate::model::Slot;
use std::io::Cursor;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImageInfo {
    pub ext: &'static str,
    pub width: u32,
    pub height: u32,
}

/// Largest width or height accepted.
const MAX_SIDE: u32 = 16384;

/// The format and size of a complete JPEG, PNG or WebP file, or `None`.
pub fn inspect(bytes: &[u8]) -> Option<ImageInfo> {
    let format = image::guess_format(bytes).ok()?;
    let ext = match format {
        image::ImageFormat::Jpeg => "jpg",
        image::ImageFormat::Png => "png",
        image::ImageFormat::WebP => "webp",
        _ => return None,
    };
    if !complete(ext, bytes) {
        return None;
    }
    let (width, height) = image::ImageReader::with_format(Cursor::new(bytes), format)
        .into_dimensions()
        .ok()?;
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
        return None;
    }
    Some(ImageInfo { ext, width, height })
}

/// Catches files cut short by a dropped connection or a full disk.
fn complete(ext: &str, b: &[u8]) -> bool {
    match ext {
        // End-of-image marker, allowing a little padding after it.
        "jpg" => {
            let tail = &b[b.len().saturating_sub(64)..];
            tail.windows(2).any(|w| w == [0xFF, 0xD9])
        }
        "png" => b.len() >= 12 && &b[b.len() - 8..b.len() - 4] == b"IEND",
        "webp" => {
            b.len() >= 12
                && &b[..4] == b"RIFF"
                && u32::from_le_bytes([b[4], b[5], b[6], b[7]]) as usize + 8 <= b.len()
        }
        _ => false,
    }
}

/// How an image suits a slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fit {
    Good,
    /// Usable so the tile is not blank, but worth replacing.
    LowRes,
}

/// Whether an image of this size belongs in this slot. A wide banner is never a cover,
/// and a tall poster is never a background.
pub fn judge(slot: Slot, info: &ImageInfo) -> Option<Fit> {
    let (w, h) = (info.width as f32, info.height as f32);
    match slot {
        Slot::Cover => {
            let ratio = h / w;
            if !(1.2..=1.8).contains(&ratio) {
                return None;
            }
            if info.width >= 500 && info.height >= 750 {
                Some(Fit::Good)
            } else if info.width >= 150 {
                Some(Fit::LowRes)
            } else {
                None
            }
        }
        Slot::Background => {
            if w / h < 1.3 {
                return None;
            }
            if info.width >= 1280 {
                Some(Fit::Good)
            } else if info.width >= 600 {
                Some(Fit::LowRes)
            } else {
                None
            }
        }
        Slot::Logo => {
            // A logo is a wordmark or an emblem: never taller than it is wide (a poster
            // sometimes stands in for a logo in catalogues).
            if info.width < 64 || info.height < 16 || h > w * 1.1 {
                return None;
            }
            if info.width >= 400 {
                Some(Fit::Good)
            } else {
                Some(Fit::LowRes)
            }
        }
        Slot::Icon => (info.width >= 16 && info.height >= 16).then_some(Fit::Good),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use image::ImageEncoder;

    /// A blank PNG of the given size.
    pub fn png(w: u32, h: u32) -> Vec<u8> {
        let mut out = Vec::new();
        image::codecs::png::PngEncoder::new(&mut out)
            .write_image(
                &vec![0u8; (w * h * 4) as usize],
                w,
                h,
                image::ExtendedColorType::Rgba8,
            )
            .unwrap();
        out
    }

    /// A small grey JPEG.
    pub fn jpeg(w: u32, h: u32) -> Vec<u8> {
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut out)
            .write_image(
                &vec![128u8; (w * h * 3) as usize],
                w,
                h,
                image::ExtendedColorType::Rgb8,
            )
            .unwrap();
        out
    }

    #[test]
    fn real_images_pass_and_junk_fails() {
        let p = png(600, 900);
        assert_eq!(
            inspect(&p),
            Some(ImageInfo {
                ext: "png",
                width: 600,
                height: 900
            })
        );
        let j = jpeg(40, 20);
        assert_eq!(inspect(&j).map(|i| i.ext), Some("jpg"));
        assert_eq!(inspect(b"<html>not an image</html>"), None);
        assert_eq!(inspect(&[0u8; 2000]), None);
        // cut short
        assert_eq!(inspect(&p[..p.len() - 20]), None);
        assert_eq!(inspect(&j[..j.len() / 2]), None);
    }

    #[test]
    fn shapes_suit_their_slots() {
        let i = |width, height| ImageInfo {
            ext: "png",
            width,
            height,
        };
        assert_eq!(judge(Slot::Cover, &i(600, 900)), Some(Fit::Good));
        assert_eq!(judge(Slot::Cover, &i(1200, 1600)), Some(Fit::Good));
        assert_eq!(judge(Slot::Cover, &i(300, 450)), Some(Fit::LowRes));
        assert_eq!(
            judge(Slot::Cover, &i(460, 215)),
            None,
            "a banner is not a cover"
        );
        assert_eq!(
            judge(Slot::Cover, &i(2160, 2160)),
            None,
            "square box art is not a cover"
        );
        assert_eq!(judge(Slot::Background, &i(1920, 620)), Some(Fit::Good));
        assert_eq!(judge(Slot::Background, &i(600, 900)), None);
        assert_eq!(judge(Slot::Background, &i(800, 450)), Some(Fit::LowRes));
        assert_eq!(judge(Slot::Logo, &i(640, 360)), Some(Fit::Good));
        assert_eq!(judge(Slot::Logo, &i(600, 900)), None);
        assert_eq!(judge(Slot::Logo, &i(300, 300)), Some(Fit::LowRes));
        assert_eq!(judge(Slot::Icon, &i(256, 256)), Some(Fit::Good));
    }
}
