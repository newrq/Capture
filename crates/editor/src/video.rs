//! Video decoding and H.264 encoding for re-encoded trims and exports.

use std::sync::OnceLock;

use ffmpeg_next::format::stream::Stream;
use ffmpeg_next::software::scaling;
use ffmpeg_next::{
    Dictionary, Packet, Rational, codec, decoder, encoder, ffi, format, frame, threading,
};

use crate::EditError;

/// The H.264 encoder this machine has (hardware first, `libopenh264` last).
pub(crate) fn h264_encoder() -> Option<&'static str> {
    static PICKED: OnceLock<Option<&'static str>> = OnceLock::new();
    *PICKED.get_or_init(|| media::probe_encoders().h264)
}

/// Decodes one video stream; frame times are seconds from the file start.
pub(crate) struct VideoIn {
    decoder: decoder::Video,
    time_base: f64,
    start: f64,
    frame: frame::Video,
}

impl VideoIn {
    pub fn new(stream: &Stream<'_>, start: f64) -> Result<Self, EditError> {
        let mut context = codec::context::Context::from_parameters(stream.parameters())?;
        context.set_threading(threading::Config {
            kind: threading::Type::Frame,
            count: 0,
        });
        Ok(Self {
            decoder: context.decoder().video()?,
            time_base: f64::from(stream.time_base()),
            start,
            frame: frame::Video::empty(),
        })
    }

    /// Feeds a packet (`None` = end of file) and hands every finished picture to `sink`.
    pub fn decode(
        &mut self,
        packet: Option<&Packet>,
        sink: &mut impl FnMut(&frame::Video, f64) -> Result<(), EditError>,
    ) -> Result<(), EditError> {
        let sent = match packet {
            Some(packet) => self.decoder.send_packet(packet),
            None => self.decoder.send_eof(),
        };
        if let Err(err) = sent {
            tracing::debug!(error = %err, "video packet skipped");
        }
        while self.decoder.receive_frame(&mut self.frame).is_ok() {
            let pts = self.frame.timestamp().or(self.frame.pts()).unwrap_or(0);
            let time = pts as f64 * self.time_base - self.start;
            sink(&self.frame, time)?;
        }
        Ok(())
    }
}

/// Encodes pictures to H.264 at a fixed size.
pub(crate) struct VideoOut {
    encoder: encoder::Video,
    pixel: format::Pixel,
    width: u32,
    height: u32,
    scaler: Option<(scaling::Context, (format::Pixel, u32, u32))>,
    scaled: frame::Video,
    time_base: Rational,
}

/// Timestamps of encoded video count 1/90000 s, like MPEG.
pub(crate) const VIDEO_TIME_BASE: Rational = Rational(1, 90_000);

impl VideoOut {
    /// `strict` keeps the bitrate close to the target (exports with a size limit).
    pub fn open(
        name: &str,
        width: u32,
        height: u32,
        fps: f64,
        bitrate: u64,
        strict: bool,
    ) -> Result<Self, EditError> {
        let codec = encoder::find_by_name(name).ok_or(EditError::NoEncoder)?;
        let software = name.starts_with("lib");
        let pixel = if software {
            format::Pixel::YUV420P
        } else {
            format::Pixel::NV12
        };
        let (width, height) = (width.max(2) & !1, height.max(2) & !1);
        let rate = Rational((fps * 1000.0).round() as i32, 1000);
        let mut enc = codec::context::Context::new_with_codec(codec)
            .encoder()
            .video()?;
        enc.set_width(width);
        enc.set_height(height);
        enc.set_format(pixel);
        enc.set_time_base(VIDEO_TIME_BASE);
        enc.set_frame_rate(Some(rate));
        enc.set_gop((fps.round() as u32).max(1) * 2);
        enc.set_max_b_frames(0);
        enc.set_bit_rate(bitrate as usize);
        enc.set_max_bit_rate(if strict {
            bitrate as usize
        } else {
            bitrate as usize * 3 / 2
        });
        enc.set_flags(codec::Flags::GLOBAL_HEADER);
        // SAFETY: plain fields of an encoder that is not open yet.
        unsafe {
            let ctx = enc.as_mut_ptr();
            (*ctx).rc_buffer_size = bitrate.min(i32::MAX as u64) as i32;
            (*ctx).colorspace = ffi::AVColorSpace::AVCOL_SPC_BT709;
            (*ctx).color_primaries = ffi::AVColorPrimaries::AVCOL_PRI_BT709;
            (*ctx).color_trc = ffi::AVColorTransferCharacteristic::AVCOL_TRC_BT709;
            (*ctx).color_range = ffi::AVColorRange::AVCOL_RANGE_MPEG;
        }
        let mut options = Dictionary::new();
        if name.ends_with("_nvenc") {
            options.set("preset", "p6");
            options.set("rc", "vbr");
        } else if name.ends_with("_amf") {
            options.set("quality", "quality");
        } else if name.ends_with("_qsv") {
            options.set("preset", "medium");
        } else if software {
            options.set("rc_mode", "bitrate");
        }
        let encoder = enc.open_as_with(codec, options)?;
        Ok(Self {
            encoder,
            pixel,
            width,
            height,
            scaler: None,
            scaled: frame::Video::empty(),
            time_base: VIDEO_TIME_BASE,
        })
    }

    /// Scales `picture` to the output size and encodes it at `time` seconds.
    pub fn encode(
        &mut self,
        picture: &frame::Video,
        time: f64,
        sink: &mut impl FnMut(Packet) -> Result<(), EditError>,
    ) -> Result<(), EditError> {
        let key = (picture.format(), picture.width(), picture.height());
        if self.scaler.as_ref().is_none_or(|(_, k)| *k != key) {
            let scaler = scaling::Context::get(
                key.0,
                key.1,
                key.2,
                self.pixel,
                self.width,
                self.height,
                scaling::Flags::BICUBIC,
            )?;
            self.scaler = Some((scaler, key));
            self.scaled = frame::Video::new(self.pixel, self.width, self.height);
        }
        // SAFETY: `scaled` owns an allocated frame; FFmpeg gives it a fresh buffer if the
        // encoder still holds the old one.
        let code = unsafe { ffi::av_frame_make_writable(self.scaled.as_mut_ptr()) };
        if code < 0 {
            return Err(ffmpeg_next::Error::from(code).into());
        }
        if let Some((scaler, _)) = self.scaler.as_mut() {
            scaler.run(picture, &mut self.scaled)?;
        }
        let pts = (time / f64::from(self.time_base)).round() as i64;
        self.scaled.set_pts(Some(pts));
        self.encoder.send_frame(&self.scaled)?;
        self.drain(sink)
    }

    pub fn finish(
        &mut self,
        sink: &mut impl FnMut(Packet) -> Result<(), EditError>,
    ) -> Result<(), EditError> {
        self.encoder.send_eof()?;
        self.drain(sink)
    }

    fn drain(
        &mut self,
        sink: &mut impl FnMut(Packet) -> Result<(), EditError>,
    ) -> Result<(), EditError> {
        loop {
            let mut packet = Packet::empty();
            if self.encoder.receive_packet(&mut packet).is_err() {
                return Ok(());
            }
            sink(packet)?;
        }
    }

    pub fn parameters(&self) -> codec::Parameters {
        codec::Parameters::from(&*self.encoder)
    }

    pub fn time_base(&self) -> Rational {
        self.time_base
    }
}
