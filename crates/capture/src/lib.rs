//! Screen capture for Kuroclip: Windows Graphics Capture of a monitor or a window, or DXGI
//! Desktop Duplication of a monitor.
//!
//! Frames stay on the GPU: one D3D11 device ([`Gpu`]) is shared by capture and the encoder.

mod d3d;
mod duplication;
mod icon;
mod readback;
mod session;
mod targets;

pub use d3d::{Gpu, init_thread};
pub use icon::Icon;
pub use readback::{Bgra, read_bgra};
pub use session::{Frame, Session};
pub use targets::{
    MonitorInfo, Target, WindowInfo, active_game, find_window, game_window, monitors,
    window_monitor, windows,
};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum CaptureError {
    #[error("Windows call failed: {0}")]
    Windows(#[from] windows_core::Error),
    #[error("screen capture is not supported on this Windows version")]
    Unsupported,
    #[error("the monitor was not found")]
    NoMonitor,
    #[error("the window was not found")]
    NoWindow,
    #[error("no frame arrived in time")]
    NoFrame,
}
