//! The picture behind the main window: the built-in one or a file the user picked.
//! Decoding happens on a background thread; the UI only gets ready pixels.

use std::path::Path;

use iced::widget::image::Handle;
use iced::{Point, Rectangle, Size};

/// The built-in picture.
const BUILT_IN: &[u8] = include_bytes!("../../assets/background.webp");
/// Pictures larger than this are scaled down: the window never needs more pixels.
const MAX_SIDE: u32 = 2560;

/// A decoded picture, ready to draw.
#[derive(Debug, Clone)]
pub struct Backdrop {
    pub handle: Handle,
    pub size: Size,
    /// Which part stays in view when the window crops the picture: 0 keeps the left edge,
    /// 1 keeps the right one. The built-in picture has its subject on the right.
    pub focus: f32,
}

/// A picture as it is drawn: with the strength the user set.
#[derive(Debug, Clone, Copy)]
pub struct Shown<'a> {
    pub picture: &'a Backdrop,
    /// 0 hides the picture, 1 shows it fully.
    pub opacity: f32,
}

/// Decodes the built-in picture, or the file at `path`.
pub fn load(path: Option<&Path>) -> Result<Backdrop, String> {
    let (picture, focus) = match path {
        Some(path) => (image::open(path).map_err(|e| e.to_string())?, 0.5),
        None => (
            image::load_from_memory(BUILT_IN).map_err(|e| e.to_string())?,
            1.0,
        ),
    };
    let picture = if picture.width() > MAX_SIDE || picture.height() > MAX_SIDE {
        picture.resize(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::Triangle)
    } else {
        picture
    };
    let rgba = picture.into_rgba8();
    let (width, height) = rgba.dimensions();
    if width == 0 || height == 0 {
        return Err("empty image".into());
    }
    Ok(Backdrop {
        handle: Handle::from_rgba(width, height, rgba.into_raw()),
        size: Size::new(width as f32, height as f32),
        focus,
    })
}

/// Decodes the picture the settings ask for; a custom file that cannot be read falls back
/// to the built-in picture.
pub fn load_or_built_in(path: Option<&Path>) -> Result<Backdrop, String> {
    if let Some(custom) = path {
        match load(Some(custom)) {
            Ok(backdrop) => return Ok(backdrop),
            Err(err) => {
                tracing::warn!(error = %err, "cannot load the custom background, using the built-in one");
            }
        }
    }
    load(None)
}

/// Where the picture goes so it covers `area` without stretching; `focus` picks which
/// horizontal part is kept when the sides are cut off.
pub fn cover(picture: Size, area: Size, focus: f32) -> Rectangle {
    let scale = (area.width / picture.width).max(area.height / picture.height);
    let size = Size::new(picture.width * scale, picture.height * scale);
    let x = (area.width - size.width) * focus.clamp(0.0, 1.0);
    let y = (area.height - size.height) * 0.5;
    Rectangle::new(Point::new(x, y), size)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_picture_decodes() {
        let backdrop = load(None).unwrap();
        assert_eq!(backdrop.size, Size::new(1672.0, 941.0));
        assert_eq!(backdrop.focus, 1.0);
    }

    #[test]
    fn missing_file_falls_back_to_built_in() {
        let missing = std::env::temp_dir().join("capture-no-such-background.png");
        assert!(load(Some(&missing)).is_err());
        assert_eq!(
            load_or_built_in(Some(&missing)).unwrap().size,
            Size::new(1672.0, 941.0)
        );
    }

    #[test]
    fn large_picture_is_scaled_down() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("big.png");
        image::RgbaImage::new(5120, 1280).save(&path).unwrap();
        let backdrop = load(Some(&path)).unwrap();
        assert_eq!(backdrop.size, Size::new(2560.0, 640.0));
        assert_eq!(backdrop.focus, 0.5);
    }

    #[test]
    fn cover_fills_the_area() {
        // Wider window: the picture is cut at the top and bottom.
        let r = cover(Size::new(160.0, 90.0), Size::new(320.0, 90.0), 1.0);
        assert_eq!(
            r,
            Rectangle::new(Point::new(0.0, -45.0), Size::new(320.0, 180.0))
        );
        // Taller window: the sides are cut; focus 1 keeps the right edge.
        let r = cover(Size::new(160.0, 90.0), Size::new(90.0, 90.0), 1.0);
        assert_eq!(r.width, 160.0);
        assert_eq!(r.x + r.width, 90.0);
        let r = cover(Size::new(160.0, 90.0), Size::new(90.0, 90.0), 0.5);
        assert_eq!(r.x, -35.0);
    }
}
