//! The audio thread: game sound and microphone into three AAC tracks (mix, game, microphone).

use std::sync::atomic::{AtomicBool, Ordering};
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
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct LiveAudio {
    pub system_gain: f32,
    pub mic_gain: f32,
    pub noise: audio::NoiseConfig,
}

impl LiveAudio {
    pub fn of(config: &AudioConfig) -> Self {
        Self {
            system_gain: config.system_gain,
            mic_gain: config.mic_gain,
            noise: config.noise,
        }
    }
}

pub(crate) struct AudioJob {
    pub live: Arc<Mutex<LiveAudio>>,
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
    let mut denoiser = Denoiser::new(live.noise);
    let mut mixer = Mixer::new();
    mixer.game_gain = live.system_gain;
    mixer.mic_gain = live.mic_gain;
    let mut mono = Vec::with_capacity(4_800);
    let mut stereo = [0.0f32; FRAME * CHANNELS];

    let origin = job.origin;
    let stamp = |qpc: i64| position(qpc - origin);
    while !job.stop.load(Ordering::Relaxed) {
        let current = *job.live.lock().unwrap_or_else(PoisonError::into_inner);
        if current != live {
            live = current;
            mixer.game_gain = live.system_gain;
            mixer.mic_gain = live.mic_gain;
            denoiser.set_config(live.noise);
        }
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
                    mixer.push_mic(&stereo, at);
                });
            }
        }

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
