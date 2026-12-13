//! One clip or screenshot in the library.

use std::path::{Path, PathBuf};

pub type ItemId = i64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Video,
    Screenshot,
}

const VIDEO_EXT: [&str; 4] = ["mp4", "mkv", "mov", "webm"];
const IMAGE_EXT: [&str; 5] = ["png", "jpg", "jpeg", "webp", "bmp"];

/// Kind of a library file by its extension; `None` for files the library ignores.
pub fn kind_of(path: &Path) -> Option<Kind> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if VIDEO_EXT.contains(&ext.as_str()) {
        Some(Kind::Video)
    } else if IMAGE_EXT.contains(&ext.as_str()) {
        Some(Kind::Screenshot)
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub id: ItemId,
    pub path: PathBuf,
    pub kind: Kind,
    pub title: String,
    pub description: String,
    pub tags: Vec<String>,
    pub favorite: bool,
    pub duration_ms: Option<u64>,
    pub width: u32,
    pub height: u32,
    pub size: u64,
    pub modified_ms: i64,
    pub created_ms: i64,
    pub thumb: Option<PathBuf>,
    pub glow: Option<[[u8; 3]; 2]>,
}

/// What the user can change in the clip settings panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetaEdit {
    pub title: String,
    pub description: String,
    pub tags: Vec<String>,
    pub favorite: bool,
}
