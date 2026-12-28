//! A cover and a backdrop made from a program's own icon, for a game no catalogue knows.
//! The icon is shown over a soft wash of its own colours.

use image::{imageops, imageops::FilterType, Rgba, RgbaImage};
use std::io::Cursor;

const COVER: (u32, u32) = (600, 900);
const BACKDROP: (u32, u32) = (1600, 900);
/// The colour under the wash, so a pale or see-through icon still gives a dark picture.
const BASE: [u8; 3] = [18, 21, 31];

/// The cover and backdrop as PNG bytes, or `None` when the icon cannot be read.
pub fn from_icon(icon: &[u8]) -> Option<(Vec<u8>, Vec<u8>)> {
    let icon = image::load_from_memory(icon).ok()?.to_rgba8();
    // the backdrop has it too: it is also the picture of the wide, chosen tile
    Some((
        png(marked(&icon, COVER, COVER.0 * 52 / 100))?,
        png(marked(&icon, BACKDROP, BACKDROP.1 * 36 / 100))?,
    ))
}

/// The wash with the icon in the middle of it, `side` across at most.
fn marked(icon: &RgbaImage, (w, h): (u32, u32), side: u32) -> RgbaImage {
    let mut picture = wash(icon, (w, h));
    // no more than doubled, so a small icon stays sharp enough
    let side = side.min(icon.width().max(icon.height()) * 2);
    let mark = imageops::resize(icon, side, side, FilterType::Lanczos3);
    imageops::overlay(
        &mut picture,
        &mark,
        i64::from((w - side) / 2),
        i64::from((h - side) / 2),
    );
    picture
}

/// The icon spread over the whole picture, blurred and darkened. Worked at a tenth of the
/// size, which costs little and only adds to the softness.
fn wash(icon: &RgbaImage, (w, h): (u32, u32)) -> RgbaImage {
    let (sw, sh) = (w / 10, h / 10);
    let mut small = RgbaImage::from_pixel(sw, sh, Rgba([BASE[0], BASE[1], BASE[2], 255]));
    let side = sw.max(sh);
    let big = imageops::resize(icon, side, side, FilterType::Triangle);
    imageops::overlay(
        &mut small,
        &big,
        (i64::from(sw) - i64::from(side)) / 2,
        (i64::from(sh) - i64::from(side)) / 2,
    );
    let mut soft = imageops::blur(&small, sw.min(sh) as f32 / 7.0);
    for p in soft.pixels_mut() {
        for (c, base) in p.0.iter_mut().zip(BASE) {
            *c = ((u16::from(*c) * 55 + u16::from(base) * 45) / 100) as u8;
        }
    }
    imageops::resize(&soft, w, h, FilterType::Triangle)
}

fn png(img: RgbaImage) -> Option<Vec<u8>> {
    let mut out = Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image_check::{inspect, judge, Fit};
    use crate::model::Slot;

    #[test]
    fn an_icon_becomes_a_cover_and_a_backdrop_of_the_right_shape() {
        let icon = png(RgbaImage::from_pixel(64, 64, Rgba([200, 40, 40, 255]))).unwrap();
        let (cover, backdrop) = from_icon(&icon).unwrap();
        for (slot, bytes) in [(Slot::Cover, &cover), (Slot::Background, &backdrop)] {
            let info = inspect(bytes).unwrap();
            assert_eq!(judge(slot, &info), Some(Fit::Good));
        }
        // the middle is the icon itself, the corner the darkened wash
        let drawn = image::load_from_memory(&cover).unwrap().to_rgba8();
        assert_eq!(drawn.get_pixel(300, 450).0, [200, 40, 40, 255]);
        assert!(drawn.get_pixel(2, 2).0[0] < 160);
    }

    #[test]
    fn rubbish_is_not_drawn() {
        assert!(from_icon(b"not a picture").is_none());
    }
}
