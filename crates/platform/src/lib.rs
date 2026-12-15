//! Thin Windows API wrappers for Kuroclip: disks, global hotkeys, sounds, the tray icon,
//! one running copy, starting with Windows and the display language.

mod autostart;
mod disk;
mod hotkey;
mod instance;
mod language;
mod listener;
mod motion;
pub mod overlay;
mod sound;
mod tray;

pub use autostart::{autostart_command, autostart_line, set_autostart};
pub use disk::{DiskInfo, disk_info, free_space, is_rotational};
pub use hotkey::{hotkey_taken, vk_of};
pub use instance::{InstanceGuard, claim_instance, instance_key};
pub use language::windows_is_russian;
pub use listener::{Callbacks, HotkeyListener};
pub use motion::animations_enabled;
pub use sound::play_chime;
pub use tray::{Tray, TrayEvent, TrayIcons, TrayTexts, wake_running};
pub mod updater;
