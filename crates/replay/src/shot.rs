//! Screenshots: from the running engine, or a one-off capture when the buffer is off.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use capture::{Bgra, Gpu, Session, init_thread, read_bgra};
use media::ImageKind;

use crate::video::{initial_target, monitor_fallback};
use crate::{CaptureChoice, ImageFormat, ReplayError};

pub(crate) fn kind(format: ImageFormat) -> ImageKind {
    match format {
        ImageFormat::Png => ImageKind::Png,
        ImageFormat::Jpg => ImageKind::Jpg,
    }
}

pub(crate) fn save(picture: &Bgra, format: ImageFormat, path: &Path) -> Result<(), ReplayError> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    media::save_image(
        &picture.data,
        picture.width,
        picture.height,
        kind(format),
        path,
    )?;
    Ok(())
}

/// Captures one frame of `source` and saves it in `dir`. Blocks for up to a few seconds:
/// call it off the UI thread.
pub fn screenshot_once(
    source: &CaptureChoice,
    game_hint: Option<isize>,
    dir: &Path,
    format: ImageFormat,
    prefix: &str,
) -> Result<PathBuf, ReplayError> {
    init_thread();
    let gpu = Arc::new(Gpu::new()?);
    let target = initial_target(source, game_hint).ok_or(ReplayError::NoWindow)?;
    let session = match Session::start(Arc::clone(&gpu), &target) {
        Ok(session) => session,
        Err(capture::CaptureError::NoMonitor) => {
            Session::start(Arc::clone(&gpu), &monitor_fallback())?
        }
        Err(err) => return Err(err.into()),
    };
    let frame = session.wait_frame(Duration::from_secs(2))?;
    let picture = read_bgra(&gpu, &frame)?;
    let path = crate::naming::unique_path(
        dir,
        prefix,
        kind(format).extension(),
        chrono::Local::now(),
        &[],
    );
    save(&picture, format, &path)?;
    Ok(path)
}
