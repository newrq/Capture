//! The engine: starts the video and audio threads, writes their packets to the ring and
//! saves clips and screenshots on command.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use capture::Bgra;
use ffmpeg_next::{Packet, Rational};

use crate::clip::{StreamInfo, extension, save_clip};
use crate::naming::unique_path;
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
    ClipSaved(PathBuf),
    ScreenshotSaved(PathBuf),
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
        gpu_frames: bool,
    },
    AudioReady(Vec<StreamInfo>),
    VideoFailed(ReplayError),
    AudioFailed(ReplayError),
    WaitingForWindow,
    Shot(Bgra),
    ShotFailed(ReplayError),
    /// A save thread finished with this file name (successfully or not).
    Done(PathBuf),
}

/// A running engine. Dropping it stops recording and deletes the buffer.
pub struct Engine {
    to_engine: Sender<Msg>,
    thread: Option<JoinHandle<()>>,
}

impl Engine {
    /// Starts recording into the buffer. Events arrive on the returned receiver.
    pub fn start(config: EngineConfig) -> Result<(Self, Receiver<EngineEvent>), ReplayError> {
        media::init()?;
        let (to_engine, inbox) = mpsc::channel();
        let (events, event_rx) = mpsc::channel();
        let sender = to_engine.clone();
        let thread = std::thread::Builder::new()
            .name("capture-engine".into())
            .spawn(move || run(config, inbox, sender, events))?;
        Ok((
            Self {
                to_engine,
                thread: Some(thread),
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
    disk_failed: bool,
    live: Arc<Mutex<LiveAudio>>,
}

fn run(
    config: EngineConfig,
    inbox: Receiver<Msg>,
    to_engine: Sender<Msg>,
    events: Sender<EngineEvent>,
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
        disk_failed: false,
        live,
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
    state.ring.clear();
    tracing::info!("replay engine stopped");
}

impl State {
    fn handle(&mut self, msg: Msg) {
        match msg {
            Msg::Packet(stream, packet) => {
                if self.disk_failed {
                    return;
                }
                if let Err(err) = self.ring.write(stream, &packet) {
                    // Keep running: saving may work again once space is freed, but say it once.
                    self.disk_failed = true;
                    self.fail(FailureKind::Disk, &err);
                }
            }
            Msg::VideoReady {
                stream,
                width,
                height,
                gpu_frames,
            } => {
                let _ = self.events.send(EngineEvent::Started {
                    width,
                    height,
                    encoder: self.config.encoder.clone(),
                    gpu_frames,
                });
                self.video = Some(stream);
            }
            Msg::AudioReady(streams) => self.audio = Some(streams),
            Msg::VideoFailed(err) => self.fail(FailureKind::Video, &err),
            Msg::AudioFailed(err) => self.fail(FailureKind::Audio, &err),
            Msg::WaitingForWindow => {
                let _ = self.events.send(EngineEvent::WaitingForWindow);
            }
            Msg::Command(Command::SaveClip) => self.save_clip(),
            Msg::Command(Command::Screenshot) => {
                let _ = self.shots.send(VideoCmd::Screenshot);
            }
            Msg::Shot(picture) => self.save_shot(picture),
            Msg::ShotFailed(err) => self.fail(FailureKind::Screenshot, &err),
            Msg::Done(path) => self.reserved.retain(|p| *p != path),
            Msg::Update(config) => {
                self.ring.set_keep(config.buffer_seconds);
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

    fn save_clip(&mut self) {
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
        if let Err(err) = spawned {
            self.fail(FailureKind::SaveClip, &err);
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
        if let Err(err) = spawned {
            self.fail(FailureKind::Screenshot, &err);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::{AudioConfig, CaptureChoice, Container, ImageFormat, NoiseConfig};

    fn config(dir: &std::path::Path) -> EngineConfig {
        EngineConfig {
            source: CaptureChoice::Monitor(None),
            encoder: media::probe_encoders().h264.unwrap().into(),
            fps: 30,
            bitrate: 4_000_000,
            buffer_seconds: 5,
            buffer_dir: dir.join("buffer"),
            clips_dir: dir.join("clips"),
            container: Container::Mp4,
            screenshots_dir: dir.join("shots"),
            screenshot_format: ImageFormat::Png,
            clip_prefix: "Clip".into(),
            screenshot_prefix: "Shot".into(),
            audio: AudioConfig {
                system_device: None,
                system_gain: 1.0,
                mic_enabled: true,
                mic_device: None,
                mic_gain: 1.0,
                noise: NoiseConfig::from_settings(true, 100, 0, 300),
            },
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
}
