//! Bridge between the UI, the capture engine and the global hotkeys.
//!
//! The engine runs while the buffer is on. Settings that the engine can take live go to it
//! with `update`; others (source, codec, devices…) restart it, which starts a new buffer.

use std::fmt;
use std::sync::Arc;

use capture_core::Settings;
use capture_core::hotkey::Combo;
use capture_core::settings::{CaptureSource, Hotkey, WindowChoice};
use iced::Task;
use iced::futures::channel::mpsc;
use iced::futures::{SinkExt, Stream, StreamExt};
use media::EncoderSupport;
use platform::{Callbacks, HotkeyListener};
use replay::{AudioConfig, CaptureChoice, Command, Engine, EngineConfig, NoiseConfig};

use super::{Message, background, settings::video_codec, strings};

/// Channels the background threads use to reach the UI.
#[derive(Clone)]
pub struct Bridge {
    events: mpsc::UnboundedSender<Message>,
    hotkeys: Option<Arc<HotkeyListener>>,
}

impl fmt::Debug for Bridge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Bridge")
            .field("hotkeys", &self.hotkeys.is_some())
            .finish()
    }
}

/// The subscription that owns the hotkey thread and forwards engine events.
pub fn bridge() -> impl Stream<Item = Message> {
    iced::stream::channel(32, async move |mut output| {
        let (tx, mut rx) = mpsc::unbounded();
        let (pressed, registered) = (tx.clone(), tx.clone());
        let hotkeys = HotkeyListener::start(Callbacks {
            pressed: Box::new(move |id| {
                let _ = pressed.unbounded_send(Message::HotkeyPressed(id));
            }),
            registered: Box::new(move |results| {
                let _ = registered.unbounded_send(Message::HotkeysRegistered(results));
            }),
        })
        .map_err(|err| tracing::error!(error = %err, "global hotkeys are not available"))
        .ok()
        .map(Arc::new);
        let bridge = Bridge {
            events: tx,
            hotkeys,
        };
        if output.send(Message::RecorderReady(bridge)).await.is_err() {
            return;
        }
        while let Some(message) = rx.next().await {
            if output.send(message).await.is_err() {
                break;
            }
        }
    })
}

/// Hotkey ids for `RegisterHotKey`: the index in [`Hotkey::ALL`] plus one.
pub fn hotkey_id(key: Hotkey) -> i32 {
    Hotkey::ALL
        .iter()
        .position(|k| *k == key)
        .map_or(0, |i| i as i32 + 1)
}

pub fn hotkey_of(id: i32) -> Option<Hotkey> {
    usize::try_from(id - 1)
        .ok()
        .and_then(|i| Hotkey::ALL.get(i).copied())
}

/// What the engine should run with, or `None` when it should not run.
pub fn engine_config(settings: &Settings, support: &EncoderSupport) -> Option<EngineConfig> {
    let capture = &settings.capture;
    if !capture.buffer_enabled {
        return None;
    }
    let encoder = support.get(video_codec(capture.codec))?;
    let audio = &settings.audio;
    let storage = &settings.storage;
    Some(EngineConfig {
        source: capture_choice(settings),
        encoder: encoder.to_owned(),
        fps: u32::from(capture.fps),
        bitrate: u64::from(capture.quality.bitrate_mbps()) * 1_000_000,
        buffer_seconds: capture.buffer_seconds,
        buffer_dir: storage.buffer_dir.clone(),
        clips_dir: storage.clips_dir.clone(),
        container: capture.container,
        screenshots_dir: storage.screenshots_dir.clone(),
        screenshot_format: storage.screenshot_format,
        clip_prefix: strings::CLIP_PREFIX.to_owned(),
        screenshot_prefix: strings::SCREENSHOT_PREFIX.to_owned(),
        audio: AudioConfig {
            system_device: audio.system_device.clone(),
            system_gain: f32::from(audio.system_volume) / 100.0,
            mic_enabled: audio.mic_enabled,
            mic_device: audio.mic_device.clone(),
            mic_gain: f32::from(audio.mic_volume) / 100.0,
            noise: noise_config(settings),
        },
    })
}

