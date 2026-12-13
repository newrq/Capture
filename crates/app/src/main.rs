//! Capture: screen clips for games on Windows.

// Release builds have no console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod logging;
mod ui;

use anyhow::{Context, Result};
use capture_core::{AppPaths, Settings};

fn main() -> Result<()> {
    let paths = AppPaths::from_system().context("Windows did not report the user folders")?;
    let _log_guard = logging::init(&paths.logs_dir())?;
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "Capture starting");

    let settings = load_settings(&paths);
    let start = ui::StartView::from_args(std::env::args().skip(1));
    ui::run(paths, settings, start).context("the window stopped with an error")?;
    tracing::info!("Capture closed");
    Ok(())
}

/// Loads settings; a broken file is set aside so the defaults can be saved in its place.
fn load_settings(paths: &AppPaths) -> Settings {
    let file = paths.settings_file();
    match Settings::load(&file) {
        Ok(settings) => settings,
        Err(err) => {
            tracing::error!(error = %err, "settings could not be read, using defaults");
            let backup = file.with_extension("toml.broken");
            if let Err(err) = std::fs::rename(&file, &backup) {
                tracing::warn!(error = %err, "could not move the broken settings file aside");
            }
            Settings::default()
        }
    }
}
