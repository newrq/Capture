//! The app icon: `assets/icon.png`, scaled to each size Windows asks for.
//!
//! While recording, a red dot with a dark rim sits in the lower right corner, so the tray
//! shows the state even at 16 px.
//! Used by `build.rs` (the `.ico` inside `kuroclip.exe`) and at run time (window and tray).

use image::imageops::FilterType;

/// The source picture: 256 x 256 RGBA, clear outside the round frame.
const SOURCE: &[u8] = include_bytes!("../assets/icon.png");

/// Sizes inside the `.ico` file.
#[allow(dead_code, reason = "used by build.rs")]
pub const ICO_SIZES: [u32; 6] = [16, 24, 32, 48, 64, 256];

/// RGBA pixels, rows from the top.
pub fn render(size: u32, recording: bool) -> Result<Vec<u8>, image::ImageError> {
    let source = image::load_from_memory_with_format(SOURCE, image::ImageFormat::Png)?.to_rgba8();
    let mut img = if source.width() == size && source.height() == size {
        source
    } else {
        image::imageops::resize(&source, size, size, FilterType::Lanczos3)
    };
    if recording {
        badge(&mut img);
    }
    Ok(img.into_raw())
}

/// The "recording" dot, drawn over the lower right corner.
fn badge(img: &mut image::RgbaImage) {
    const RED: [f32; 3] = [0xE5 as f32, 0x1C as f32, 0x23 as f32];
    const RIM: [f32; 3] = [0x0B as f32, 0x0B as f32, 0x0B as f32];
    let s = img.width() as f32;
    let center = s * 0.79;
    let dot_r = s * 0.16;
    let rim_r = dot_r + (s * 0.06).max(1.0);
    // One pixel of anti-aliasing at every size.
    let cover = |d: f32| (0.5 - d).clamp(0.0, 1.0);
    for (x, y, p) in img.enumerate_pixels_mut() {
        let (dx, dy) = (x as f32 + 0.5 - center, y as f32 + 0.5 - center);
        let r = (dx * dx + dy * dy).sqrt();
        let outer = cover(r - rim_r);
        if outer <= 0.0 {
            continue;
        }
        let dot = cover(r - dot_r);
        let alpha = f32::from(p[3]) / 255.0;
        for c in 0..3 {
            let mark = RIM[c] * (1.0 - dot) + RED[c] * dot;
            let under = f32::from(p[c]) * alpha;
            // Blend over the picture as seen on a clear background, then store straight color.
            let a = alpha + outer * (1.0 - alpha);
            let v = (mark * outer + under * (1.0 - outer)) / a.max(f32::EPSILON);
            p[c] = v.round().clamp(0.0, 255.0) as u8;
        }
        p[3] = ((alpha + outer * (1.0 - alpha)) * 255.0).round() as u8;
    }
}

/// One icon image as Windows stores it in `.ico` files and resources: a 32-bit BMP
/// (BITMAPINFOHEADER with double height, bottom-up BGRA) followed by a 1-bit AND mask.
pub fn dib(size: u32, rgba: &[u8]) -> Vec<u8> {
    let row_mask = size.div_ceil(32) * 4;
    let mut out = Vec::new();
    let put32 = |out: &mut Vec<u8>, v: u32| out.extend_from_slice(&v.to_le_bytes());
    put32(&mut out, 40);
    put32(&mut out, size);
    put32(&mut out, size * 2);
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    for _ in 0..6 {
        put32(&mut out, 0);
    }
    for y in (0..size).rev() {
        for x in 0..size {
            let i = ((y * size + x) * 4) as usize;
            out.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
        }
    }
    // The alpha channel decides; an all-zero mask means "use the colors".
    out.resize(out.len() + (row_mask * size) as usize, 0);
    out
}

/// A complete `.ico` file with every size in [`ICO_SIZES`].
#[allow(dead_code, reason = "used by build.rs")]
pub fn ico(recording: bool) -> Result<Vec<u8>, image::ImageError> {
    let mut images = Vec::with_capacity(ICO_SIZES.len());
    for size in ICO_SIZES {
        images.push((size, dib(size, &render(size, recording)?)));
    }
    let mut out = Vec::new();
    out.extend_from_slice(&[0, 0, 1, 0]);
    out.extend_from_slice(&(images.len() as u16).to_le_bytes());
    let mut offset = 6 + 16 * images.len() as u32;
    for (size, data) in &images {
        // 256 is written as 0.
        let side = if *size >= 256 { 0 } else { *size as u8 };
        out.extend_from_slice(&[side, side, 0, 0]);
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        offset += data.len() as u32;
    }
    for (_, data) in images {
        out.extend_from_slice(&data);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixel(rgba: &[u8], size: u32, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * size + x) * 4) as usize;
        [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
    }

    #[test]
    fn corners_are_clear_and_the_middle_is_solid() {
        for size in ICO_SIZES {
            let img = render(size, false).unwrap();
            assert_eq!(img.len(), (size * size * 4) as usize);
            assert_eq!(pixel(&img, size, 0, size - 1)[3], 0);
            assert_eq!(pixel(&img, size, size / 2, size / 2)[3], 255);
        }
    }

    #[test]
    fn recording_adds_a_red_dot() {
        let size = 32;
        let idle = render(size, false).unwrap();
        let rec = render(size, true).unwrap();
        let at = (size as f32 * 0.79) as u32;
        let dot = pixel(&rec, size, at, at);
        assert_eq!(dot[3], 255);
        assert!(dot[0] > 200 && dot[1] < 60 && dot[2] < 60, "{dot:?}");
        // The rest of the picture stays as it was.
        assert_eq!(pixel(&rec, size, 4, 4), pixel(&idle, size, 4, 4));
    }

    #[test]
    fn ico_lists_every_size() {
        let file = ico(false).unwrap();
        assert_eq!(&file[..4], &[0, 0, 1, 0]);
        assert_eq!(
            usize::from(u16::from_le_bytes([file[4], file[5]])),
            ICO_SIZES.len()
        );
        let last = 6 + 16 * (ICO_SIZES.len() - 1);
        let size = u32::from_le_bytes(file[last + 8..last + 12].try_into().unwrap()) as usize;
        let offset = u32::from_le_bytes(file[last + 12..last + 16].try_into().unwrap()) as usize;
        assert_eq!(offset + size, file.len());
        // 256 px: BGRA plus a 1-bit mask.
        assert_eq!(size, 40 + 256 * 256 * 4 + 256 * 32);
    }
}
