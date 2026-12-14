//! Saving screenshots: a BGRA picture from memory to PNG or JPEG.

use std::path::Path;

use ffmpeg_next::software::scaling;
use ffmpeg_next::{Packet, Rational, codec, encoder, format, frame};

use crate::MediaError;
use crate::thumb::encode_jpeg;

/// JPEG quality for screenshots on FFmpeg's 2 (best) to 31 scale.
const SCREENSHOT_QSCALE: i32 = 2;

/// Picture file formats for screenshots.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageKind {
    Png,
    Jpg,
}

impl ImageKind {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpg => "jpg",
        }
    }
}

/// Saves a packed BGRA picture (`width * height * 4` bytes) to `path`.
/// The file appears under its name only when it is complete.
pub fn save_image(
    bgra: &[u8],
    width: u32,
    height: u32,
    kind: ImageKind,
    path: &Path,
) -> Result<(), MediaError> {
    crate::init()?;
    let row = width as usize * 4;
    if width == 0 || height == 0 || bgra.len() < row * height as usize {
        return Err(MediaError::Unsupported(path.to_path_buf()));
    }
    let mut source = frame::Video::new(format::Pixel::BGRA, width, height);
    let stride = source.stride(0);
    let plane = source.data_mut(0);
    for (y, line) in bgra.chunks_exact(row).take(height as usize).enumerate() {
        plane[y * stride..y * stride + row].copy_from_slice(line);
    }

    let bytes = match kind {
        ImageKind::Png => encode_png(&convert(&source, format::Pixel::RGB24)?)?,
        ImageKind::Jpg => encode_jpeg(
            &convert(&source, format::Pixel::YUVJ420P)?,
            SCREENSHOT_QSCALE,
        )?,
    };
    let tmp = path.with_extension(format!("{}.tmp", kind.extension()));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

fn convert(source: &frame::Video, to: format::Pixel) -> Result<frame::Video, MediaError> {
    let mut out = frame::Video::empty();
    scaling::Context::get(
        source.format(),
        source.width(),
        source.height(),
        to,
        source.width(),
        source.height(),
        scaling::Flags::BICUBIC,
    )?
    .run(source, &mut out)?;
    Ok(out)
}

fn encode_png(picture: &frame::Video) -> Result<Vec<u8>, MediaError> {
    let codec = encoder::find(codec::Id::PNG).ok_or(ffmpeg_next::Error::EncoderNotFound)?;
    let mut enc = codec::context::Context::new_with_codec(codec)
        .encoder()
        .video()?;
    enc.set_width(picture.width());
    enc.set_height(picture.height());
    enc.set_format(format::Pixel::RGB24);
    enc.set_time_base(Rational(1, 1));
    let mut enc = enc.open_as(codec)?;
    let mut frame = picture.clone();
    frame.set_pts(Some(0));
    enc.send_frame(&frame)?;
    enc.send_eof()?;
    let mut bytes = Vec::new();
    let mut packet = Packet::empty();
    while enc.receive_packet(&mut packet).is_ok() {
        if let Some(data) = packet.data() {
            bytes.extend_from_slice(data);
        }
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MediaKind, probe};

    #[test]
    fn saves_png_and_jpg() {
        let dir = tempfile::tempdir().unwrap();
        let bgra: Vec<u8> = (0..64 * 32).flat_map(|i| [i as u8, 80, 160, 255]).collect();
        for kind in [ImageKind::Png, ImageKind::Jpg] {
            let path = dir.path().join(format!("shot.{}", kind.extension()));
            save_image(&bgra, 64, 32, kind, &path).unwrap();
            let info = probe(&path).unwrap();
            assert_eq!(info.kind, MediaKind::Image);
            assert_eq!((info.width, info.height), (64, 32));
        }
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    #[test]
    fn rejects_a_short_buffer() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shot.png");
        assert!(save_image(&[0; 16], 64, 32, ImageKind::Png, &path).is_err());
        assert!(!path.exists());
    }
}
