//! Kuroclip: screen clips for games on Windows.

// Release builds have no console window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod icon_art;
mod logging;
mod ui;

use anyhow::{Context, Result};
use kuroclip_core::{AppPaths, Settings};

/// Must match `AppMutex` in `installer/kuroclip.iss`.
const INSTALLER_MUTEX: &str = "KuroclipAppRunning";

fn main() -> Result<()> {
    // `--data-dir=PATH` keeps settings, the library index and logs in one folder (manual tests).
    let data_dir = std::env::args().skip(1).find_map(|arg| {
        arg.strip_prefix("--data-dir=")
            .map(std::path::PathBuf::from)
    });
    let test_data = data_dir.is_some();
    let paths = match data_dir {
        Some(root) => AppPaths::in_root(&root),
        None => AppPaths::from_system().context("Windows did not report the user folders")?,
    };
    // The app used to be called Capture: take over its folders before anything creates new ones.
    let adopted: Vec<_> = if test_data {
        Vec::new()
    } else {
        [&paths.config_dir, &paths.local_dir]
            .into_iter()
            .map(|dir| (dir.clone(), kuroclip_core::adopt_legacy_dir(dir)))
            .collect()
    };
    let _log_guard = logging::init(&paths.logs_dir())?;
    for (dir, result) in adopted {
        match result {
            Ok(true) => {
                tracing::info!(dir = %dir.display(), "moved the folder from the old app name")
            }
            Ok(false) => {}
            Err(err) => {
                tracing::warn!(dir = %dir.display(), error = %err, "old app folder not moved")
            }
        }
    }

    // One copy per data folder: a second launch shows the running window and exits.
    let instance_key = platform::instance_key("Kuroclip", &paths.config_dir);
    let Some(_instance) = platform::claim_instance(&instance_key) else {
        let woke = platform::wake_running(&instance_key);
        tracing::info!(woke, "Kuroclip is already running");
        return Ok(());
    };
    // A fixed name for the installer (`AppMutex`): it asks to close Kuroclip before updating.
    let _running = platform::claim_instance(INSTALLER_MUTEX);
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "Kuroclip starting");

    // Without FFmpeg the library still lists files, just without thumbnails and durations.
    if let Err(err) = media::init() {
        tracing::error!(error = %err, "FFmpeg could not start");
    }
    let settings = load_settings(&paths);
    let start = ui::StartView::from_args(std::env::args().skip(1));
    let launch = ui::Launch {
        instance_key,
        // Only an installed (release) build registers itself to start with Windows.
        manage_autostart: !cfg!(debug_assertions) && !test_data,
    };
    ui::run(paths, settings, start, launch).context("the window stopped with an error")?;
    tracing::info!("Kuroclip closed");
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
