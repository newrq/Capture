//! Thin Windows API wrappers for Capture: disks, global hotkeys, the "clip saved" sound.

mod disk;
mod hotkey;
mod listener;
mod sound;

pub use disk::{DiskInfo, disk_info, free_space, is_rotational};
pub use hotkey::{hotkey_taken, vk_of};
pub use listener::{Callbacks, HotkeyListener};
pub use sound::play_chime;
