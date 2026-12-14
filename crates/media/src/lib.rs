//! Thin wrapper over FFmpeg (`ffmpeg-next`): media info and thumbnails.

mod encoders;
#[cfg(any(test, feature = "fixtures"))]
pub mod fixtures;
mod image;
mod probe;
mod thumb;

use std::path::PathBuf;

pub use encoders::{EncoderSupport, VideoCodec, pick, probe_encoders};
pub use image::{ImageKind, save_image};
pub use probe::{MediaInfo, MediaKind, probe};
use std::sync::OnceLock;
pub use thumb::{Rgb, Thumbnail, glow_colors, thumbnail};

/// Errors from reading media files.
#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    #[error("FFmpeg error: {0}")]
    Ffmpeg(#[from] ffmpeg_next::Error),
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
    #[error("the file has no video stream")]
    NoVideoStream,
    #[error("unsupported file: {}", .0.display())]
    Unsupported(PathBuf),
}

static INIT: OnceLock<Result<(), ffmpeg_next::Error>> = OnceLock::new();

/// Initializes FFmpeg once. Safe to call many times.
pub fn init() -> Result<(), MediaError> {
    let result = INIT.get_or_init(|| {
        ffmpeg_next::init()?;
        // Problems come back as `Result`s; FFmpeg itself stays quiet on stderr.
        ffmpeg_next::util::log::set_level(ffmpeg_next::util::log::Level::Fatal);
        Ok(())
    });
    result.map_err(MediaError::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn init_succeeds_twice() {
        assert!(init().is_ok());
        assert!(init().is_ok());
    }
}
