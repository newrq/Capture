//! Bridge between the UI, the capture engine and the global hotkeys.
//!
//! The engine runs while the buffer is on. Settings that the engine can take live go to it
//! with `update`; others (source, codec, devices…) restart it, which starts a new buffer.

use std::fmt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::Task;
use iced::futures::channel::mpsc;
use iced::futures::{SinkExt, Stream, StreamExt};
use kuroclip_core::Settings;
use kuroclip_core::hotkey::Combo;
use kuroclip_core::settings::{CaptureSource, Hotkey, WindowChoice};
use media::EncoderSupport;
use platform::{Callbacks, HotkeyListener, Tray, TrayIcons, TrayTexts};
use replay::{AudioConfig, CaptureChoice, Command, Engine, EngineConfig, NoiseConfig};

use super::{Message, background, settings::video_codec, strings};
use crate::icon_art;

/// Channels the background threads use to reach the UI.
#[derive(Clone)]
pub struct Bridge {
    events: mpsc::UnboundedSender<Message>,
    hotkeys: Option<Arc<HotkeyListener>>,
    pub tray: Option<Arc<Tray>>,
}

impl fmt::Debug for Bridge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Bridge")
            .field("hotkeys", &self.hotkeys.is_some())
            .field("tray", &self.tray.is_some())
            .finish()
    }
}

