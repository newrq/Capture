//! Shared types for Capture: settings, app paths and common errors.

pub mod hotkey;
pub mod paths;
pub mod settings;

pub use paths::AppPaths;
pub use settings::{Settings, SettingsError};
