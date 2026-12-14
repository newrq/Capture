//! Which video encoders work on this machine. Hardware first, software only for H.264.

use ffmpeg_next::{Rational, codec, encoder, format};

/// Video codec families the app offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VideoCodec {
    H264,
    Hevc,
    Av1,
}

impl VideoCodec {
    pub const ALL: [Self; 3] = [Self::H264, Self::Hevc, Self::Av1];

    /// FFmpeg encoder names to try, best first.
    fn candidates(self) -> &'static [&'static str] {
        match self {
            // OpenH264 is the LGPL software fallback; it is slower but always there.
            Self::H264 => &["h264_nvenc", "h264_amf", "h264_qsv", "libopenh264"],
            // The LGPL build has no software HEVC encoder.
            Self::Hevc => &["hevc_nvenc", "hevc_amf", "hevc_qsv"],
            // Software AV1 is far too slow to record games, so hardware only.
            Self::Av1 => &["av1_nvenc", "av1_amf", "av1_qsv"],
        }
    }
}

/// The encoder to use for each codec, or `None` when this machine has none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EncoderSupport {
    pub h264: Option<&'static str>,
    pub hevc: Option<&'static str>,
    pub av1: Option<&'static str>,
}

impl EncoderSupport {
    pub fn get(&self, codec: VideoCodec) -> Option<&'static str> {
        match codec {
            VideoCodec::H264 => self.h264,
            VideoCodec::Hevc => self.hevc,
            VideoCodec::Av1 => self.av1,
        }
    }
}

/// The first candidate for `codec` that `works` accepts.
pub fn pick(codec: VideoCodec, works: impl Fn(&str) -> bool) -> Option<&'static str> {
    codec.candidates().iter().copied().find(|name| works(name))
}

/// Opens every candidate encoder once. Takes up to a second: call it off the UI thread.
pub fn probe_encoders() -> EncoderSupport {
    if let Err(err) = crate::init() {
        tracing::error!(error = %err, "FFmpeg is not available, no encoders");
        return EncoderSupport::default();
    }
    let support = EncoderSupport {
        h264: pick(VideoCodec::H264, opens),
        hevc: pick(VideoCodec::Hevc, opens),
        av1: pick(VideoCodec::Av1, opens),
    };
    tracing::info!(?support, "video encoders probed");
    support
}

/// Whether the encoder opens with a small 30 fps picture. Hardware encoders fail here
/// when the GPU or its driver lacks them.
fn opens(name: &str) -> bool {
    let Some(codec) = encoder::find_by_name(name) else {
        return false;
    };
    let Ok(mut enc) = codec::context::Context::new_with_codec(codec)
        .encoder()
        .video()
    else {
        return false;
    };
    let pixel = if name.starts_with("lib") {
        format::Pixel::YUV420P
    } else {
        format::Pixel::NV12
    };
    enc.set_width(640);
    enc.set_height(360);
    enc.set_format(pixel);
    enc.set_time_base(Rational(1, 30));
    enc.set_frame_rate(Some(Rational(30, 1)));
    enc.set_bit_rate(4_000_000);
    match enc.open_as(codec) {
        Ok(_) => true,
        Err(err) => {
            tracing::debug!(encoder = name, error = %err, "encoder is not available");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_prefers_nvenc() {
        assert_eq!(pick(VideoCodec::Hevc, |_| true), Some("hevc_nvenc"));
    }

    #[test]
    fn pick_takes_the_next_hardware_encoder() {
        assert_eq!(
            pick(VideoCodec::Av1, |name| name == "av1_qsv"),
            Some("av1_qsv")
        );
    }

    #[test]
    fn pick_falls_back_to_software_h264() {
        assert_eq!(
            pick(VideoCodec::H264, |name| name == "libopenh264"),
            Some("libopenh264")
        );
    }

    #[test]
    fn av1_has_no_software_fallback() {
        assert_eq!(pick(VideoCodec::Av1, |name| name.starts_with("lib")), None);
    }

    #[test]
    fn probe_finds_h264() {
        assert!(probe_encoders().h264.is_some());
    }
}