/// The subscription that owns the hotkey and tray threads and forwards engine events.
/// `key` names this app instance, so a second launch can find the tray and wake it.
#[allow(
    clippy::ptr_arg,
    reason = "Subscription::run_with hands over its data as &String"
)]
pub fn bridge(key: &String) -> impl Stream<Item = Message> + use<> {
    let key = key.clone();
    iced::stream::channel(32, async move |mut output| {
        let (tx, mut rx) = mpsc::unbounded();
        let tray = start_tray(&key, tx.clone());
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
            tray,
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

/// The tray menu in the current interface language.
pub fn tray_texts() -> TrayTexts {
    TrayTexts {
        tooltip: strings::APP_NAME.to_owned(),
        open: strings::tray_open().to_owned(),
        save_clip: strings::save_clip().to_owned(),
        record_start: strings::record_start().to_owned(),
        record_stop: strings::tray_record_stop().to_owned(),
        screenshot: strings::tray_screenshot().to_owned(),
        quit: strings::tray_quit().to_owned(),
    }
}

fn start_tray(key: &str, events: mpsc::UnboundedSender<Message>) -> Option<Arc<Tray>> {
    let size = 32;
    let image = |recording| {
        icon_art::render(size, recording)
            .map(|rgba| icon_art::dib(size, &rgba))
            .map_err(|err| tracing::error!(error = %err, "the tray icon picture is broken"))
            .ok()
    };
    let icons = TrayIcons {
        idle: image(false)?,
        recording: image(true)?,
        size,
    };
    let texts = tray_texts();
    Tray::start(
        key,
        texts,
        icons,
        Box::new(move |event| {
            let _ = events.unbounded_send(Message::Tray(event));
        }),
    )
    .map_err(|err| tracing::error!(error = %err, "the tray icon is not available"))
    .ok()
    .map(Arc::new)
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
/// It runs while the buffer is on or a regular recording goes on.
pub fn engine_config(
    settings: &Settings,
    support: &EncoderSupport,
    recording: bool,
) -> Option<EngineConfig> {
    let capture = &settings.capture;
    if !capture.buffer_enabled && !recording {
        return None;
    }
    let encoder = support.get(video_codec(capture.codec))?;
    let audio = &settings.audio;
    let storage = &settings.storage;
    Some(EngineConfig {
        source: capture_choice(settings),
        method: capture.method,
        encoder: encoder.to_owned(),
        fps: u32::from(capture.fps),
        bitrate: u64::from(capture.quality.bitrate_mbps()) * 1_000_000,
        buffer_enabled: capture.buffer_enabled,
        buffer_seconds: capture.buffer_seconds,
        buffer_dir: storage.buffer_dir.clone(),
        clips_dir: storage.clips_dir.clone(),
        container: capture.container,
        screenshots_dir: storage.screenshots_dir.clone(),
        screenshot_format: storage.screenshot_format,
        clip_prefix: strings::clip_prefix().to_owned(),
        recording_prefix: strings::recording_prefix().to_owned(),
        screenshot_prefix: strings::screenshot_prefix().to_owned(),
        audio: AudioConfig {
            system_device: audio.system_device.clone(),
            system_gain: f32::from(audio.system_volume) / 100.0,
            mic_enabled: audio.mic_enabled,
            mic_device: audio.mic_device.clone(),
            mic_gain: f32::from(audio.mic_volume) / 100.0,
            noise: noise_config(settings),
        },
        game_hint: None,
    })
}

/// `current` with the sound settings of `wanted`, if they differ: what can change while a
/// restart for the other settings waits.
fn live_part(current: &EngineConfig, wanted: &EngineConfig) -> Option<EngineConfig> {
    let mut live = current.clone();
    live.audio = AudioConfig {
        system_device: current.audio.system_device.clone(),
        ..wanted.audio.clone()
    };
    (live != *current).then_some(live)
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
    /// A regular recording is wanted: told to every engine that starts, and no restarts meanwhile.
    recording: bool,
    /// The settings of the last engine started, and when.
    last_start: Option<(EngineConfig, Instant)>,
    /// The video of an engine failed: with the same settings a new one starts at this time.
    retry_at: Option<Instant>,
    /// Failures in a row, for the growing pause.
    failures: usize,
}

/// Pauses before a new engine after its video failed, one more step per failure in a row:
/// a GPU driver reset passes in seconds, an encoder that never opens must not restart all the
/// time.
const RETRY_STEPS: [Duration; 4] = [
    Duration::from_secs(5),
    Duration::from_secs(30),
    Duration::from_secs(120),
    Duration::from_secs(600),
];
/// An engine that ran this long before it failed starts the count over.
const HEALTHY_RUN: Duration = Duration::from_secs(120);

impl Recorder {
    /// The engine's video stopped (a GPU driver reset, an encoder error): before, the buffer
    /// stayed dead until the app was restarted. Now the engine stops and a new one starts after
    /// a pause.
    pub fn video_failed(&mut self) -> Task<Message> {
        let healthy = self
            .last_start
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed() >= HEALTHY_RUN);
        if healthy {
            self.failures = 0;
        }
        let pause = RETRY_STEPS[self.failures.min(RETRY_STEPS.len() - 1)];
        self.failures += 1;
        self.retry_at = Some(Instant::now() + pause);
        tracing::info!(
            seconds = pause.as_secs(),
            "the capture stopped; a new one starts after a pause"
        );
        self.stop()
    }

    /// A failed engine waits for its pause to end (the UI then ticks to start it).
    pub fn retry_pending(&self) -> bool {
        self.retry_at.is_some() && self.engine.is_none()
    }

    pub fn connect(&mut self, bridge: Bridge) {
        self.bridge = Some(bridge);
    }

    /// The microphone level going into the recording, 0..1; 0 without an engine.
    pub fn mic_level(&self) -> f32 {
        self.engine.as_ref().map_or(0.0, Engine::mic_level)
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

    pub fn tray(&self) -> Option<&Tray> {
        self.bridge.as_ref()?.tray.as_deref()
    }

    /// Stops the engine and waits for it, so a recording in progress is closed properly.
    /// Only for quitting: it blocks the UI thread for a moment.
    pub fn shutdown(&mut self) {
        self.recording = false;
        self.config = None;
        drop(self.engine.take());
    }

    /// Starts or stops the regular recording; an engine that is not running yet gets it on start.
    pub fn set_recording(&mut self, on: bool) {
        if self.recording == on {
            return;
        }
        self.recording = on;
        if let Some(engine) = &self.engine {
            engine.send(if on {
                Command::StartRecording
            } else {
                Command::StopRecording
            });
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
                // After a failure the same settings wait out the pause; changed ones may well
                // be the fix, so they start at once.
                let same = self
                    .last_start
                    .as_ref()
                    .is_some_and(|(last, _)| *last == config);
                if same && self.retry_at.is_some_and(|at| Instant::now() < at) {
                    return Task::none();
                }
                self.retry_at = None;
                self.start(config);
                Task::none()
            }
            (Some(engine), Some(config)) => {
                let Some(current) = &self.config else {
                    return self.stop();
                };
                if replay::needs_restart(current, &config) {
                    if self.recording {
                        // A restart would cut the recording: it waits until the recording stops.
                        // Sound settings (the mic switch above all) still apply right away.
                        if let Some(live) = live_part(current, &config) {
                            engine.update(live.clone());
                            self.config = Some(live);
                        }
                        return Task::none();
                    }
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
        self.last_start = Some((config.clone(), Instant::now()));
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
                if self.recording {
                    engine.send(Command::StartRecording);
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
    fn pending_restart_still_applies_mute() {
        let settings = Settings::default();
        let current = engine_config(&settings, &support(), true).unwrap();
        let mut wanted_settings = settings.clone();
        wanted_settings.capture.fps = 30;
        wanted_settings.audio.mic_enabled = false;
        wanted_settings.audio.system_device = Some("Speakers".into());
        let wanted = engine_config(&wanted_settings, &support(), true).unwrap();
        assert!(replay::needs_restart(&current, &wanted));
        let live = live_part(&current, &wanted).unwrap();
        assert!(!live.audio.mic_enabled);
        // What waits for the restart stays as it is.
        assert_eq!(live.fps, current.fps);
        assert_eq!(live.audio.system_device, current.audio.system_device);
        assert!(!replay::needs_restart(&current, &live));
        assert_eq!(live_part(&live, &wanted), None);
    }

    #[test]
    fn buffer_off_means_no_engine() {
        let mut settings = Settings::default();
        settings.capture.buffer_enabled = false;
        assert!(engine_config(&settings, &support(), false).is_none());
        // A regular recording runs the engine anyway, without the buffer.
        let config = engine_config(&settings, &support(), true).unwrap();
        assert!(!config.buffer_enabled);
        assert_eq!(config.recording_prefix, "Recording");
    }

    #[test]
    fn missing_encoder_means_no_engine() {
        let mut settings = Settings::default();
        settings.capture.codec = kuroclip_core::settings::Codec::Hevc;
        assert!(engine_config(&settings, &support(), false).is_none());
    }

    #[test]
    fn config_follows_settings() {
        let mut settings = Settings::default();
        settings.capture.source = CaptureSource::Window;
        settings.audio.mic_volume = 150;
        let config = engine_config(&settings, &support(), false).unwrap();
        assert_eq!(config.encoder, "h264_nvenc");
        assert_eq!(config.source, CaptureChoice::ActiveGame);
        assert_eq!(config.bitrate, 20_000_000);
        assert!((config.audio.mic_gain - 1.5).abs() < 1e-6);
        assert_eq!(config.clip_prefix, "Clip");
    }

    #[test]
    fn volume_change_needs_no_restart_but_codec_does() {
        let settings = Settings::default();
        let a = engine_config(&settings, &support(), false).unwrap();
        let mut louder = settings.clone();
        louder.audio.system_volume = 50;
        louder.capture.buffer_seconds = 600;
        assert!(!replay::needs_restart(
            &a,
            &engine_config(&louder, &support(), false).unwrap()
        ));
        let mut faster = settings;
        faster.capture.fps = 30;
        assert!(replay::needs_restart(
            &a,
            &engine_config(&faster, &support(), false).unwrap()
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
