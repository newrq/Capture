//! Audio for playback and export: decoding to 48 kHz stereo, lining tracks up, mixing, tempo.

use std::collections::VecDeque;

use ffmpeg_next::format::Sample;
use ffmpeg_next::format::sample::Type;
use ffmpeg_next::software::resampling;
use ffmpeg_next::{ChannelLayout, codec, decoder, filter, frame};

use crate::PlayerError;

pub const RATE: i64 = 48_000;
const CHANNELS: usize = 2;
/// Gaps up to this many samples (10 ms) are timing noise, not missing sound.
const JITTER: i64 = 480;

type ResamplerKey = (Sample, u64, u32);

/// One audio stream decoded to 48 kHz float stereo.
pub struct AudioTrack {
    pub index: usize,
    decoder: decoder::Audio,
    time_base: f64,
    start: f64,
    resampler: Option<(resampling::Context, ResamplerKey)>,
    decoded: frame::Audio,
    out: frame::Audio,
    /// Samples `out` was allocated for.
    out_capacity: usize,
}

impl AudioTrack {
    pub fn new(
        stream: &ffmpeg_next::format::stream::Stream<'_>,
        start: f64,
    ) -> Result<Self, PlayerError> {
        let context = codec::context::Context::from_parameters(stream.parameters())?;
        Ok(Self {
            index: stream.index(),
            decoder: context.decoder().audio()?,
            time_base: f64::from(stream.time_base()),
            start,
            resampler: None,
            decoded: frame::Audio::empty(),
            out: frame::Audio::empty(),
            out_capacity: 0,
        })
    }

    pub fn send(&mut self, packet: &ffmpeg_next::Packet) {
        if let Err(err) = self.decoder.send_packet(packet) {
            tracing::debug!(error = %err, "audio packet skipped");
        }
    }

    pub fn send_eof(&mut self) {
        let _ = self.decoder.send_eof();
    }

    pub fn flush(&mut self) {
        self.decoder.flush();
        self.resampler = None;
    }

    /// Hands every decoded block to `sink` with its position in samples.
    pub fn receive(&mut self, sink: &mut impl FnMut(&[f32], i64)) {
        while self.decoder.receive_frame(&mut self.decoded).is_ok() {
            let pts = self.decoded.timestamp().or(self.decoded.pts()).unwrap_or(0);
            let pos = ((pts as f64 * self.time_base - self.start) * RATE as f64).round() as i64;
            match self.resample() {
                Ok(samples) => sink(&samples, pos),
                Err(err) => tracing::warn!(error = %err, "cannot convert audio"),
            }
        }
    }

    fn resample(&mut self) -> Result<Vec<f32>, PlayerError> {
        let src = &self.decoded;
        let layout = if src.channel_layout().channels() > 0 {
            src.channel_layout()
        } else {
            ChannelLayout::default(i32::from(src.channels()).max(1))
        };
        let key = (src.format(), layout.bits(), src.rate());
        if self.resampler.as_ref().is_none_or(|(_, k)| *k != key) {
            let context = resampling::Context::get(
                src.format(),
                layout,
                src.rate(),
                Sample::F32(Type::Packed),
                ChannelLayout::STEREO,
                RATE as u32,
            )?;
            self.resampler = Some((context, key));
        }
        let capacity = (src.samples() as i64 * RATE / i64::from(src.rate().max(1))) as usize + 256;
        if self.out_capacity < capacity {
            self.out_capacity = capacity;
            self.out =
                frame::Audio::new(Sample::F32(Type::Packed), capacity, ChannelLayout::STEREO);
        }
        self.out.set_samples(capacity);
        if let Some((resampler, _)) = self.resampler.as_mut() {
            resampler.run(&self.decoded, &mut self.out)?;
        }
        let bytes = &self.out.data(0)[..self.out.samples() * CHANNELS * 4];
        Ok(bytes
            .chunks_exact(4)
            .map(|b| f32::from_ne_bytes([b[0], b[1], b[2], b[3]]))
            .collect())
    }
}

/// Samples of one track from position `front` on (interleaved stereo).
#[derive(Debug, Default)]
pub struct TrackBuf {
    front: i64,
    buf: VecDeque<f32>,
    /// The track has no more sound: it counts as endless silence.
    pub ended: bool,
}

impl TrackBuf {
    pub fn new(front: i64) -> Self {
        Self {
            front,
            buf: VecDeque::new(),
            ended: false,
        }
    }

    pub fn end(&self) -> i64 {
        if self.ended {
            i64::MAX / 4
        } else {
            self.front + (self.buf.len() / CHANNELS) as i64
        }
    }

