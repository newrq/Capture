//! Clip playback for Kuroclip.
//!
//! A [`Player`] decodes one file on its own thread with FFmpeg: video frames become YUV 4:2:0
//! pictures for the UI to draw, audio tracks are mixed and played on the default output
//! device. Our clips carry "Game" and "Microphone" tracks; their volumes are set separately.

mod clock;
mod engine;
pub mod sound;
mod strip;
mod tracks;
mod video;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

pub use clock::Clock;
pub use strip::{Thumb, filmstrip};
pub use tracks::{Layout, layout_of, pick_tracks};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum PlayerError {
    #[error("FFmpeg error: {0}")]
    Ffmpeg(#[from] ffmpeg_next::Error),
    #[error("media error: {0}")]
    Media(#[from] media::MediaError),
    #[error("the file has no video")]
    NoVideo,
}

/// A decoded picture: YUV 4:2:0, planes without padding.
#[derive(Debug)]
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    /// Seconds from the start of the file.
    pub time: f64,
    pub y: Vec<u8>,
    pub u: Vec<u8>,
    pub v: Vec<u8>,
    /// BT.709 colours (HD), otherwise BT.601.
    pub bt709: bool,
    /// Full 0–255 range instead of TV range.
    pub full_range: bool,
}

/// What is known about the open file.
#[derive(Debug, Clone, PartialEq)]
pub struct Info {
    /// Seconds.
    pub duration: f64,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub layout: Layout,
}

/// Playback state for the UI.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Status {
    pub info: Option<Info>,
    /// Seconds.
    pub position: f64,
    pub playing: bool,
    /// Reached the end without looping.
    pub ended: bool,
    pub error: Option<String>,
}

/// How the player is used.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Options {
    /// Frames wider than this are scaled down (previews use small pictures).
    pub max_width: u32,
    /// Start playing right away.
    pub autoplay: bool,
    /// Start again from the beginning at the end (previews).
    pub repeat: bool,
    /// Volume of the game (or only) track and of the microphone, 1.0 = 100%.
    pub game_gain: f32,
    pub mic_gain: f32,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            max_width: 3840,
            autoplay: true,
            repeat: false,
            game_gain: 1.0,
            mic_gain: 1.0,
        }
    }
}

/// Commands to the playback thread.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Cmd {
    Play,
    Pause,
    Seek(f64),
    /// One frame forward (+1) or back (−1); pauses.
    Step(i32),
    Speed(f64),
    Gains(f32, f32),
    /// Play only inside this range, starting over at its end.
    Loop(Option<(f64, f64)>),
    Stop,
}

pub(crate) struct Shared {
    frame: Mutex<Option<Arc<VideoFrame>>>,
    frame_seq: AtomicU64,
    status: Mutex<Status>,
}

impl Shared {
    pub(crate) fn publish(&self, frame: Arc<VideoFrame>) {
        *self.frame.lock().unwrap_or_else(PoisonError::into_inner) = Some(frame);
        self.frame_seq.fetch_add(1, Ordering::Release);
    }

    pub(crate) fn status(&self, f: impl FnOnce(&mut Status)) {
        f(&mut self.status.lock().unwrap_or_else(PoisonError::into_inner));
    }
}

/// Plays one file until dropped.
pub struct Player {
    commands: Sender<Cmd>,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for Player {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Player").finish_non_exhaustive()
    }
}

impl Player {
    /// Opens `path` on a new thread; [`Player::status`] reports when it is ready.
    pub fn open(path: PathBuf, options: Options) -> Self {
        let (commands, inbox) = mpsc::channel();
        let shared = Arc::new(Shared {
            frame: Mutex::new(None),
            frame_seq: AtomicU64::new(0),
            status: Mutex::new(Status::default()),
        });
        let worker = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("player".into())
            .spawn(move || engine::run(&path, options, &inbox, &worker))
            .map_err(|err| {
                shared.status(|s| s.error = Some(err.to_string()));
            })
            .ok();
        Self {
            commands,
            shared,
            thread,
        }
    }

