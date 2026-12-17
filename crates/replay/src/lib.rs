//! Replay buffer for Kuroclip.
//!
//! The [`Engine`] captures the screen and sound on its own threads, keeps the last minutes as
//! segment files on disk ([`ring`]) and, on [`Command::SaveClip`], copies them into a clip file
//! without re-encoding ([`clip`]). [`Command::StartRecording`] writes everything from then on
//! into its own file until [`Command::StopRecording`].

pub mod clip;
mod engine;
mod naming;
mod record;
pub mod ring;
pub mod segment;
mod shot;
mod sound;
mod video;

use std::path::PathBuf;

pub use audio::NoiseConfig;
pub use engine::{Command, Engine, EngineEvent, Failure, FailureKind};
pub use kuroclip_core::settings::{CaptureMethod, Container, ImageFormat};
pub use record::{recording_path, recover_recordings};
pub use shot::screenshot_once;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum ReplayError {
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
    #[error("FFmpeg error: {0}")]
    Ffmpeg(#[from] ffmpeg_next::Error),
    #[error("media error: {0}")]
    Media(#[from] media::MediaError),
    #[error("capture error: {0}")]
    Capture(#[from] capture::CaptureError),
    #[error("encoder error: {0}")]
    Encoder(#[from] encoder::EncoderError),
    #[error("audio error: {0}")]
    Audio(#[from] audio::AudioError),
    #[error("the buffer has no video yet")]
    Empty,
    #[error("the buffer folder takes no writes, so the buffer holds nothing recent")]
    BufferStalled,
    #[error("the window to record is not open")]
    NoWindow,
}

/// What to record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureChoice {
    /// A monitor by device name; `None` (or an unplugged one) is the primary monitor.
    Monitor(Option<String>),
    /// A window of a program, found again by its executable and title.
    Window { exe: String, title: String },
    /// The fullscreen window in front; the primary monitor while there is none.
    ActiveGame,
}

/// Sound settings for the engine.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioConfig {
    /// Output device whose sound is recorded; `None` is the Windows default.
    pub system_device: Option<String>,
    pub system_gain: f32,
    pub mic_enabled: bool,
    pub mic_device: Option<String>,
    pub mic_gain: f32,
    pub noise: NoiseConfig,
}

/// Everything the engine needs; a change means restarting it.
#[derive(Debug, Clone, PartialEq)]
pub struct EngineConfig {
    pub source: CaptureChoice,
    /// With [`CaptureMethod::Dxgi`] monitors (and the active game's monitor) are duplicated;
    /// a chosen window always goes through WGC.
    pub method: CaptureMethod,
    /// FFmpeg video encoder name (from `media::probe_encoders`).
    pub encoder: String,
    pub fps: u32,
    /// Video bits per second for 1080p at 60 fps; the video thread scales it to the real
    /// picture size and frame rate (`kuroclip_core::settings::scaled_bitrate`).
    pub bitrate: u64,
    /// Whether the replay buffer keeps the last minutes; off, the engine runs only to record.
    pub buffer_enabled: bool,
    pub buffer_seconds: u32,
    pub buffer_dir: PathBuf,
    pub clips_dir: PathBuf,
    pub container: Container,
    pub screenshots_dir: PathBuf,
    pub screenshot_format: ImageFormat,
    /// File name starts, in the interface language ("Клип", "Запись", "Скриншот").
    pub clip_prefix: String,
    pub recording_prefix: String,
    pub screenshot_prefix: String,
    pub audio: AudioConfig,
    /// For [`CaptureChoice::ActiveGame`]: the game that was in front before the overlay panel
    /// took focus. Used only to pick the first target; never restarts a running engine.
    pub game_hint: Option<isize>,
}

/// Audio bitrates: the mix and game tracks are what people listen to; the mic is speech.
pub(crate) const MIX_BITRATE: usize = 192_000;
pub(crate) const GAME_BITRATE: usize = 160_000;
pub(crate) const MIC_BITRATE: usize = 96_000;

/// Whether going from `old` to `new` needs a new engine (and so a new, empty buffer).
/// Everything else is applied live with [`Engine::update`].
pub fn needs_restart(old: &EngineConfig, new: &EngineConfig) -> bool {
    old.source != new.source
        || old.method != new.method
        || old.encoder != new.encoder
        || old.fps != new.fps
        || old.bitrate != new.bitrate
        || old.buffer_dir != new.buffer_dir
        || old.audio.system_device != new.audio.system_device
}
