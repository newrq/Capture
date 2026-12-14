//! The microphone check: level meters and, on request, the processed mic in the headphones.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use crate::capture::{AudioCapture, AudioPlayer, Source};
use crate::mixer::CHANNELS;
use crate::noise::{Denoiser, FRAME, Levels, NoiseConfig};

/// Keep at most this much sound (per channel) queued for playback: 60 ms.
const MAX_QUEUED: u32 = 2_880;

struct Shared {
    stop: AtomicBool,
    levels: Mutex<Levels>,
    noise: Mutex<NoiseConfig>,
}

/// Runs while alive; drop it to stop.
pub struct MicTest {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl MicTest {
    /// Starts reading `mic`; with `output` set, the processed sound is also played there.
    pub fn start(
        mic: Option<String>,
        output: Option<Option<String>>,
        noise: NoiseConfig,
        gain: f32,
    ) -> Self {
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            levels: Mutex::new(Levels::default()),
            noise: Mutex::new(noise),
        });
        let worker = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("mic-test".into())
            .spawn(move || {
                if let Err(err) = run(&worker, mic.as_deref(), output, gain) {
                    tracing::warn!(error = %err, "microphone check stopped");
                }
            })
            .map_err(|err| tracing::error!(error = %err, "cannot start the microphone check"))
            .ok();
        Self { shared, thread }
    }

    pub fn levels(&self) -> Levels {
        *self
            .shared
            .levels
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub fn set_noise(&self, noise: NoiseConfig) {
        *self
            .shared
            .noise
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = noise;
    }
}

impl Drop for MicTest {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run(
    shared: &Shared,
    mic: Option<&str>,
    output: Option<Option<String>>,
    gain: f32,
) -> Result<(), crate::AudioError> {
    let mut capture = AudioCapture::open(mic, Source::Microphone)?;
    let mut player = match output {
        Some(device) => Some(AudioPlayer::open(device.as_deref())?),
        None => None,
    };
    let mut noise = *shared.noise.lock().unwrap_or_else(PoisonError::into_inner);
    let mut denoiser = Denoiser::new(noise);
    let mut mono = Vec::with_capacity(4800);
    let mut stereo = vec![0.0f32; FRAME * CHANNELS];
    while !shared.stop.load(Ordering::Relaxed) {
        let current = *shared.noise.lock().unwrap_or_else(PoisonError::into_inner);
        if current != noise {
            noise = current;
            denoiser.set_config(noise);
        }
        mono.clear();
        capture.read(&mut |samples, _| {
            mono.extend(
                samples
                    .chunks_exact(CHANNELS)
                    .map(|f| (f[0] + f[1]) * 0.5 * gain),
            );
        })?;
        let mut error = None;
        denoiser.push(&mono, 0, &mut |frame, _| {
            if let Some(player) = player.as_mut() {
                for (pair, s) in stereo.chunks_exact_mut(CHANNELS).zip(frame) {
                    pair.fill(s.clamp(-1.0, 1.0));
                }
                let queued = player.queued().unwrap_or(0);
                if queued < MAX_QUEUED
                    && let Err(err) = player.write(&stereo)
                {
                    error = Some(err);
                }
            }
        });
        if let Some(err) = error {
            return Err(err);
        }
        *shared.levels.lock().unwrap_or_else(PoisonError::into_inner) = denoiser.levels();
        std::thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}
