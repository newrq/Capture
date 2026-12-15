//! Clip editing for Kuroclip: trimming (copy or frame-exact) and the "For Discord" export.
//!
//! Everything here is slow work for a background thread: it reports progress through a
//! callback and stops when the cancel flag is raised.

mod export;
mod mux;
mod plan;
mod trim;
mod video;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

pub use export::{ExportJob, export};
pub use plan::{ExportPlan, Quality, plan_export};
pub use trim::{trim_copy, trim_precise};

use thiserror::Error;

#[derive(Debug, Error)]
pub enum EditError {
    #[error("FFmpeg error: {0}")]
    Ffmpeg(#[from] ffmpeg_next::Error),
    #[error("media error: {0}")]
    Media(#[from] media::MediaError),
    #[error("player error: {0}")]
    Player(#[from] player::PlayerError),
    #[error("encoder error: {0}")]
    Encoder(#[from] encoder::EncoderError),
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
    #[error("the file has no video")]
    NoVideo,
    #[error("nothing to keep in this range")]
    EmptyRange,
    #[error("no H.264 encoder on this machine")]
    NoEncoder,
    #[error("cancelled")]
    Cancelled,
}

/// A part of a clip in seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Range {
    pub start: f64,
    pub end: f64,
}

impl Range {
    pub fn len(&self) -> f64 {
        (self.end - self.start).max(0.0)
    }

    pub fn is_empty(&self) -> bool {
        self.len() <= 0.0
    }
}

/// Progress and cancelling for a long job.
pub struct Job<'a> {
    /// Done share, 0.0–1.0.
    pub progress: &'a (dyn Fn(f32) + Sync),
    pub cancel: &'a AtomicBool,
}

impl Job<'_> {
    fn check(&self) -> Result<(), EditError> {
        if self.cancel.load(Ordering::Relaxed) {
            Err(EditError::Cancelled)
        } else {
            Ok(())
        }
    }
}

/// `name.part` next to `path`: the file appears under its real name only when complete.
pub(crate) fn part_path(path: &Path) -> std::path::PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    path.with_file_name(name)
}

/// Runs `write` into the `.part` file, then renames it; removes it on failure.
pub(crate) fn write_atomically(
    path: &Path,
    write: impl FnOnce(&Path) -> Result<(), EditError>,
) -> Result<(), EditError> {
    let part = part_path(path);
    match write(&part) {
        Ok(()) => {
            std::fs::rename(&part, path)?;
            Ok(())
        }
        Err(err) => {
            let _ = std::fs::remove_file(&part);
            Err(err)
        }
    }
}

/// The muxer name for a file extension (MP4 unless it is MKV).
pub(crate) fn muxer_for(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("mkv") => "matroska",
        Some("mov") => "mov",
        Some("webm") => "webm",
        _ => "mp4",
    }
}
