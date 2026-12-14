//! Thumbnail pictures and the two glow colors of a clip.

use std::path::Path;

use ffmpeg_next::software::scaling;
use ffmpeg_next::util::color;
use ffmpeg_next::{Packet, Rational, codec, decoder, encoder, format, frame, media};

use crate::MediaError;

pub type Rgb = [u8; 3];

/// Glow colors when a picture is missing: the muted and soft grays of the theme.
const DEFAULT_GLOW: [Rgb; 2] = [[0x6B, 0x6B, 0x6B], [0xD9, 0xD9, 0xD9]];
/// Where in a video the thumbnail frame is taken, as a share of its length.
const FRAME_AT: f64 = 0.1;
/// JPEG quality on FFmpeg's 2 (best) to 31 scale.
const JPEG_QSCALE: i32 = 4;
/// `FF_QP2LAMBDA` from libavutil.
const QP2LAMBDA: i32 = 118;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Thumbnail {
    pub width: u32,
    pub height: u32,
    /// Average colors of the top and bottom thirds of the picture.
    pub glow: [Rgb; 2],
}

/// Decodes a frame (10% into a video, or the picture itself), scales it down to `max_width`
/// and saves it as JPEG to `out`. The file appears only when it is complete.
pub fn thumbnail(path: &Path, max_width: u32, out: &Path) -> Result<Thumbnail, MediaError> {
    crate::init()?;
    let picture = decode_frame(path)?;
    let (width, height) = fit(picture.width(), picture.height(), max_width);

    let mut rgb = frame::Video::empty();
    scaling::Context::get(
        picture.format(),
        picture.width(),
        picture.height(),
        format::Pixel::RGB24,
        width,
        height,
        scaling::Flags::BILINEAR,
    )?
    .run(&picture, &mut rgb)?;
    let glow = glow_colors(&packed_rgb(&rgb), width, height);

    let mut yuv = frame::Video::empty();
    scaling::Context::get(
        format::Pixel::RGB24,
        width,
        height,
        format::Pixel::YUVJ420P,
        width,
        height,
        scaling::Flags::BILINEAR,
    )?
    .run(&rgb, &mut yuv)?;
    let jpeg = encode_jpeg(&yuv, JPEG_QSCALE)?;

    let tmp = out.with_extension("jpg.tmp");
    std::fs::write(&tmp, jpeg)?;
    std::fs::rename(&tmp, out)?;
    Ok(Thumbnail {
        width,
        height,
        glow,
    })
}

/// Average colors of the top and bottom thirds of a packed RGB24 picture.
pub fn glow_colors(rgb24: &[u8], width: u32, height: u32) -> [Rgb; 2] {
    let (w, h) = (width as usize, height as usize);
    if w == 0 || h == 0 || rgb24.len() < w * h * 3 {
        return DEFAULT_GLOW;
    }
    let third = (h / 3).max(1);
    [average(rgb24, w, 0..third), average(rgb24, w, h - third..h)]
}

fn average(rgb24: &[u8], width: usize, rows: std::ops::Range<usize>) -> Rgb {
    let mut sum = [0u64; 3];
    let mut count = 0u64;
    for row in rows {
        for pixel in rgb24[row * width * 3..(row + 1) * width * 3].chunks_exact(3) {
            for (total, &value) in sum.iter_mut().zip(pixel) {
                *total += u64::from(value);
            }
            count += 1;
        }
    }
    sum.map(|total| (total / count.max(1)) as u8)
}

/// Scales `width x height` down to at most `max_width` wide, keeping the aspect ratio.
fn fit(width: u32, height: u32, max_width: u32) -> (u32, u32) {
    let out_w = width.min(max_width).max(1);
    let out_h =
        (u64::from(height) * u64::from(out_w) + u64::from(width) / 2) / u64::from(width.max(1));
    (out_w, (out_h as u32).max(1))
}

/// Copies RGB24 rows without the line padding FFmpeg adds.
fn packed_rgb(frame: &frame::Video) -> Vec<u8> {
    let row = frame.width() as usize * 3;
    let stride = frame.stride(0);
    let data = frame.data(0);
    (0..frame.height() as usize)
        .flat_map(|y| &data[y * stride..y * stride + row])
        .copied()
        .collect()
}

