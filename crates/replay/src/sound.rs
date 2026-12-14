//! The audio thread: game sound and microphone into three AAC tracks (mix, game, microphone).

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use audio::mixer::{CHANNELS, Mixer, position};
use audio::noise::FRAME;
use audio::{AudioCapture, Denoiser, Source, now_100ns};
use encoder::AudioEncoder;

use crate::clip::StreamInfo;
use crate::engine::Msg;
use crate::{AudioConfig, GAME_BITRATE, MIC_BITRATE, MIX_BITRATE, ReplayError};

/// Stream numbers in the ring and in clips: 0 is video.
pub(crate) const MIX_STREAM: u8 = 1;
const GAME_STREAM: u8 = 2;
const MIC_STREAM: u8 = 3;
const POLL: Duration = Duration::from_millis(10);
/// A lost device (unplugged, driver restart) is opened again this often.
const REOPEN_EVERY: Duration = Duration::from_secs(2);

/// Sound settings that change without restarting the engine.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LiveAudio {
    pub system_gain: f32,
    pub mic_gain: f32,
    pub noise: audio::NoiseConfig,
    /// The microphone can be switched or turned off while recording: its track stays and
    /// gets silence meanwhile.
    pub mic_enabled: bool,
    pub mic_device: Option<String>,
}

impl LiveAudio {
    pub fn of(config: &AudioConfig) -> Self {
        Self {
            system_gain: config.system_gain,
            mic_gain: config.mic_gain,
            noise: config.noise,
            mic_enabled: config.mic_enabled,
            mic_device: config.mic_device.clone(),
        }
    }
}

/// What to do with the open microphone when the settings change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MicChange {
    Keep,
    Close,
    /// Open this device (`None`: the Windows default) in place of the current one.
    Open(Option<String>),
}

/// `current` and `wanted` are (on, device); `current` is off when no microphone is open.
pub(crate) fn mic_input_change(
    current: (bool, Option<&str>),
    wanted: (bool, Option<&str>),
) -> MicChange {
    match (current.0, wanted.0) {
        (_, false) if !current.0 => MicChange::Keep,
        (true, false) => MicChange::Close,
        (true, true) if current.1 == wanted.1 => MicChange::Keep,
        _ => MicChange::Open(wanted.1.map(str::to_owned)),
    }
}

/// The level meter falls by this much every poll (10 ms) when the voice stops.
const PEAK_FALL: f32 = 0.85;

pub(crate) struct AudioJob {
    pub live: Arc<Mutex<LiveAudio>>,
    /// The microphone peak (0..1, after noise removal and gain) as `f32` bits.
    pub mic_peak: Arc<AtomicU32>,
    pub config: AudioConfig,
    pub origin: i64,
    pub stop: Arc<AtomicBool>,
    pub out: Sender<Msg>,
}

pub(crate) fn run(job: AudioJob) {
    let out = job.out.clone();
    if let Err(err) = run_inner(job) {
        tracing::error!(error = %err, "audio capture stopped");
        let _ = out.send(Msg::AudioFailed(err));
    }
}

/// A capture that is reopened after it fails.
struct Input {
    device: Option<String>,
    source: Source,
    capture: Option<AudioCapture>,
    last_try: Option<Instant>,
}

impl Input {
    fn new(device: Option<String>, source: Source) -> Self {
        Self {
            device,
            source,
            capture: None,
            last_try: None,
        }
    }

    fn read(&mut self, sink: &mut impl FnMut(&[f32], i64)) {
        if self.capture.is_none() && self.last_try.is_none_or(|t| t.elapsed() >= REOPEN_EVERY) {
            self.last_try = Some(Instant::now());
            match AudioCapture::open(self.device.as_deref(), self.source) {
                Ok(capture) => self.capture = Some(capture),
                Err(err) => {
                    tracing::warn!(source = ?self.source, error = %err, "cannot open the audio device");
                }
            }
        }
        if let Some(capture) = self.capture.as_mut()
            && let Err(err) = capture.read(sink)
        {
            tracing::warn!(source = ?self.source, error = %err, "audio device lost");
            self.capture = None;
        }
    }
}