/// What the settings say to record.
pub fn capture_choice(settings: &Settings) -> CaptureChoice {
    let capture = &settings.capture;
    match capture.source {
        CaptureSource::Monitor => CaptureChoice::Monitor(capture.monitor.clone()),
        CaptureSource::Window => match &capture.window {
            WindowChoice::ActiveGame => CaptureChoice::ActiveGame,
            WindowChoice::Specific { exe, title } => CaptureChoice::Window {
                exe: exe.clone(),
                title: title.clone(),
            },
        },
    }
}

pub fn noise_config(settings: &Settings) -> NoiseConfig {
    let noise = &settings.audio.noise;
    NoiseConfig::from_settings(
        noise.enabled,
        noise.strength,
        noise.voice_threshold,
        noise.release_ms,
    )
}

/// The engine and the hotkeys as the app sees them.
#[derive(Default)]
pub struct Recorder {
    bridge: Option<Bridge>,
    engine: Option<Engine>,
    config: Option<EngineConfig>,
    /// An engine is shutting down in the background; the next one waits for it.
    stopping: bool,
    /// Combos sent to the hotkey thread, and those it got from Windows.
    wanted_keys: Option<Vec<(i32, Combo)>>,
    held: Vec<Combo>,
}

impl Recorder {
    pub fn connect(&mut self, bridge: Bridge) {
        self.bridge = Some(bridge);
    }

    /// Sends `command` to the running engine; `false` when there is none.
    pub fn send(&self, command: Command) -> bool {
        match &self.engine {
            Some(engine) => {
                engine.send(command);
                true
            }
            None => false,
        }
    }

    /// Brings the engine in line with `wanted`.
    pub fn sync(&mut self, wanted: Option<EngineConfig>) -> Task<Message> {
        if self.stopping || self.bridge.is_none() {
            return Task::none();
        }
        match (&self.engine, wanted) {
            (None, None) => Task::none(),
            (Some(_), None) => self.stop(),
            (None, Some(config)) => {
                self.start(config);
                Task::none()
            }
            (Some(engine), Some(config)) => {
                let Some(current) = &self.config else {
                    return self.stop();
                };
                if replay::needs_restart(current, &config) {
                    tracing::info!("capture settings changed, restarting the engine");
                    return self.stop();
                }
                if *current != config {
                    engine.update(config.clone());
                    self.config = Some(config);
                }
                Task::none()
            }
        }
    }

    /// Called when the previous engine has stopped; the caller syncs again.
    pub fn stopped(&mut self) {
        self.stopping = false;
    }

    fn start(&mut self, config: EngineConfig) {
        let Some(bridge) = &self.bridge else { return };
        match Engine::start(config.clone()) {
            Ok((engine, events)) => {
                let sink = bridge.events.clone();
                let forward = std::thread::Builder::new()
                    .name("engine-events".into())
                    .spawn(move || {
                        while let Ok(event) = events.recv() {
                            if sink.unbounded_send(Message::Engine(event)).is_err() {
                                break;
                            }
                        }
                    });
                if let Err(err) = forward {
                    tracing::error!(error = %err, "cannot forward engine events");
                }
                self.engine = Some(engine);
                self.config = Some(config);
            }
            Err(err) => {
                tracing::error!(error = %err, "the capture engine did not start");
                let _ = bridge
                    .events
                    .unbounded_send(Message::Engine(replay::EngineEvent::Failed(
                        replay::Failure {
                            kind: replay::FailureKind::Video,
                            detail: err.to_string(),
                        },
                    )));
            }
        }
    }

    /// Stops the engine off the UI thread (joining threads and deleting the buffer take time).
    fn stop(&mut self) -> Task<Message> {
        let Some(engine) = self.engine.take() else {
            return Task::none();
        };
        self.config = None;
        self.stopping = true;
        Task::perform(background(move || drop(engine)), |_| Message::EngineStopped)
    }

