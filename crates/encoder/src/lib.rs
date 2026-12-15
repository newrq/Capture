//! Encoders for Kuroclip.
//!
//! Video: captured BGRA textures are converted to NV12 on the GPU (D3D11 video processor) and
//! handed to NVENC / AMF / QSV as D3D11 frames, so pictures never leave video memory. When an
//! encoder refuses D3D11 frames, the NV12 picture is read back and encoded from memory
//! (also the path of the `libopenh264` software fallback).

mod audio;
mod convert;
mod hw;
mod video;

pub use audio::{AudioEncoder, FRAME_SAMPLES, SAMPLE_RATE};
pub use video::{EncoderConfig, VideoEncoder};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum EncoderError {
    #[error("FFmpeg error: {0}")]
    Ffmpeg(#[from] ffmpeg_next::Error),
    #[error("media error: {0}")]
    Media(#[from] media::MediaError),
    #[error("Windows call failed: {0}")]
    Windows(#[from] windows_core::Error),
    #[error("the encoder {0} was not found")]
    NotFound(String),
    #[error("the GPU cannot convert video frames")]
    NoVideoProcessor,
    #[error("FFmpeg could not set up D3D11 frames (code {0})")]
    HwFrames(i32),
}

/// Bits per second for a quality's megabits at 1080p.
pub fn bitrate(mbps: u32) -> u64 {
    u64::from(mbps) * 1_000_000
}