    /// Samples buffered ahead of `front`.
    pub fn buffered(&self) -> i64 {
        (self.buf.len() / CHANNELS) as i64
    }

    /// Drops sound before `pos`; the buffer then starts there.
    pub fn skip_to(&mut self, pos: i64) {
        let n = (pos - self.front).clamp(0, self.buffered()) as usize;
        self.buf.drain(..n * CHANNELS);
        self.front = self.front.max(pos);
    }

    pub fn push(&mut self, samples: &[f32], pos: i64) {
        let frames = (samples.len() / CHANNELS) as i64;
        let end = self.front + self.buffered();
        let gap = pos - end;
        let mut skip = 0;
        if gap > JITTER {
            self.buf
                .extend(std::iter::repeat_n(0.0, gap as usize * CHANNELS));
        } else if gap < -JITTER {
            skip = (-gap).min(frames);
        }
        // Nothing before `front` is kept.
        let skip = skip.max((self.front - pos).clamp(0, frames)) as usize;
        self.buf
            .extend(&samples[skip * CHANNELS..frames as usize * CHANNELS]);
    }

    /// Adds `n` samples times `gain` into `out` (silence when the buffer runs short).
    fn take_into(&mut self, out: &mut [f32], gain: f32) {
        let n = out.len().min(self.buf.len());
        for (o, s) in out.iter_mut().zip(self.buf.drain(..n)) {
            *o += s * gain;
        }
        self.front += (out.len() / CHANNELS) as i64;
    }
}

/// Mixes up to `max` samples of all tracks from their shared front; returns how many.
pub fn mix(tracks: &mut [(TrackBuf, f32)], max: usize, out: &mut Vec<f32>) -> usize {
    let Some(front) = tracks.first().map(|(t, _)| t.front) else {
        return 0;
    };
    let ready = tracks
        .iter()
        .map(|(t, _)| t.end() - front)
        .min()
        .unwrap_or(0)
        .clamp(0, max as i64) as usize;
    let all_ended = tracks.iter().all(|(t, _)| t.ended);
    let n = if all_ended {
        let left = tracks.iter().map(|(t, _)| t.buffered()).max().unwrap_or(0) as usize;
        left.min(max)
    } else {
        ready
    };
    out.clear();
    out.resize(n * CHANNELS, 0.0);
    for (track, gain) in tracks.iter_mut() {
        track.take_into(out, *gain);
    }
    for s in out.iter_mut() {
        *s = s.clamp(-1.0, 1.0);
    }
    n
}

/// Changes playback speed without changing pitch (FFmpeg `atempo`).
impl Default for Tempo {
    fn default() -> Self {
        Self::new()
    }
}

pub struct Tempo {
    speed: f64,
    graph: Option<filter::Graph>,
    input: frame::Audio,
    output: frame::Audio,
}

impl Tempo {
    pub fn new() -> Self {
        Self {
            speed: 1.0,
            graph: None,
            input: frame::Audio::empty(),
            output: frame::Audio::empty(),
        }
    }

    pub fn set_speed(&mut self, speed: f64) {
        self.speed = speed;
        self.graph = None;
    }

    /// Forgets buffered sound (after a seek).
    pub fn reset(&mut self) {
        self.graph = None;
    }

    pub fn process(&mut self, samples: &[f32], out: &mut Vec<f32>) {
        out.clear();
        if (self.speed - 1.0).abs() < 1e-3 || samples.is_empty() {
            out.extend_from_slice(samples);
            return;
        }
        if let Err(err) = self.filter(samples, out) {
            tracing::warn!(error = %err, "tempo filter failed, playing at normal pitch");
            out.clear();
            out.extend_from_slice(samples);
        }
    }

    fn filter(&mut self, samples: &[f32], out: &mut Vec<f32>) -> Result<(), PlayerError> {
        if self.graph.is_none() {
            self.graph = Some(tempo_graph(self.speed)?);
        }
        let Some(graph) = self.graph.as_mut() else {
            return Ok(());
        };
        let n = samples.len() / CHANNELS;
        self.input = frame::Audio::new(Sample::F32(Type::Packed), n, ChannelLayout::STEREO);
        self.input.set_rate(RATE as u32);
        for (dst, s) in self.input.data_mut(0).chunks_exact_mut(4).zip(samples) {
            dst.copy_from_slice(&s.to_ne_bytes());
        }
        if let Some(mut source) = graph.get("in") {
            source.source().add(&self.input)?;
        }
        if let Some(mut sink) = graph.get("out") {
            while sink.sink().frame(&mut self.output).is_ok() {
                let bytes = &self.output.data(0)[..self.output.samples() * CHANNELS * 4];
                out.extend(
                    bytes
                        .chunks_exact(4)
                        .map(|b| f32::from_ne_bytes([b[0], b[1], b[2], b[3]])),
                );
            }
        }
        Ok(())
    }
}