fn run_inner(job: AudioJob) -> Result<(), ReplayError> {
    let config = &job.config;
    let mut encoders = [
        AudioEncoder::new(MIX_BITRATE)?,
        AudioEncoder::new(GAME_BITRATE)?,
        AudioEncoder::new(MIC_BITRATE)?,
    ];
    let titles = ["Mix", "Game", "Microphone"];
    let streams = encoders
        .iter()
        .zip(titles)
        .map(|(enc, title)| StreamInfo {
            parameters: enc.parameters(),
            time_base: enc.time_base(),
            title,
            default: title == "Mix",
        })
        .collect();
    let _ = job.out.send(Msg::AudioReady(streams));

    let mut game = Input::new(config.system_device.clone(), Source::Loopback);
    let mut mic = config
        .mic_enabled
        .then(|| Input::new(config.mic_device.clone(), Source::Microphone));
    let mut live = LiveAudio::of(config);
    let mut peak = 0.0f32;
    let mut denoiser = Denoiser::new(live.noise);
    let mut mixer = Mixer::new();
    mixer.game_gain = live.system_gain;
    mixer.mic_gain = live.mic_gain;
    let mut mono = Vec::with_capacity(4_800);
    let mut stereo = [0.0f32; FRAME * CHANNELS];

    let origin = job.origin;
    let stamp = |qpc: i64| position(qpc - origin);
    while !job.stop.load(Ordering::Relaxed) {
        let changed = {
            let current = job.live.lock().unwrap_or_else(PoisonError::into_inner);
            let changed = *current != live;
            if changed {
                live = current.clone();
            }
            changed
        };
        if changed {
            mixer.game_gain = live.system_gain;
            mixer.mic_gain = live.mic_gain;
            denoiser.set_config(live.noise);
            let open = mic.as_ref().map(|m| m.device.as_deref());
            match mic_input_change(
                (open.is_some(), open.flatten()),
                (live.mic_enabled, live.mic_device.as_deref()),
            ) {
                MicChange::Keep => {}
                MicChange::Close => {
                    tracing::info!("microphone turned off while running");
                    mic = None;
                    denoiser = Denoiser::new(live.noise);
                }
                MicChange::Open(device) => {
                    tracing::info!(?device, "microphone switched while running");
                    // The device opens on the next read; the track gets silence until then.
                    mic = Some(Input::new(device, Source::Microphone));
                    denoiser = Denoiser::new(live.noise);
                }
            }
        }
        peak *= PEAK_FALL;
        game.read(&mut |samples, qpc| mixer.push_game(samples, stamp(qpc)));
        if let Some(mic) = mic.as_mut() {
            mono.clear();
            let mut first = None;
            mic.read(&mut |samples, qpc| {
                // Packets of one poll are back to back; the first one carries the time.
                first.get_or_insert(stamp(qpc));
                mono.extend(samples.chunks_exact(CHANNELS).map(|f| (f[0] + f[1]) * 0.5));
            });
            if let Some(pos) = first {
                denoiser.push(&mono, pos, &mut |frame, at| {
                    for (pair, s) in stereo.chunks_exact_mut(CHANNELS).zip(frame) {
                        pair.fill(*s);
                    }
                    peak = frame
                        .iter()
                        .fold(peak, |p, s| p.max(s.abs() * live.mic_gain));
                    mixer.push_mic(&stereo, at);
                });
            }
        }

        job.mic_peak
            .store(peak.min(1.0).to_bits(), Ordering::Relaxed);
        let now = position(now_100ns() - origin);
        while let Some(block) = mixer.pull(now) {
            for (i, (enc, samples)) in encoders
                .iter_mut()
                .zip([&block.mix[..], &block.game[..], &block.mic[..]])
                .enumerate()
            {
                enc.encode(samples, block.pos)?;
                let stream = [MIX_STREAM, GAME_STREAM, MIC_STREAM][i];
                enc.receive(&mut |packet| {
                    let _ = job.out.send(Msg::Packet(stream, packet));
                });
            }
        }
        std::thread::sleep(POLL);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mic_switch_follows_the_settings() {
        assert_eq!(
            mic_input_change((true, Some("A")), (true, Some("A"))),
            MicChange::Keep
        );
        assert_eq!(
            mic_input_change((false, None), (false, Some("A"))),
            MicChange::Keep
        );
        assert_eq!(
            mic_input_change((true, Some("A")), (false, Some("A"))),
            MicChange::Close
        );
        assert_eq!(
            mic_input_change((true, Some("A")), (true, None)),
            MicChange::Open(None)
        );
        assert_eq!(
            mic_input_change((false, None), (true, Some("B"))),
            MicChange::Open(Some("B".into()))
        );
    }

    #[test]
    fn mic_switch_to_missing_device_keeps_silence() {
        // A device that does not exist is still "opened": `Input` retries it every 2 s and
        // the mixer fills the mic track with silence meanwhile.
        assert_eq!(
            mic_input_change((true, Some("A")), (true, Some("Missing"))),
            MicChange::Open(Some("Missing".into()))
        );
        let mut input = Input::new(Some("Missing".into()), Source::Microphone);
        let mut got = 0;
        input.read(&mut |samples, _| got += samples.len());
        assert_eq!(got, 0);
        assert!(input.capture.is_none() && input.last_try.is_some());
    }
}
