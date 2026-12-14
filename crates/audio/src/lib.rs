//! Audio devices for Capture: lists WASAPI endpoints and watches for changes.

mod com;
mod devices;
mod watch;

pub use devices::{Device, Devices, Selection, list, select};
pub use watch::watch;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum AudioError {
    #[error("Windows audio call failed")]
    Windows(#[from] windows_core::Error),
    #[error("cannot start the device watcher thread")]
    Thread(#[from] std::io::Error),
}
