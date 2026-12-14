//! Thin Windows API wrappers for Capture: disks and global hotkeys.

mod disk;
mod hotkey;

pub use disk::{DiskInfo, disk_info, free_space, is_rotational};
pub use hotkey::{hotkey_taken, vk_of};
