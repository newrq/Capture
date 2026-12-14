//! Lines up game sound and microphone on one sample clock and cuts them into AAC-sized blocks.
//!
//! Positions count 48 kHz sample frames from the engine's start. A source that sends nothing
//! (Windows sends no loopback data while nothing plays) is filled with silence once the clock
//! has moved [`LATENCY`] past it, so both tracks keep going.

use std::collections::VecDeque;

pub const SAMPLE_RATE: u32 = 48_000;
pub const CHANNELS: usize = 2;
/// Samples per channel in one AAC frame.
pub const BLOCK: usize = 1024;
/// Gaps up to this many samples (10 ms) are timing jitter, not missing sound.
const JITTER: i64 = 480;
/// How far behind the clock a silent source is filled with zeros (200 ms).
pub const LATENCY: i64 = 9_600;

/// One source's samples (interleaved stereo) from position `front` on.
#[derive(Debug, Default)]
pub struct Aligner {
    front: i64,
    buf: VecDeque<f32>,
}

impl Aligner {
    fn new(front: i64) -> Self {
        Self {
            front,
            buf: VecDeque::with_capacity(SAMPLE_RATE as usize * CHANNELS),
        }
    }

    /// Position just after the last buffered sample.
    fn end(&self) -> i64 {
        self.front + (self.buf.len() / CHANNELS) as i64
    }

    /// Adds interleaved stereo `samples` that belong at `pos`.
    fn push(&mut self, samples: &[f32], pos: i64) {
        let frames = (samples.len() / CHANNELS) as i64;
        let gap = pos - self.end();
        let skip = if gap > JITTER {
            self.pad(gap);
            0
        } else if gap < -JITTER {
            // Sound that overlaps what is already there (or is already played out): drop it.
            (-gap).min(frames)
        } else {
            0
        };
        // Before `front` nothing can be stored at all.
        let skip = skip.max((self.front - pos).clamp(0, frames)) as usize;
        self.buf
            .extend(&samples[skip * CHANNELS..frames as usize * CHANNELS]);
    }

    fn pad(&mut self, frames: i64) {
        let n = usize::try_from(frames).unwrap_or(0) * CHANNELS;
        self.buf.extend(std::iter::repeat_n(0.0, n));
    }

    /// Fills silence up to `pos` when the source fell behind.
    fn fill_to(&mut self, pos: i64) {
        let missing = pos - self.end();
        if missing > 0 {
            self.pad(missing);
        }
    }

    fn take(&mut self, out: &mut [f32]) {
        let len = out.len();
        for (o, s) in out.iter_mut().zip(self.buf.drain(..len)) {
            *o = s;
        }
        self.front += (out.len() / CHANNELS) as i64;
    }
}

/// One AAC-sized block of all three tracks, interleaved stereo.
pub struct Block {
    /// Position of the first sample.
    pub pos: i64,
    pub game: [f32; BLOCK * CHANNELS],
    pub mic: [f32; BLOCK * CHANNELS],
    pub mix: [f32; BLOCK * CHANNELS],
}

/// Aligns the two sources and produces [`Block`]s.
pub struct Mixer {
    game: Aligner,
    mic: Aligner,
    /// Volumes as linear gains (1.0 = 100%).
    pub game_gain: f32,
    pub mic_gain: f32,
    block: Box<Block>,
}

impl Mixer {
    pub fn new() -> Self {
        Self {
            game: Aligner::new(0),
            mic: Aligner::new(0),
            game_gain: 1.0,
            mic_gain: 1.0,
            block: Box::new(Block {
                pos: 0,
                game: [0.0; BLOCK * CHANNELS],
                mic: [0.0; BLOCK * CHANNELS],
                mix: [0.0; BLOCK * CHANNELS],
            }),
        }
    }

    pub fn push_game(&mut self, samples: &[f32], pos: i64) {
        self.game.push(samples, pos);
    }

    pub fn push_mic(&mut self, samples: &[f32], pos: i64) {
        self.mic.push(samples, pos);
    }