fn decode_frame(path: &Path) -> Result<frame::Video, MediaError> {
    let mut input = format::input(path)?;
    let stream = input
        .streams()
        .best(media::Type::Video)
        .ok_or(MediaError::NoVideoStream)?;
    let index = stream.index();
    let mut decoder: decoder::Video =
        codec::context::Context::from_parameters(stream.parameters())?
            .decoder()
            .video()?;

    // Single pictures report a tiny length too; seeking would skip their only frame.
    let still = crate::probe::is_image_format(input.format().name());
    let duration = input.duration();
    if duration > 0 && !still {
        let target = (duration as f64 * FRAME_AT) as i64;
        // Lands on the key frame at or before the target; a failed seek keeps the first frame.
        if let Err(err) = input.seek(target, ..target + 1) {
            tracing::debug!(error = %err, path = %path.display(), "seek failed, using the first frame");
        }
    }

    let mut picture = frame::Video::empty();
    for (stream, packet) in input.packets() {
        if stream.index() != index {
            continue;
        }
        decoder.send_packet(&packet)?;
        if decoder.receive_frame(&mut picture).is_ok() {
            return Ok(picture);
        }
    }
    decoder.send_eof()?;
    decoder.receive_frame(&mut picture)?;
    Ok(picture)
}

/// Encodes a full-range YUV 4:2:0 picture as JPEG; `qscale` is 2 (best) to 31.
pub(crate) fn encode_jpeg(picture: &frame::Video, qscale: i32) -> Result<Vec<u8>, MediaError> {
    let codec = encoder::find(codec::Id::MJPEG).ok_or(ffmpeg_next::Error::EncoderNotFound)?;
    let mut enc = codec::context::Context::new_with_codec(codec)
        .encoder()
        .video()?;
    enc.set_width(picture.width());
    enc.set_height(picture.height());
    enc.set_format(format::Pixel::YUVJ420P);
    enc.set_color_range(color::Range::JPEG);
    enc.set_time_base(Rational(1, 1));
    enc.set_flags(codec::Flags::QSCALE);
    enc.set_global_quality(qscale * QP2LAMBDA);
    let mut enc = enc.open_as(codec)?;

    let mut frame = picture.clone();
    frame.set_pts(Some(0));
    frame.set_quality((qscale * QP2LAMBDA) as usize);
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
    use crate::fixtures::{write_jpeg, write_png, write_video};

    #[test]
    fn glow_is_average_of_top_and_bottom_thirds() {
        let mut buf = Vec::new();
        for row in [[200, 0, 0], [0, 200, 0], [0, 0, 200]] {
            for _ in 0..3 {
                buf.extend_from_slice(&row);
            }
        }
        assert_eq!(glow_colors(&buf, 3, 3), [[200, 0, 0], [0, 0, 200]]);
    }

    #[test]
    fn glow_of_empty_frame_is_gray() {
        assert_eq!(glow_colors(&[], 0, 0), [[107, 107, 107], [217, 217, 217]]);
    }

    #[test]
    fn png_thumbnail_is_scaled_jpeg() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("s.png");
        let out = dir.path().join("s.jpg");
        write_png(&src, 1920, 1080, [220, 30, 30], [30, 30, 220]).unwrap();

        let thumb = thumbnail(&src, 480, &out).unwrap();
        assert_eq!((thumb.width, thumb.height), (480, 270));
        let bytes = std::fs::read(&out).unwrap();
        assert_eq!(&bytes[..2], &[0xFF, 0xD8]);
        let [top, bottom] = thumb.glow;
        assert!(top[0] > top[2], "top {top:?}");
        assert!(bottom[2] > bottom[0], "bottom {bottom:?}");
    }

    #[test]
    fn jpeg_thumbnail_is_built() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("shot.jpg");
        let out = dir.path().join("shot-thumb.jpg");
        write_jpeg(&src, 1920, 1080, 180).unwrap();

        let thumb = thumbnail(&src, 480, &out).unwrap();
        assert_eq!((thumb.width, thumb.height), (480, 270));
        assert!(out.exists());
        assert!(thumb.glow[0][0] > 60, "{:?}", thumb.glow);
    }

    #[test]
    fn small_image_is_not_upscaled() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("s.png");
        let out = dir.path().join("s.jpg");
        write_png(&src, 200, 100, [0, 0, 0], [255, 255, 255]).unwrap();

        let thumb = thumbnail(&src, 480, &out).unwrap();
        assert_eq!((thumb.width, thumb.height), (200, 100));
    }

    #[test]
    fn video_thumbnail_comes_from_inside_the_clip() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("a.mp4");
        let out = dir.path().join("a.jpg");
        write_video(&src, 4, 320, 180).unwrap();

        let thumb = thumbnail(&src, 480, &out).unwrap();
        assert_eq!((thumb.width, thumb.height), (320, 180));
        assert!(out.exists());
    }

    #[test]
    fn broken_file_gives_error_and_no_output() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("x.png");
        let out = dir.path().join("x.jpg");
        std::fs::write(&src, b"definitely not a picture").unwrap();

        assert!(thumbnail(&src, 480, &out).is_err());
        assert!(!out.exists());
    }
}
