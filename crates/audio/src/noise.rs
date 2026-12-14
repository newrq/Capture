//! Microphone noise suppression (RNNoise via `nnnoiseless`) with strength and a voice gate.

use nnnoiseless::DenoiseState;

/// RNNoise works on 10 ms frames of 48 kHz mono.
pub const FRAME: usize = DenoiseState::FRAME_SIZE;
/// How long the gate takes to open or close fully, in samples (5 ms), so it does not click.
const RAMP: f32 = 240.0;
/// RNNoise output trails its input by one frame.
pub const LATENCY: i64 = FRAME as i64;

/// Settings in the units the processing uses.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoiseConfig {
    pub enabled: bool,
    /// 0 keeps the original sound, 1 is fully denoised.
    pub strength: f32,
    /// Voice probability below which the mic is muted; 0 turns the gate off.
    pub threshold: f32,
    /// How long the gate stays open after speech ends.
    pub release_ms: u32,
}

impl NoiseConfig {
    /// From the settings percentages and milliseconds.
    pub fn from_settings(enabled: bool, strength: u8, threshold: u8, release_ms: u16) -> Self {
        Self {
            enabled,
            strength: f32::from(strength.min(100)) / 100.0,
            threshold: f32::from(threshold.min(95)) / 100.0,
            release_ms: u32::from(release_ms),
        }
    }
}

/// Loudness of the last frame before and after processing (peak, 0..1) and the voice probability.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Levels {
    pub before: f32,
    pub after: f32,
    pub voice: f32,
}

/// Streams mono samples through RNNoise in 10 ms frames.
pub struct Denoiser {
    state: Box<DenoiseState<'static>>,
    config: NoiseConfig,
    input: [f32; FRAME],
    filled: usize,
    /// Position (in samples) of `input[0]`.
    input_pos: i64,
    /// The previous input frame: the dry signal lined up with RNNoise's delayed output.
    dry: [f32; FRAME],
    scaled: [f32; FRAME],
    wet: [f32; FRAME],
    out: [f32; FRAME],
    hold: u32,
    gain: f32,
    levels: Levels,
}

impl Denoiser {
    pub fn new(config: NoiseConfig) -> Self {
        Self {
            state: DenoiseState::new(),
            config,
            input: [0.0; FRAME],
            filled: 0,
            input_pos: 0,
            dry: [0.0; FRAME],
            scaled: [0.0; FRAME],
            wet: [0.0; FRAME],
            out: [0.0; FRAME],
            hold: 0,
            gain: 1.0,
            levels: Levels::default(),
        }
    }

    pub fn set_config(&mut self, config: NoiseConfig) {
        self.config = config;
    }

    pub fn levels(&self) -> Levels {
        self.levels
    }

    /// Feeds samples that start at position `pos`; every finished frame goes to `sink` with
    /// the position its sound belongs to (input position minus the RNNoise delay).
    pub fn push(&mut self, mut samples: &[f32], mut pos: i64, sink: &mut impl FnMut(&[f32], i64)) {
        while !samples.is_empty() {
            if self.filled == 0 {
                self.input_pos = pos;
            }
            let take = (FRAME - self.filled).min(samples.len());
            self.input[self.filled..self.filled + take].copy_from_slice(&samples[..take]);
            self.filled += take;
            samples = &samples[take..];
            pos += take as i64;
            if self.filled == FRAME {
                self.filled = 0;
                self.process_frame();
                sink(&self.out, self.input_pos - LATENCY);
            }
        }
    }

    fn process_frame(&mut self) {
        let before = peak(&self.input);
        let voice = if self.config.enabled {
            for (s, x) in self.scaled.iter_mut().zip(&self.input) {
                *s = x * 32768.0;
            }
            let voice = self.state.process_frame(&mut self.wet, &self.scaled);
            let strength = self.config.strength.clamp(0.0, 1.0);
            for ((o, w), d) in self.out.iter_mut().zip(&self.wet).zip(&self.dry) {
                *o = w / 32768.0 * strength + d * (1.0 - strength);
            }
            voice
        } else {
            self.out.copy_from_slice(&self.dry);
            0.0
        };
        self.dry.copy_from_slice(&self.input);

        let target = if self.gate_open(voice) { 1.0 } else { 0.0 };
        for o in &mut self.out {
            if self.gain < target {
                self.gain = (self.gain + 1.0 / RAMP).min(target);
            } else if self.gain > target {
                self.gain = (self.gain - 1.0 / RAMP).max(target);
            }
            *o *= self.gain;
        }
        self.levels = Levels {
            before,
            after: peak(&self.out),
            voice,
        };
    }

