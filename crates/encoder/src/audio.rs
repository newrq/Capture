//! AAC encoding of one 48 kHz stereo track.

use ffmpeg_next::format::Sample;
use ffmpeg_next::format::sample::Type;
use ffmpeg_next::{ChannelLayout, Packet, Rational, codec, encoder, ffi, frame};

use crate::EncoderError;

pub const SAMPLE_RATE: u32 = 48_000;
/// Samples per channel in one AAC frame.
pub const FRAME_SAMPLES: usize = 1024;

/// Encodes blocks of [`FRAME_SAMPLES`] interleaved stereo samples.
pub struct AudioEncoder {
    encoder: encoder::Audio,
    frame: frame::Audio,
}

impl AudioEncoder {
    /// `bitrate` in bits per second.
    pub fn new(bitrate: usize) -> Result<Self, EncoderError> {
        media::init()?;
        let codec = encoder::find(codec::Id::AAC).ok_or(EncoderError::NotFound("aac".into()))?;
        let mut enc = codec::context::Context::new_with_codec(codec)
            .encoder()
            .audio()?;
        enc.set_rate(SAMPLE_RATE as i32);
        enc.set_channel_layout(ChannelLayout::STEREO);
        enc.set_format(Sample::F32(Type::Planar));
        enc.set_bit_rate(bitrate);
        enc.set_time_base(Rational(1, SAMPLE_RATE as i32));
        enc.set_flags(codec::Flags::GLOBAL_HEADER);
        let encoder = enc.open_as(codec)?;
        let mut frame = frame::Audio::new(
            Sample::F32(Type::Planar),
            FRAME_SAMPLES,
            ChannelLayout::STEREO,
        );
        frame.set_rate(SAMPLE_RATE);
        Ok(Self { encoder, frame })
    }

    /// Encodes one block; `pts` counts samples.
    pub fn encode(&mut self, interleaved: &[f32], pts: i64) -> Result<(), EncoderError> {
        // SAFETY: `frame` owns an allocated AVFrame; if the encoder still holds its buffer,
        // FFmpeg gives it a fresh one.
        let code = unsafe { ffi::av_frame_make_writable(self.frame.as_mut_ptr()) };
        if code < 0 {
            return Err(ffmpeg_next::Error::from(code).into());
        }
        for channel in 0..2 {
            let plane = self.frame.plane_mut::<f32>(channel);
            for (out, pair) in plane.iter_mut().zip(interleaved.chunks_exact(2)) {
                *out = pair[channel];
            }
        }
        self.frame.set_pts(Some(pts));
        self.encoder.send_frame(&self.frame)?;
        Ok(())
    }

    pub fn receive(&mut self, sink: &mut impl FnMut(Packet)) {
        loop {
            let mut packet = Packet::empty();
            if self.encoder.receive_packet(&mut packet).is_err() {
                break;
            }
            sink(packet);
        }
    }

    pub fn finish(&mut self, sink: &mut impl FnMut(Packet)) -> Result<(), EncoderError> {
        self.encoder.send_eof()?;
        self.receive(sink);
        Ok(())
    }

    pub fn parameters(&self) -> codec::Parameters {
        codec::Parameters::from(&*self.encoder)
    }

    /// Packet timestamps count samples.
    pub fn time_base(&self) -> Rational {
        Rational(1, SAMPLE_RATE as i32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_blocks_into_packets() {
        let mut enc = AudioEncoder::new(160_000).unwrap();
        let block: Vec<f32> = (0..FRAME_SAMPLES * 2)
            .map(|i| ((i / 2) as f32 * 0.05).sin() * 0.3)
            .collect();
        let mut pts = Vec::new();
        let mut sink = |p: Packet| pts.push(p.pts().unwrap());
        for i in 0..20 {
            enc.encode(&block, i * FRAME_SAMPLES as i64).unwrap();
            enc.receive(&mut sink);
        }
        enc.finish(&mut sink).unwrap();
        assert!(pts.len() >= 20);
        assert!(pts.windows(2).all(|w| w[1] > w[0]));
        assert_eq!(enc.parameters().id(), codec::Id::AAC);
    }
}