    /// The next block if both tracks have one, given the current clock position `now`.
    pub fn pull(&mut self, now: i64) -> Option<&Block> {
        self.game.fill_to(now - LATENCY);
        self.mic.fill_to(now - LATENCY);
        let need = self.game.front + BLOCK as i64;
        if self.game.end() < need || self.mic.end() < need {
            return None;
        }
        let block = &mut *self.block;
        block.pos = self.game.front;
        self.game.take(&mut block.game);
        self.mic.take(&mut block.mic);
        for ((m, g), c) in block
            .mix
            .iter_mut()
            .zip(block.game.iter_mut())
            .zip(block.mic.iter_mut())
        {
            *g *= self.game_gain;
            *c *= self.mic_gain;
            *m = (*g + *c).clamp(-1.0, 1.0);
        }
        Some(&self.block)
    }
}

impl Default for Mixer {
    fn default() -> Self {
        Self::new()
    }
}

/// Converts a time in 100 ns units since the engine start to a sample position.
pub fn position(ticks_100ns: i64) -> i64 {
    (i128::from(ticks_100ns) * i128::from(SAMPLE_RATE) / 10_000_000) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stereo(frames: usize, value: f32) -> Vec<f32> {
        vec![value; frames * CHANNELS]
    }

    #[test]
    fn waits_for_both_tracks() {
        let mut m = Mixer::new();
        m.push_game(&stereo(2048, 0.1), 0);
        assert!(m.pull(2048).is_none());
        m.push_mic(&stereo(2048, 0.2), 0);
        let block = m.pull(2048).unwrap();
        assert_eq!(block.pos, 0);
        assert!((block.mix[0] - 0.3).abs() < 1e-6);
        assert_eq!(m.pull(2048).map(|b| b.pos), Some(1024));
        assert!(m.pull(2048).is_none());
    }

    #[test]
    fn a_silent_source_is_filled_with_zeros() {
        let mut m = Mixer::new();
        m.push_mic(&stereo(BLOCK, 0.5), 0);
        // Loopback sent nothing: once the clock is LATENCY past, the game track is silence.
        let block = m.pull(BLOCK as i64 + LATENCY).unwrap();
        assert_eq!(block.game[0], 0.0);
        assert_eq!(block.mic[0], 0.5);
        assert_eq!(block.mix[0], 0.5);
    }

    #[test]
    fn a_gap_becomes_silence() {
        let mut m = Mixer::new();
        m.push_game(&stereo(100, 0.5), 0);
        m.push_game(&stereo(1000, 0.5), 1000);
        m.push_mic(&stereo(BLOCK, 0.0), 0);
        let block = m.pull(0).unwrap();
        assert_eq!(block.game[99 * 2], 0.5);
        assert_eq!(block.game[100 * 2], 0.0);
        assert_eq!(block.game[999 * 2], 0.0);
        assert_eq!(block.game[1000 * 2], 0.5);
    }

    #[test]
    fn small_jitter_is_ignored_and_overlap_dropped() {
        let mut a = Aligner::new(0);
        a.push(&stereo(1000, 1.0), 0);
        a.push(&stereo(100, 1.0), 1200); // 200 samples late: jitter, appended directly
        assert_eq!(a.end(), 1100);
        a.push(&stereo(1000, 1.0), 0); // 1100 samples early: the overlap is dropped
        assert_eq!(a.end(), 1100);
        a.push(&stereo(2000, 1.0), 0); // half overlaps, the rest is new
        assert_eq!(a.end(), 2000);
    }

    #[test]
    fn sum_is_clipped() {
        let mut m = Mixer::new();
        m.push_game(&stereo(BLOCK, 0.9), 0);
        m.push_mic(&stereo(BLOCK, 0.9), 0);
        assert_eq!(m.pull(0).unwrap().mix[0], 1.0);
    }

    #[test]
    fn volumes_apply_to_every_track() {
        let mut m = Mixer::new();
        m.game_gain = 0.5;
        m.mic_gain = 1.5;
        m.push_game(&stereo(BLOCK, 0.4), 0);
        m.push_mic(&stereo(BLOCK, 0.2), 0);
        let b = m.pull(0).unwrap();
        assert!((b.game[0] - 0.2).abs() < 1e-6);
        assert!((b.mic[0] - 0.3).abs() < 1e-6);
        assert!((b.mix[0] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn position_converts_100ns_ticks() {
        assert_eq!(position(10_000_000), 48_000);
        assert_eq!(position(10_000), 48);
    }
}
