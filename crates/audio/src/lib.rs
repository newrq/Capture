//! Audio for Kuroclip: WASAPI devices and capture, microphone noise suppression, track mixing.

mod capture;
mod com;
mod devices;
pub mod mixer;
mod monitor;
pub mod noise;
mod watch;

pub use capture::{AudioCapture, AudioPlayer, Source, now_100ns};
pub use devices::{Device, Devices, Selection, list, select};
pub use monitor::MicTest;
pub use noise::{Denoiser, Levels, NoiseConfig};
pub use watch::watch;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum AudioError {
    #[error("Windows audio call failed: {0}")]
    Windows(#[from] windows_core::Error),
    #[error("cannot start the device watcher thread")]
    Thread(#[from] std::io::Error),
}