    pub fn status(&self) -> Status {
        self.shared
            .status
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// The newest picture and a number that changes with every new picture.
    pub fn frame(&self) -> (Option<Arc<VideoFrame>>, u64) {
        let frame = self
            .shared
            .frame
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        (frame, self.shared.frame_seq.load(Ordering::Acquire))
    }

    pub fn play(&self) {
        self.send(Cmd::Play);
    }

    pub fn pause(&self) {
        self.send(Cmd::Pause);
    }

    pub fn seek(&self, seconds: f64) {
        self.send(Cmd::Seek(seconds));
    }

    /// One frame forward (`+1`) or back (`-1`); playback pauses.
    pub fn step(&self, direction: i32) {
        self.send(Cmd::Step(direction.signum()));
    }

    pub fn set_speed(&self, speed: f64) {
        self.send(Cmd::Speed(speed));
    }

    pub fn set_gains(&self, game: f32, mic: f32) {
        self.send(Cmd::Gains(game, mic));
    }

    pub fn set_loop(&self, range: Option<(f64, f64)>) {
        self.send(Cmd::Loop(range));
    }

    fn send(&self, cmd: Cmd) {
        let _ = self.commands.send(cmd);
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.send(Cmd::Stop);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// When the file's timeline starts, in seconds (most files: 0).
pub fn file_start(input: &ffmpeg_next::format::context::Input) -> f64 {
    // SAFETY: reads a plain field of the open format context.
    let start = unsafe { (*input.as_ptr()).start_time };
    if start == ffmpeg_next::ffi::AV_NOPTS_VALUE {
        0.0
    } else {
        start as f64 / f64::from(ffmpeg_next::ffi::AV_TIME_BASE)
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use media::fixtures::{clip_luma, write_clip};

    use super::*;

    fn clip(dir: &std::path::Path) -> PathBuf {
        let path = dir.join("clip.mp4");
        write_clip(
            &path,
            3,
            320,
            180,
            30,
            &[("Mix", 300.0), ("Game", 440.0), ("Microphone", 880.0)],
        )
        .unwrap();
        path
    }

    fn wait(player: &Player, what: impl Fn(&Status) -> bool) -> Status {
        let start = Instant::now();
        loop {
            let status = player.status();
            assert!(status.error.is_none(), "{status:?}");
            if what(&status) {
                return status;
            }
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "timed out: {status:?}"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The frame number a picture shows, from its brightness (see `clip_luma`).
    fn frame_number(frame: &VideoFrame) -> i64 {
        let y = i64::from(frame.y[frame.y.len() / 2]);
        (0..90)
            .min_by_key(|&i| (i64::from(clip_luma(i)) - y).abs())
            .unwrap()
    }

    fn wait_frame(player: &Player, after_seq: u64) -> (Arc<VideoFrame>, u64) {
        let start = Instant::now();
        loop {
            if let (Some(frame), seq) = player.frame()
                && seq > after_seq
            {
                return (frame, seq);
            }
            assert!(start.elapsed() < Duration::from_secs(10), "no new frame");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn opens_our_clip_with_game_and_mic() {
        let dir = tempfile::tempdir().unwrap();
        let player = Player::open(
            clip(dir.path()),
            Options {
                autoplay: false,
                ..Options::default()
            },
        );
        let status = wait(&player, |s| s.info.is_some());
        let info = status.info.unwrap();
        assert_eq!((info.width, info.height), (320, 180));
        assert!((info.duration - 3.0).abs() < 0.1, "{}", info.duration);
        assert!((info.fps - 30.0).abs() < 0.01);
        assert!(matches!(info.layout, Layout::GameMic { game: 2, mic: 3 }));
        // Paused players still show the first picture.
        let (frame, _) = wait_frame(&player, 0);
        assert_eq!(frame_number(&frame), 0);
        assert!(!player.status().playing);
    }

    #[test]
    fn plays_and_reaches_the_end() {
        let dir = tempfile::tempdir().unwrap();
        let player = Player::open(clip(dir.path()), Options::default());
        wait(&player, |s| s.playing && s.position > 0.5);
        player.seek(2.5);
        let status = wait(&player, |s| s.ended);
        assert!(!status.playing);
        assert!((status.position - 3.0).abs() < 0.1);
    }

    #[test]
    fn seek_shows_the_right_frame_and_steps() {
        let dir = tempfile::tempdir().unwrap();
        let player = Player::open(
            clip(dir.path()),
            Options {
                autoplay: false,
                ..Options::default()
            },
        );
        let (_, seq) = wait_frame(&player, 0);
        player.seek(1.5);
        let (frame, seq) = wait_frame(&player, seq);
        assert_eq!(frame_number(&frame), 45);
        player.step(1);
        let (frame, seq) = wait_frame(&player, seq);
        assert_eq!(frame_number(&frame), 46);
        player.step(-1);
        let (frame, _) = wait_frame(&player, seq);
        assert_eq!(frame_number(&frame), 45);
        assert!(!player.status().playing);
    }

    #[test]
    fn loop_range_repeats() {
        let dir = tempfile::tempdir().unwrap();
        let player = Player::open(clip(dir.path()), Options::default());
        player.set_loop(Some((1.0, 1.4)));
        wait(&player, |s| s.playing && s.position > 1.2);
        // After the end of the range playback goes back to its start, not on to the end.
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(900) {
            let s = player.status();
            assert!(s.position < 1.5, "left the loop: {}", s.position);
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(player.status().playing);
    }

    #[test]
    fn small_previews_are_scaled_down() {
        let dir = tempfile::tempdir().unwrap();
        let player = Player::open(
            clip(dir.path()),
            Options {
                max_width: 160,
                ..Options::default()
            },
        );
        let (frame, _) = wait_frame(&player, 0);
        assert_eq!((frame.width, frame.height), (160, 90));
        assert_eq!(frame.u.len(), 80 * 45);
    }

    #[test]
    fn a_broken_file_reports_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("broken.mp4");
        std::fs::write(&path, b"not a video").unwrap();
        let player = Player::open(path, Options::default());
        let start = Instant::now();
        while player.status().error.is_none() {
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}