/// `atempo` takes 0.5–2.0 per stage; slower or faster speeds chain stages.
pub fn tempo_chain(speed: f64) -> String {
    let mut left = speed.clamp(0.1, 8.0);
    let mut stages = Vec::new();
    while left < 0.5 {
        stages.push(0.5);
        left /= 0.5;
    }
    while left > 2.0 {
        stages.push(2.0);
        left /= 2.0;
    }
    stages.push(left);
    stages
        .iter()
        .map(|s| format!("atempo={s:.4}"))
        .collect::<Vec<_>>()
        .join(",")
}

fn tempo_graph(speed: f64) -> Result<filter::Graph, PlayerError> {
    let mut graph = filter::Graph::new();
    let abuffer = filter::find("abuffer").ok_or(ffmpeg_next::Error::FilterNotFound)?;
    let sink = filter::find("abuffersink").ok_or(ffmpeg_next::Error::FilterNotFound)?;
    graph.add(
        &abuffer,
        "in",
        &format!("time_base=1/{RATE}:sample_rate={RATE}:sample_fmt=flt:channel_layout=stereo"),
    )?;
    graph.add(&sink, "out", "")?;
    let spec = format!(
        "{},aformat=sample_fmts=flt:sample_rates={RATE}:channel_layouts=stereo",
        tempo_chain(speed)
    );
    graph.output("in", 0)?.input("out", 0)?.parse(&spec)?;
    graph.validate()?;
    Ok(graph)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stereo(n: usize, v: f32) -> Vec<f32> {
        vec![v; n * CHANNELS]
    }

    #[test]
    fn tracks_mix_with_their_gains() {
        let mut game = TrackBuf::new(0);
        let mut mic = TrackBuf::new(0);
        game.push(&stereo(100, 0.4), 0);
        mic.push(&stereo(60, 0.2), 0);
        let mut tracks = [(game, 0.5), (mic, 2.0)];
        let mut out = Vec::new();
        // Only as far as both tracks have sound.
        assert_eq!(mix(&mut tracks, 1000, &mut out), 60);
        assert!((out[0] - 0.6).abs() < 1e-6);
        // An ended track is silence: the other plays out.
        tracks[1].0.ended = true;
        assert_eq!(mix(&mut tracks, 1000, &mut out), 40);
        assert!((out[0] - 0.2).abs() < 1e-6);
    }

    #[test]
    fn gaps_become_silence_and_old_sound_is_dropped() {
        let mut t = TrackBuf::new(1000);
        t.push(&stereo(100, 1.0), 900); // only 1000..1000 survives: nothing before front
        assert_eq!(t.buffered(), 0);
        t.push(&stereo(100, 1.0), 2000); // gap of 1000 → silence, then sound
        assert_eq!(t.buffered(), 1100);
    }

    #[test]
    fn mix_clips_loud_sums() {
        let mut a = TrackBuf::new(0);
        a.push(&stereo(10, 0.8), 0);
        let mut b = TrackBuf::new(0);
        b.push(&stereo(10, 0.8), 0);
        let mut out = Vec::new();
        mix(&mut [(a, 1.0), (b, 1.0)], 10, &mut out);
        assert_eq!(out[0], 1.0);
    }

    #[test]
    fn tempo_chains_stages() {
        assert_eq!(tempo_chain(1.5), "atempo=1.5000");
        assert_eq!(tempo_chain(0.25), "atempo=0.5000,atempo=0.5000");
        assert_eq!(tempo_chain(0.5), "atempo=0.5000");
    }

    #[test]
    fn tempo_halves_and_doubles_length() {
        media::init().unwrap();
        for (speed, expected) in [(2.0, 0.5), (0.5, 2.0)] {
            let mut tempo = Tempo::new();
            tempo.set_speed(speed);
            let input = stereo(48_000, 0.1);
            let mut total = 0usize;
            let mut out = Vec::new();
            for chunk in input.chunks(4096) {
                tempo.process(chunk, &mut out);
                total += out.len();
            }
            let ratio = total as f64 / input.len() as f64;
            // atempo keeps some sound inside until more arrives.
            assert!(
                (ratio - expected).abs() < 0.15,
                "speed {speed}: ratio {ratio}"
            );
        }
    }
}
