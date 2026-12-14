//! Small pictures along a clip for the trim bar.

use std::path::Path;

use ffmpeg_next::media::Type as Kind;
use ffmpeg_next::software::scaling;
use ffmpeg_next::{codec, format, frame};

use crate::PlayerError;

/// One picture of the strip: RGBA, rows from the top.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thumb {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// `count` pictures spread evenly over the clip, `height` pixels tall.
/// Takes a moment for long clips: call it off the UI thread.
pub fn filmstrip(path: &Path, count: usize, height: u32) -> Result<Vec<Thumb>, PlayerError> {
    ::media::init()?;
    let mut input = format::input(path)?;
    let stream = input
        .streams()
        .best(Kind::Video)
        .ok_or(PlayerError::NoVideo)?;
    let index = stream.index();
    let mut decoder = codec::context::Context::from_parameters(stream.parameters())?
        .decoder()
        .video()?;
    let duration = input.duration().max(0) as f64 / f64::from(ffmpeg_next::ffi::AV_TIME_BASE);
    let start = (crate::file_start(&input) * f64::from(ffmpeg_next::ffi::AV_TIME_BASE)) as i64;

    let mut thumbs = Vec::with_capacity(count);
    let mut decoded = frame::Video::empty();
    let mut rgba = frame::Video::empty();
    let mut scaler: Option<scaling::Context> = None;
    for i in 0..count {
        let at = duration * (i as f64 + 0.5) / count as f64;
        let ts = start + (at * f64::from(ffmpeg_next::ffi::AV_TIME_BASE)) as i64;
        let _ = input.seek(ts, ..ts);
        decoder.flush();
        let mut got = false;
        while let Some((s, packet)) = input.packets().next() {
            if s.index() != index {
                continue;
            }
            if decoder.send_packet(&packet).is_err() {
                continue;
            }
            // A failed receive empties the frame, so stop at the first picture.
            if decoder.receive_frame(&mut decoded).is_ok() {
                got = true;
                break;
            }
        }
        if !got {
            continue;
        }
        let w = ((u64::from(decoded.width()) * u64::from(height)
            / u64::from(decoded.height().max(1))) as u32)
            .max(2);
        let scaler = match scaler.as_mut() {
            Some(s) => s,
            None => scaler.insert(scaling::Context::get(
                decoded.format(),
                decoded.width(),
                decoded.height(),
                format::Pixel::RGBA,
                w,
                height,
                scaling::Flags::BILINEAR,
            )?),
        };
        scaler.run(&decoded, &mut rgba)?;
        let stride = rgba.stride(0);
        let mut pixels = Vec::with_capacity(w as usize * height as usize * 4);
        for row in 0..height as usize {
            pixels.extend_from_slice(&rgba.data(0)[row * stride..row * stride + w as usize * 4]);
        }
        thumbs.push(Thumb {
            width: w,
            height,
            rgba: pixels,
        });
    }
    Ok(thumbs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_has_the_requested_pictures() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clip.mp4");
        media::fixtures::write_clip(&path, 3, 320, 180, 30, &[("Game", 440.0)]).unwrap();
        let strip = filmstrip(&path, 6, 40).unwrap();
        assert_eq!(strip.len(), 6);
        for thumb in &strip {
            assert_eq!(thumb.height, 40);
            assert_eq!(thumb.width, 71);
            assert_eq!(thumb.rgba.len(), 71 * 40 * 4);
        }
    }
}