    /// Registers `keys` system-wide unless they are already registered.
    pub fn set_hotkeys(&mut self, keys: Vec<(i32, Combo)>) {
        let Some(listener) = self.bridge.as_ref().and_then(|b| b.hotkeys.as_ref()) else {
            return;
        };
        if self.wanted_keys.as_ref() != Some(&keys) {
            self.wanted_keys = Some(keys.clone());
            listener.set(keys);
        }
    }

    /// Remembers which combos Windows gave us; returns the ids it refused.
    pub fn registered(&mut self, results: &[(i32, bool)]) -> Vec<i32> {
        let wanted = self.wanted_keys.as_deref().unwrap_or_default();
        self.held = results
            .iter()
            .filter(|(_, ok)| *ok)
            .filter_map(|(id, _)| wanted.iter().find(|(w, _)| w == id).map(|(_, c)| c.clone()))
            .collect();
        results
            .iter()
            .filter(|(_, ok)| !ok)
            .map(|(id, _)| *id)
            .collect()
    }

    /// Whether we hold `combo` ourselves (then it is not "taken by another program").
    pub fn holds(&self, combo: &Combo) -> bool {
        self.held.contains(combo)
    }
}

/// Peak (0..1) as a meter position: −60 dB is empty, 0 dB full.
pub fn meter_level(peak: f32) -> f32 {
    if peak <= 0.0 {
        return 0.0;
    }
    ((20.0 * peak.log10() + 60.0) / 60.0).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn support() -> EncoderSupport {
        EncoderSupport {
            h264: Some("h264_nvenc"),
            hevc: None,
            av1: None,
        }
    }

    #[test]
    fn buffer_off_means_no_engine() {
        let mut settings = Settings::default();
        settings.capture.buffer_enabled = false;
        assert!(engine_config(&settings, &support()).is_none());
    }

    #[test]
    fn missing_encoder_means_no_engine() {
        let mut settings = Settings::default();
        settings.capture.codec = capture_core::settings::Codec::Hevc;
        assert!(engine_config(&settings, &support()).is_none());
    }

    #[test]
    fn config_follows_settings() {
        let mut settings = Settings::default();
        settings.capture.source = CaptureSource::Window;
        settings.audio.mic_volume = 150;
        let config = engine_config(&settings, &support()).unwrap();
        assert_eq!(config.encoder, "h264_nvenc");
        assert_eq!(config.source, CaptureChoice::ActiveGame);
        assert_eq!(config.bitrate, 20_000_000);
        assert!((config.audio.mic_gain - 1.5).abs() < 1e-6);
        assert_eq!(config.clip_prefix, "Клип");
    }

    #[test]
    fn volume_change_needs_no_restart_but_codec_does() {
        let settings = Settings::default();
        let a = engine_config(&settings, &support()).unwrap();
        let mut louder = settings.clone();
        louder.audio.system_volume = 50;
        louder.capture.buffer_seconds = 600;
        assert!(!replay::needs_restart(
            &a,
            &engine_config(&louder, &support()).unwrap()
        ));
        let mut faster = settings;
        faster.capture.fps = 30;
        assert!(replay::needs_restart(
            &a,
            &engine_config(&faster, &support()).unwrap()
        ));
    }

    #[test]
    fn hotkey_ids_round_trip() {
        for key in Hotkey::ALL {
            assert_eq!(hotkey_of(hotkey_id(key)), Some(key));
        }
        assert_eq!(hotkey_of(0), None);
        assert_eq!(hotkey_of(99), None);
    }

    #[test]
    fn meter_uses_decibels() {
        assert_eq!(meter_level(0.0), 0.0);
        assert_eq!(meter_level(1.0), 1.0);
        assert!((meter_level(0.001) - 0.0).abs() < 1e-6);
        assert!((meter_level(0.0316) - 0.5).abs() < 0.01);
    }
}
