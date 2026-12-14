//! Video decoding into YUV 4:2:0 pictures of the size the UI needs.

use ffmpeg_next::software::scaling;
use ffmpeg_next::util::color;
use ffmpeg_next::{codec, decoder, format, frame, threading};

use crate::{PlayerError, VideoFrame};

pub(crate) struct VideoTrack {
    pub index: usize,
    decoder: decoder::Video,
    time_base: f64,
    /// File start time in seconds; frame times count from it.
    start: f64,
    max_width: u32,
    scaler: Option<(scaling::Context, (format::Pixel, u32, u32))>,
    decoded: frame::Video,
    converted: frame::Video,
}

impl VideoTrack {
    pub fn new(
        stream: &ffmpeg_next::format::stream::Stream<'_>,
        start: f64,
        max_width: u32,
    ) -> Result<Self, PlayerError> {
        let mut context = codec::context::Context::from_parameters(stream.parameters())?;
        context.set_threading(threading::Config {
            kind: threading::Type::Frame,
            count: 0,
        });
        let decoder = context.decoder().video()?;
        Ok(Self {
            index: stream.index(),
            decoder,
            time_base: f64::from(stream.time_base()),
            start,
            max_width: max_width.max(16),
            scaler: None,
            decoded: frame::Video::empty(),
            converted: frame::Video::empty(),
        })
    }

    pub fn send(&mut self, packet: &ffmpeg_next::Packet) {
        if let Err(err) = self.decoder.send_packet(packet) {
            tracing::debug!(error = %err, "video packet skipped");
        }
    }

    pub fn send_eof(&mut self) {
        let _ = self.decoder.send_eof();
    }

    pub fn flush(&mut self) {
        self.decoder.flush();
    }

    /// The next decoded picture, if one is ready.
    pub fn receive(&mut self) -> Option<VideoFrame> {
        if self.decoder.receive_frame(&mut self.decoded).is_err() {
            return None;
        }
        let pts = self.decoded.timestamp().or(self.decoded.pts()).unwrap_or(0);
        let time = pts as f64 * self.time_base - self.start;
        match self.convert(time) {
            Ok(frame) => Some(frame),
            Err(err) => {
                tracing::warn!(error = %err, "cannot convert a video frame");
                None
            }
        }
    }

    fn convert(&mut self, time: f64) -> Result<VideoFrame, PlayerError> {
        let src = &self.decoded;
        let (sw, sh) = (src.width().max(2), src.height().max(2));
        let (w, h) = output_size(sw, sh, self.max_width);
        let key = (src.format(), sw, sh);
        if self.scaler.as_ref().is_none_or(|(_, k)| *k != key) {
            let scaler = scaling::Context::get(
                src.format(),
                sw,
                sh,
                format::Pixel::YUV420P,
                w,
                h,
                scaling::Flags::BILINEAR,
            )?;
            self.scaler = Some((scaler, key));
            self.converted = frame::Video::empty();
        }
        if let Some((scaler, _)) = self.scaler.as_mut() {
            scaler.run(&self.decoded, &mut self.converted)?;
        }
        let full_range = self.decoded.color_range() == color::Range::JPEG
            || matches!(
                self.decoded.format(),
                format::Pixel::YUVJ420P | format::Pixel::YUVJ422P | format::Pixel::YUVJ444P
            );
        let bt709 = match self.decoded.color_space() {
            color::Space::BT709 => true,
            color::Space::Unspecified => sh >= 720,
            _ => false,
        };
        Ok(VideoFrame {
            width: w,
            height: h,
            time,
            y: plane(&self.converted, 0, w as usize, h as usize),
            u: plane(&self.converted, 1, w as usize / 2, h as usize / 2),
            v: plane(&self.converted, 2, w as usize / 2, h as usize / 2),
            bt709,
            full_range,
        })
    }
}

/// Even output size no wider than `max_width`, same proportions.
pub(crate) fn output_size(width: u32, height: u32, max_width: u32) -> (u32, u32) {
    let w = width.min(max_width).max(2);
    let h = (u64::from(height) * u64::from(w) / u64::from(width.max(1))) as u32;
    (w & !1, h.max(2) & !1)
}

/// A plane copied without row padding.
fn plane(frame: &frame::Video, index: usize, width: usize, height: usize) -> Vec<u8> {
    let stride = frame.stride(index);
    let data = frame.data(index);
    let mut out = Vec::with_capacity(width * height);
    for row in 0..height {
        out.extend_from_slice(&data[row * stride..row * stride + width]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_keeps_proportions_and_is_even() {
        assert_eq!(output_size(1920, 1080, 3840), (1920, 1080));
        assert_eq!(output_size(1920, 1080, 480), (480, 270));
        assert_eq!(output_size(1001, 501, 3840), (1000, 500));
    }
}
