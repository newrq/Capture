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
/// A device clock runs a little fast or slow against the system clock (often 10–100 ppm),
/// so its sound drifts away from its time stamps. Past this many samples (5 ms) the drift is
/// taken back one sample per packet, which nobody hears, instead of waiting until it is
/// [`JITTER`] and then jumping by 10 ms (a click every minute or two).
const DRIFT: i64 = 240;
/// How far behind the clock a silent source is filled with zeros (200 ms).
pub const LATENCY: i64 = 9_600;
/// A clock jump larger than this (10 s: the PC slept, the thread stood still) is not filled
/// with silence: it would be gigabytes of zeros after a night of sleep. Both tracks move on.
const MAX_GAP: i64 = 10 * SAMPLE_RATE as i64;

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
        if frames == 0 {
            return;
        }
        let gap = pos - self.end();
        let skip = if gap > JITTER {
            self.pad(gap);
            0
        } else if gap < -JITTER {
            // Sound that overlaps what is already there (or is already played out): drop it.
            (-gap).min(frames)
        } else if gap > DRIFT {
            // The device runs slow: its first sample once more.
            self.buf.extend(&samples[..CHANNELS]);
            0
        } else if gap < -DRIFT {
            // The device runs fast: one sample less.
            1
        } else {
            0
        };
        // Before `front` nothing can be stored at all.
        let skip = skip.max((self.front - pos).clamp(0, frames)) as usize;
        self.buf
            .extend(&samples[skip * CHANNELS..frames as usize * CHANNELS]);
    }

    /// Drops everything before `pos` and starts there.
    fn skip_to(&mut self, pos: i64) {
        let gone = usize::try_from(pos - self.front).unwrap_or(0) * CHANNELS;
        self.buf.drain(..gone.min(self.buf.len()));
        self.front = pos;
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
        self.catch_up(pos);
        self.game.push(samples, pos);
    }

    pub fn push_mic(&mut self, samples: &[f32], pos: i64) {
        self.catch_up(pos);
        self.mic.push(samples, pos);
    }

    /// The next block if both tracks have one, given the current clock position `now`.
    pub fn pull(&mut self, now: i64) -> Option<&Block> {
        self.catch_up(now - LATENCY);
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

    /// After a clock jump (sleep, a stalled thread) both tracks move on to `pos` instead of
    /// filling the gap with silence. The blocks then jump ahead in time; the AAC streams and
    /// players take that as a pause.
    fn catch_up(&mut self, pos: i64) {
        // Both tracks always share the front: blocks are taken from both at once.
        if pos - self.game.front > MAX_GAP {
            tracing::info!(
                seconds = (pos - self.game.front) / i64::from(SAMPLE_RATE),
                "the audio clock jumped ahead (sleep?), skipping the gap"
            );
            self.game.skip_to(pos);
            self.mic.skip_to(pos);
        }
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

    /// The PC slept for an hour with the engine running: the gap used to become gigabytes of
    /// zeros in memory (and over 20 GB after a night, which ended the process).
    #[test]
    fn a_clock_jump_is_not_filled_with_silence() {
        let mut m = Mixer::new();
        m.push_game(&stereo(BLOCK, 0.5), 0);
        m.push_mic(&stereo(BLOCK, 0.5), 0);
        assert!(m.pull(BLOCK as i64).is_some());
        let hour = 3600 * i64::from(SAMPLE_RATE);
        assert!(m.pull(hour).is_none());
        assert!(m.game.buf.len() <= BLOCK * CHANNELS && m.mic.buf.len() <= BLOCK * CHANNELS);
        // Sound after the wake-up goes on from where it belongs.
        m.push_game(&stereo(BLOCK, 0.5), hour - LATENCY);
        m.push_mic(&stereo(BLOCK, 0.5), hour - LATENCY);
        let block = m.pull(hour + BLOCK as i64).unwrap();
        assert_eq!(block.pos, hour - LATENCY);
        assert_eq!(block.game[0], 0.5);
        // A device that comes back with a late time stamp does not pad the gap either.
        let later = 2 * hour;
        m.push_game(&stereo(BLOCK, 0.5), later);
        assert!(m.game.buf.len() <= 2 * BLOCK * CHANNELS);
    }

    /// Feeds 10 ms packets whose time stamps run `ppm` ahead of (or behind) their samples
    /// for `seconds`, taking blocks out [`LATENCY`] behind, as [`Mixer::pull`] does. Every
    /// sample carries its own number, so the result shows each repeat, skip or inserted
    /// silence. Returns the largest step between neighbouring samples that came out, whether
    /// any silence was inserted, and how far the end drifted from the time stamps.
    fn drifting(ppm: f64, seconds: usize) -> (f32, bool, i64) {
        let mut a = Aligner::new(0);
        let mut block = [0.0f32; BLOCK * CHANNELS];
        let step = 480.0 * (1.0 + ppm / 1e6);
        let (mut pos, mut number) = (0.0f64, 1.0f32);
        let (mut last, mut widest, mut silence) = (0.0f32, 0.0f32, false);
        let behind = LATENCY as usize * CHANNELS;
        for _ in 0..seconds * 100 {
            let mut packet = Vec::with_capacity(480 * CHANNELS);
            for _ in 0..480 {
                packet.extend([number, number]);
                number += 1.0;
            }
            a.push(&packet, pos.round() as i64);
            pos += step;
            while a.buf.len() >= block.len() + behind {
                a.take(&mut block);
                for frame in block.chunks_exact(CHANNELS) {
                    if frame[0] == 0.0 {
                        silence = true;
                        continue;
                    }
                    if last > 0.0 {
                        widest = widest.max(frame[0] - last);
                    }
                    last = frame[0];
                }
            }
        }
        (widest, silence, pos.round() as i64 - a.end())
    }

    #[test]
    fn a_slow_device_clock_is_followed_without_gaps() {
        // 300 ppm slow: unchecked, a 10 ms gap of silence every half a minute.
        let (widest, silence, behind) = drifting(300.0, 200);
        assert!(!silence, "silence was inserted");
        assert!(widest <= 1.0, "samples were skipped: {widest}");
        assert!(behind.abs() <= DRIFT + 1, "{behind}");
    }

    #[test]
    fn a_fast_device_clock_is_followed_without_jumps() {
        // 300 ppm fast: unchecked, 10 ms of sound cut out every half a minute.
        let (widest, silence, ahead) = drifting(-300.0, 200);
        assert!(!silence);
        assert!(
            widest <= 2.0,
            "more than one sample skipped at once: {widest}"
        );
        assert!(ahead.abs() <= DRIFT + 1, "{ahead}");
    }
}