    fn gate_open(&mut self, voice: f32) -> bool {
        if !self.config.enabled || self.config.threshold <= 0.0 {
            return true;
        }
        if voice >= self.config.threshold {
            self.hold = self.config.release_ms * 48;
            return true;
        }
        if self.hold > 0 {
            self.hold = self.hold.saturating_sub(FRAME as u32);
            return true;
        }
        false
    }
}

/// Largest absolute sample, clamped to 1.
pub fn peak(samples: &[f32]) -> f32 {
    samples.iter().fold(0.0f32, |m, s| m.max(s.abs())).min(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(enabled: bool, strength: u8, threshold: u8, release_ms: u16) -> NoiseConfig {
        NoiseConfig::from_settings(enabled, strength, threshold, release_ms)
    }

    fn run(d: &mut Denoiser, input: &[f32]) -> Vec<f32> {
        let mut out = Vec::new();
        d.push(input, 0, &mut |frame, _| out.extend_from_slice(frame));
        out
    }

    fn sine(len: usize) -> Vec<f32> {
        (0..len)
            .map(|i| (i as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 0.5)
            .collect()
    }

    #[test]
    fn disabled_passes_sound_through_one_frame_late() {
        let mut d = Denoiser::new(config(false, 100, 50, 0));
        let input = sine(FRAME * 4);
        let out = run(&mut d, &input);
        assert_eq!(out.len(), input.len());
        assert!(out[..FRAME].iter().all(|s| *s == 0.0));
        assert_eq!(&out[FRAME..], &input[..FRAME * 3]);
    }

    #[test]
    fn zero_strength_keeps_the_original() {
        let mut d = Denoiser::new(config(true, 0, 0, 0));
        let input = sine(FRAME * 4);
        let out = run(&mut d, &input);
        for (o, i) in out[FRAME..].iter().zip(&input) {
            assert!((o - i).abs() < 1e-6);
        }
    }

    #[test]
    fn gate_mutes_silence_after_release() {
        // Quiet noise has a low voice probability, so a 90% gate closes.
        let mut d = Denoiser::new(config(true, 0, 90, 0));
        let noise: Vec<f32> = (0..FRAME * 20)
            .map(|i| ((i * 7919 % 1000) as f32 / 1000.0 - 0.5) * 0.01)
            .collect();
        let out = run(&mut d, &noise);
        assert!(out[FRAME * 10..].iter().all(|s| *s == 0.0));
    }

    #[test]
    fn release_keeps_the_gate_open() {
        let mut d = Denoiser::new(config(true, 0, 90, 1000));
        d.hold = 1000 * 48;
        assert!(d.gate_open(0.0));
        d.hold = 0;
        assert!(!d.gate_open(0.0));
        assert!(d.gate_open(0.95));
        assert_eq!(d.hold, 48_000);
    }

    #[test]
    fn frames_carry_positions_minus_latency() {
        let mut d = Denoiser::new(config(false, 0, 0, 0));
        let mut positions = Vec::new();
        d.push(&[0.0; 700], 1000, &mut |_, pos| positions.push(pos));
        d.push(&[0.0; 300], 1700, &mut |_, pos| positions.push(pos));
        assert_eq!(positions, vec![1000 - LATENCY, 1480 - LATENCY]);
    }

    #[test]
    fn levels_report_peaks() {
        let mut d = Denoiser::new(config(false, 0, 0, 0));
        run(&mut d, &[0.25; FRAME * 2]);
        let levels = d.levels();
        assert!((levels.before - 0.25).abs() < 1e-6);
        assert!((levels.after - 0.25).abs() < 1e-6);
    }
}
