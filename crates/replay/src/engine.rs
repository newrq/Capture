//! The engine: starts the video and audio threads, writes their packets to the ring and
//! saves clips and screenshots on command.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use capture::Bgra;
use ffmpeg_next::{Packet, Rational};

use crate::clip::{StreamInfo, extension, save_clip};
use crate::naming::unique_path;
use crate::record::Recording;
use crate::ring::Ring;
use crate::shot;
use crate::sound::{self, AudioJob, LiveAudio};
use crate::video::{self, VideoCmd, VideoJob};
use crate::{EngineConfig, ReplayError};

/// What the app can ask the engine to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    SaveClip,
    Screenshot,
    /// Starts a regular recording (as soon as the capture runs, if it is still starting).
    StartRecording,
    StopRecording,
}

/// Which step went wrong, so the interface can explain it in its own words.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    /// Capture or encoding could not start or stopped; the engine is not recording.
    Video,
    /// Sound could not be recorded; video goes on.
    Audio,
    /// The buffer folder cannot be written (disk full, removed drive).
    Disk,
    /// Nothing to save yet (the buffer is empty).
    NothingToSave,
    SaveClip,
    Screenshot,
    /// The recording file could not be written; what was written so far is kept.
    Recording,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub kind: FailureKind,
    /// Technical details for the log.
    pub detail: String,
}

/// What the engine reports back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineEvent {
    Started {
        width: u32,
        height: u32,
        encoder: String,
        gpu_frames: bool,
    },
    /// The chosen window is not open; recording starts when it appears.
    WaitingForWindow,
    /// Graphics card capture (DXGI) does not work here; Windows capture is used instead.
    DuplicationUnavailable,
    ClipSaved(PathBuf),
    ScreenshotSaved(PathBuf),
    /// The recording file is open; its name once it is done.
    RecordingStarted(PathBuf),
    /// The recording ended (on command, on engine stop or when capture failed).
    /// `None`: it stopped before any video was written, so there is no file.
    RecordingSaved(Option<PathBuf>),
    Failed(Failure),
}

/// Messages to the engine thread.
pub(crate) enum Msg {
    Command(Command),
    Stop,
    Update(Box<EngineConfig>),
    Packet(u8, Packet),
    VideoReady {
        stream: StreamInfo,
        width: u32,
        height: u32,
        /// The encoder that opened (it may differ from the one asked for).
        encoder: String,
        gpu_frames: bool,
    },
    AudioReady(Vec<StreamInfo>),
    VideoFailed(ReplayError),
    AudioFailed(ReplayError),
    WaitingForWindow,
    DuplicationUnavailable,
    Shot(Bgra),
    ShotFailed(ReplayError),
    /// A save thread finished with this file name (successfully or not).
    Done(PathBuf),
}

/// A running engine. Dropping it stops recording and deletes the buffer.
pub struct Engine {
    to_engine: Sender<Msg>,
    thread: Option<JoinHandle<()>>,
    mic_peak: Arc<AtomicU32>,
}

impl Engine {
    /// Starts recording into the buffer. Events arrive on the returned receiver.
    pub fn start(config: EngineConfig) -> Result<(Self, Receiver<EngineEvent>), ReplayError> {
        media::init()?;
        let (to_engine, inbox) = mpsc::channel();
        let (events, event_rx) = mpsc::channel();
        let sender = to_engine.clone();
        let mic_peak = Arc::new(AtomicU32::new(0));
        let peak = Arc::clone(&mic_peak);
        let thread = std::thread::Builder::new()
            .name("capture-engine".into())
            .spawn(move || run(config, inbox, sender, events, peak))?;
        Ok((
            Self {
                to_engine,
                thread: Some(thread),
                mic_peak,
            },
            event_rx,
        ))
    }

    /// Applies settings that need no restart (see [`needs_restart`]).
    pub fn update(&self, config: EngineConfig) {
        let _ = self.to_engine.send(Msg::Update(Box::new(config)));
    }

