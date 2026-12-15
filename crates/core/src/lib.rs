//! Shared types for Kuroclip: settings, app paths and common errors.

pub mod hotkey;
pub mod paths;
pub mod settings;

pub use paths::{AppPaths, adopt_legacy_dir};
pub use settings::{Settings, SettingsError};