    pub fn send(&self, command: Command) {
        let _ = self.to_engine.send(Msg::Command(command));
    }

    /// The microphone level going into the recording, 0..1 (0 while the mic is off or missing).
    pub fn mic_level(&self) -> f32 {
        f32::from_bits(self.mic_peak.load(Ordering::Relaxed))
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.to_engine.send(Msg::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

struct State {
    config: EngineConfig,
    ring: Ring,
    video: Option<StreamInfo>,
    audio: Option<Vec<StreamInfo>>,
    /// Names of files still being written by save threads.
    reserved: Vec<PathBuf>,
    to_engine: Sender<Msg>,
    events: Sender<EngineEvent>,
    shots: Sender<VideoCmd>,
    /// The buffer folder refused a write (disk full, drive gone): the buffer pauses and tries
    /// again at this time. Until then a clip would hold old pictures, so none is saved.
    disk_trouble: Option<Instant>,
    /// The video thread stopped: no new pictures come, the buffer is dropped.
    video_failed: bool,
    /// Save threads, waited for before the buffer is deleted at the end.
    saves: Vec<JoinHandle<()>>,
    live: Arc<Mutex<LiveAudio>>,
    recording: Option<Recording>,
    /// A recording was asked for before the streams were known.
    record_wanted: bool,
    audio_failed: bool,
}

/// How long the buffer waits before trying the folder again after a failed write.
const DISK_RETRY: Duration = Duration::from_secs(5);

fn run(
    config: EngineConfig,
    inbox: Receiver<Msg>,
    to_engine: Sender<Msg>,
    events: Sender<EngineEvent>,
    mic_peak: Arc<AtomicU32>,
) {
    // Leftovers of a crashed run may be thousands of files: removed here, not on the UI thread.
    let ring = match Ring::new(
        &config.buffer_dir,
        config.buffer_seconds,
        Rational(1, config.fps.max(1) as i32),
    ) {
        Ok(ring) => ring,
        Err(err) => {
            tracing::error!(error = %err, "the buffer folder cannot be used");
            let _ = events.send(EngineEvent::Failed(Failure {
                kind: FailureKind::Disk,
                detail: err.to_string(),
            }));
            return;
        }
    };
    let stop = Arc::new(AtomicBool::new(false));
    let origin = audio::now_100ns();
    let (shots, shot_rx) = mpsc::channel();
    let live = Arc::new(Mutex::new(LiveAudio::of(&config.audio)));
    let video_job = VideoJob {
        source: config.source.clone(),
        method: config.method,
        game_hint: config.game_hint,
        encoder: config.encoder.clone(),
        fps: config.fps,
        bitrate: config.bitrate,
        origin,
        stop: Arc::clone(&stop),
        commands: shot_rx,
        out: to_engine.clone(),
    };
    let audio_job = AudioJob {
        live: Arc::clone(&live),
        mic_peak,
        config: config.audio.clone(),
        origin,
        stop: Arc::clone(&stop),
        out: to_engine.clone(),
    };
    let workers: Vec<JoinHandle<()>> = [
        std::thread::Builder::new()
            .name("capture-video".into())
            .spawn(move || video::run(video_job)),
        std::thread::Builder::new()
            .name("capture-audio".into())
            .spawn(move || sound::run(audio_job)),
    ]
    .into_iter()
    .filter_map(|spawned| {
        spawned
            .map_err(|err| tracing::error!(error = %err, "cannot start a capture thread"))
            .ok()
    })
    .collect();

    let mut state = State {
        config,
        ring,
        video: None,
        audio: None,
        reserved: Vec::new(),
        to_engine,
        events,
        shots,
        disk_trouble: None,
        video_failed: false,
        saves: Vec::new(),
        live,
        recording: None,
        record_wanted: false,
        audio_failed: false,
    };
    tracing::info!(
        buffer_seconds = state.config.buffer_seconds,
        "replay engine started"
    );
    while let Ok(msg) = inbox.recv() {
        if matches!(msg, Msg::Stop) {
            break;
        }
        state.handle(msg);
    }
    stop.store(true, Ordering::Relaxed);
    for worker in workers {
        let _ = worker.join();
    }
    state.stop_recording();
    // A clip still being saved reads the segments: it finishes before they go.
    for save in state.saves.drain(..) {
        let _ = save.join();
    }
    state.ring.clear();
    tracing::info!("replay engine stopped");
}

impl State {
    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Packet(stream, packet) => {
                if let Some(recording) = self.recording.as_mut()
                    && let Err(err) = recording.write(stream, &packet)
                {
                    self.fail(FailureKind::Recording, &err);
                    self.stop_recording();
                }
                if !self.config.buffer_enabled || self.video_failed {
                    return;
                }
                if self
                    .disk_trouble
                    .is_some_and(|retry| Instant::now() < retry)
                {
                    return;
                }
                match self.ring.write(stream, &packet) {
                    Ok(()) => {
                        if self.ring.is_writing() && self.disk_trouble.take().is_some() {
                            tracing::info!("the buffer folder takes writes again");
                        }
                    }
                    Err(err) => {
                        // The segment being written ends here; a new one starts at a keyframe
                        // once the folder takes writes again. One message per spell of trouble.
                        self.ring.abandon_current();
                        if self.disk_trouble.is_none() {
                            self.fail(FailureKind::Disk, &err);
                        }
                        self.disk_trouble = Some(Instant::now() + DISK_RETRY);
                    }
                }
            }
            Msg::VideoReady {
                stream,
                width,
                height,
                encoder,
                gpu_frames,
            } => {
                let _ = self.events.send(EngineEvent::Started {
                    width,
                    height,
                    encoder,
                    gpu_frames,
                });
                self.video = Some(stream);
                self.try_start_recording();
            }
            Msg::AudioReady(streams) => {
                self.audio = Some(streams);
                self.try_start_recording();
            }
            Msg::VideoFailed(err) => {
                self.fail(FailureKind::Video, &err);
                // No more video will come: what was recorded is saved. The buffer goes: it
                // would only age, and a clip from it would show long-gone pictures.
                self.video_failed = true;
                self.ring.clear();
                self.record_wanted = false;
                self.stop_recording();
            }
            Msg::AudioFailed(err) => {
                self.fail(FailureKind::Audio, &err);
                self.audio_failed = true;
                self.try_start_recording();
            }
            Msg::WaitingForWindow => {
                let _ = self.events.send(EngineEvent::WaitingForWindow);
            }
            Msg::DuplicationUnavailable => {
                let _ = self.events.send(EngineEvent::DuplicationUnavailable);
            }
            Msg::Command(Command::SaveClip) => self.save_clip(),
            Msg::Command(Command::Screenshot) => {
                let _ = self.shots.send(VideoCmd::Screenshot);
            }
            Msg::Command(Command::StartRecording) => {
                self.record_wanted = true;
                self.try_start_recording();
            }
            Msg::Command(Command::StopRecording) => {
                if self.recording.is_none() && self.record_wanted {
                    // Stopped before it began: nothing was written.
                    let _ = self.events.send(EngineEvent::RecordingSaved(None));
                }
                self.record_wanted = false;
                self.stop_recording();
            }
            Msg::Shot(picture) => self.save_shot(picture),
            Msg::ShotFailed(err) => self.fail(FailureKind::Screenshot, &err),
            Msg::Done(path) => {
                self.reserved.retain(|p| *p != path);
                self.saves.retain(|save| !save.is_finished());
                // Segments dropped while the clip was being saved from them can go now.
                self.ring.collect();
            }
            Msg::Update(config) => {
                self.ring.set_keep(config.buffer_seconds);
                if self.config.buffer_enabled && !config.buffer_enabled {
                    self.ring.clear();
                }
                *self.live.lock().unwrap_or_else(PoisonError::into_inner) =
                    LiveAudio::of(&config.audio);
                self.config = *config;
            }
            Msg::Stop => {}
        }
    }

    fn fail(&self, kind: FailureKind, err: &dyn std::fmt::Display) {
        tracing::warn!(?kind, error = %err, "capture engine problem");
        let _ = self.events.send(EngineEvent::Failed(Failure {
            kind,
            detail: err.to_string(),
        }));
    }

    /// Opens the recording file once the streams are known.
    fn try_start_recording(&mut self) {
        if !self.record_wanted || self.recording.is_some() {
            return;
        }
        let Some(video) = &self.video else { return };
        let audio = match (&self.audio, self.audio_failed) {
            (Some(audio), _) => audio.clone(),
            (None, true) => Vec::new(),
            (None, false) => return,
        };
        self.record_wanted = false;
        let streams: Vec<StreamInfo> = std::iter::once(video.clone()).chain(audio).collect();
        let container = self.config.container;
        let path = unique_path(
            &self.config.clips_dir,
            &self.config.recording_prefix,
            extension(container),
            chrono::Local::now(),
            &self.reserved,
        );
        match Recording::start(streams, path, container) {
            Ok(recording) => {
                tracing::info!(path = %recording.path().display(), "recording started");
                self.reserved.push(recording.path().to_path_buf());
                let _ = self.events.send(EngineEvent::RecordingStarted(
                    recording.path().to_path_buf(),
                ));
                self.recording = Some(recording);
            }
            Err(err) => {
                self.fail(FailureKind::Recording, &err);
                let _ = self.events.send(EngineEvent::RecordingSaved(None));
            }
        }
    }

    /// Closes the recording file, if one is open, and reports it.
    fn stop_recording(&mut self) {
        let Some(recording) = self.recording.take() else {
            return;
        };
        let path = recording.path().to_path_buf();
        let seconds = recording.seconds();
        self.reserved.retain(|p| *p != path);
        let saved = match recording.finish() {
            Ok(saved) => saved,
            Err(err) => {
                self.fail(FailureKind::Recording, &err);
                None
            }
        };
        tracing::info!(seconds, saved = saved.is_some(), "recording stopped");
        let _ = self.events.send(EngineEvent::RecordingSaved(saved));
    }

    fn save_clip(&mut self) {
        if self.video_failed {
            self.fail(FailureKind::NothingToSave, &ReplayError::Empty);
            return;
        }
        if self.disk_trouble.is_some() {
            self.fail(FailureKind::Disk, &ReplayError::BufferStalled);
            return;
        }
        let (Some(video), Some(audio)) = (&self.video, &self.audio) else {
            self.fail(FailureKind::NothingToSave, &ReplayError::Empty);
            return;
        };
        let snapshot = match self.ring.snapshot(self.config.buffer_seconds) {
            Ok(Some(snapshot)) => snapshot,
            Ok(None) => {
                self.fail(FailureKind::NothingToSave, &ReplayError::Empty);
                return;
            }
            Err(err) => {
                self.fail(FailureKind::SaveClip, &err);
                return;
            }
        };
        let streams: Vec<StreamInfo> = std::iter::once(video.clone())
            .chain(audio.iter().cloned())
            .collect();
        let container = self.config.container;
        let dir = self.config.clips_dir.clone();
        let path = unique_path(
            &dir,
            &self.config.clip_prefix,
            extension(container),
            chrono::Local::now(),
            &self.reserved,
        );
        self.reserved.push(path.clone());
        let (events, to_engine) = (self.events.clone(), self.to_engine.clone());
        let spawned = std::thread::Builder::new()
            .name("save-clip".into())
            .spawn(move || {
                let result = std::fs::create_dir_all(&dir)
                    .map_err(ReplayError::from)
                    .and_then(|()| save_clip(&streams, &snapshot, &path, container));
                drop(snapshot);
                let event = match result {
                    Ok(()) => {
                        tracing::info!(path = %path.display(), "clip saved");
                        EngineEvent::ClipSaved(path.clone())
                    }
                    Err(err) => {
                        tracing::warn!(error = %err, "clip was not saved");
                        EngineEvent::Failed(Failure {
                            kind: FailureKind::SaveClip,
                            detail: err.to_string(),
                        })
                    }
                };
                let _ = events.send(event);
                let _ = to_engine.send(Msg::Done(path));
            });
        match spawned {
            Ok(save) => self.saves.push(save),
            Err(err) => self.fail(FailureKind::SaveClip, &err),
        }
    }

    fn save_shot(&mut self, picture: Bgra) {
        let format = self.config.screenshot_format;
        let path = unique_path(
            &self.config.screenshots_dir,
            &self.config.screenshot_prefix,
            shot::kind(format).extension(),
            chrono::Local::now(),
            &self.reserved,
        );
        self.reserved.push(path.clone());
        let (events, to_engine) = (self.events.clone(), self.to_engine.clone());
        let spawned = std::thread::Builder::new()
            .name("save-screenshot".into())
            .spawn(move || {
                let event = match shot::save(&picture, format, &path) {
                    Ok(()) => EngineEvent::ScreenshotSaved(path.clone()),
                    Err(err) => EngineEvent::Failed(Failure {
                        kind: FailureKind::Screenshot,
                        detail: err.to_string(),
                    }),
                };
                let _ = events.send(event);
                let _ = to_engine.send(Msg::Done(path));
            });
        match spawned {
            Ok(save) => self.saves.push(save),
            Err(err) => self.fail(FailureKind::Screenshot, &err),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::{AudioConfig, CaptureChoice, CaptureMethod, Container, ImageFormat, NoiseConfig};

    fn config(dir: &std::path::Path) -> EngineConfig {
        EngineConfig {
            source: CaptureChoice::Monitor(None),
            method: CaptureMethod::Wgc,
            encoder: media::probe_encoders().h264.unwrap().into(),
            fps: 30,
            bitrate: 4_000_000,
            buffer_enabled: true,
            buffer_seconds: 5,
            buffer_dir: dir.join("buffer"),
            clips_dir: dir.join("clips"),
            container: Container::Mp4,
            screenshots_dir: dir.join("shots"),
            screenshot_format: ImageFormat::Png,
            clip_prefix: "Clip".into(),
            recording_prefix: "Recording".into(),
            screenshot_prefix: "Shot".into(),
            audio: AudioConfig {
                system_device: None,
                system_gain: 1.0,
                mic_enabled: true,
                mic_device: None,
                mic_gain: 1.0,
                noise: NoiseConfig::from_settings(true, 100, 0, 300),
            },
            game_hint: None,
        }
    }

    fn wait_for(
        events: &Receiver<EngineEvent>,
        what: impl Fn(&EngineEvent) -> bool,
    ) -> EngineEvent {
        loop {
            let event = events.recv_timeout(Duration::from_secs(20)).unwrap();
            if what(&event) {
                return event;
            }
            assert!(
                !matches!(&event, EngineEvent::Failed(f) if f.kind != FailureKind::Audio),
                "{event:?}"
            );
        }
    }

    #[test]
    fn mic_changes_do_not_restart_the_engine() {
        let dir = tempfile::tempdir().unwrap();
        let old = config(dir.path());
        let mut off = old.clone();
        off.audio.mic_enabled = !old.audio.mic_enabled;
        assert!(!crate::needs_restart(&old, &off));
        let mut other = old.clone();
        other.audio.mic_device = Some("Other mic".into());
        assert!(!crate::needs_restart(&old, &other));
        let mut speakers = old.clone();
        speakers.audio.system_device = Some("Speakers".into());
        assert!(crate::needs_restart(&old, &speakers));
        let mut hinted = old.clone();
        hinted.game_hint = Some(42);
        assert!(!crate::needs_restart(&old, &hinted));
        let mut dxgi = old.clone();
        dxgi.method = CaptureMethod::Dxgi;
        assert!(crate::needs_restart(&old, &dxgi));
    }

    /// With the buffer off the engine records only on command; stopping the engine saves the file.
    #[test]
    fn records_without_the_buffer() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = config(dir.path());
        config.buffer_enabled = false;
        config.container = Container::Mkv;
        let (engine, events) = Engine::start(config).unwrap();
        // Asked before the capture runs: it starts once the streams are known.
        engine.send(Command::StartRecording);
        let EngineEvent::RecordingStarted(path) =
            wait_for(&events, |e| matches!(e, EngineEvent::RecordingStarted(_)))
        else {
            unreachable!()
        };
        assert!(crate::recording_path(&path).exists());
        std::thread::sleep(Duration::from_secs(3));
        engine.send(Command::SaveClip);
        assert!(matches!(
            wait_for(&events, |e| matches!(e, EngineEvent::Failed(_))),
            EngineEvent::Failed(Failure {
                kind: FailureKind::NothingToSave,
                ..
            })
        ));
        drop(engine);
        let saved = events
            .iter()
            .find_map(|e| match e {
                EngineEvent::RecordingSaved(saved) => Some(saved),
                _ => None,
            })
            .unwrap();
        assert_eq!(saved.as_ref(), Some(&path));
        let input = ffmpeg_next::format::input(&path).unwrap();
        assert_eq!(input.streams().count(), 4);
        let seconds = input.duration() as f64 / 1_000_000.0;
        assert!((1.5..=4.5).contains(&seconds), "recording is {seconds} s");
        assert_eq!(
            std::fs::read_dir(dir.path().join("buffer"))
                .unwrap()
                .count(),
            0
        );
    }

    #[test]
    fn records_and_saves_a_clip_and_a_screenshot() {
        let dir = tempfile::tempdir().unwrap();
        let (engine, events) = Engine::start(config(dir.path())).unwrap();
        wait_for(&events, |e| matches!(e, EngineEvent::Started { .. }));
        std::thread::sleep(Duration::from_secs(4));
        engine.send(Command::SaveClip);
        engine.send(Command::SaveClip);
        engine.send(Command::Screenshot);
        let mut clips = Vec::new();
        let mut shot = None;
        while clips.len() < 2 || shot.is_none() {
            match wait_for(&events, |e| {
                matches!(
                    e,
                    EngineEvent::ClipSaved(_) | EngineEvent::ScreenshotSaved(_)
                )
            }) {
                EngineEvent::ClipSaved(path) => clips.push(path),
                EngineEvent::ScreenshotSaved(path) => shot = Some(path),
                _ => {}
            }
        }
        assert_ne!(clips[0], clips[1]);
        for clip in &clips {
            let input = ffmpeg_next::format::input(clip).unwrap();
            assert_eq!(input.streams().count(), 4);
            let seconds = input.duration() as f64 / 1_000_000.0;
            assert!((2.5..=5.5).contains(&seconds), "clip is {seconds} s");
        }
        assert_eq!(
            media::probe(&shot.unwrap()).unwrap().kind,
            media::MediaKind::Image
        );
        drop(engine);
        // Stopping deletes the buffer segments.
        assert_eq!(
            std::fs::read_dir(dir.path().join("buffer"))
                .unwrap()
                .count(),
            0
        );
    }

    /// Graphics card capture records a still desktop too: frames come only on changes.
    #[test]
    fn records_a_clip_with_graphics_card_capture() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = config(dir.path());
        config.method = CaptureMethod::Dxgi;
        let (engine, events) = Engine::start(config).unwrap();
        wait_for(&events, |e| matches!(e, EngineEvent::Started { .. }));
        std::thread::sleep(Duration::from_secs(3));
        engine.send(Command::SaveClip);
        let EngineEvent::ClipSaved(clip) =
            wait_for(&events, |e| matches!(e, EngineEvent::ClipSaved(_)))
        else {
            unreachable!()
        };
        let input = ffmpeg_next::format::input(&clip).unwrap();
        let seconds = input.duration() as f64 / 1_000_000.0;
        assert!((1.5..=4.5).contains(&seconds), "clip is {seconds} s");
        drop(engine);
        // Stopping deletes the buffer segments.
        assert_eq!(
            std::fs::read_dir(dir.path().join("buffer"))
                .unwrap()
                .count(),
            0
        );
    }
}
