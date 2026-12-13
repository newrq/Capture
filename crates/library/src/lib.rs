//! Clip library: scans the clip folders, keeps the SQLite index and thumbnails up to date.

mod db;
mod item;
pub mod query;
pub mod scan;
mod service;

use std::path::PathBuf;

pub use db::Db;
pub use item::{Item, ItemId, Kind, MetaEdit, kind_of};
pub use scan::{FileEntry, ScanRoots};
pub use service::{Command, Config, Event, LibraryHandle, spawn};

/// Errors of the library index and its worker.
#[derive(Debug, thiserror::Error)]
pub enum LibraryError {
    #[error("library database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Media(#[from] media::MediaError),
    #[error("recycle bin error: {0}")]
    Trash(String),
    #[error("the file is no longer in the recycle bin: {}", .0.display())]
    NotInTrash(PathBuf),
    #[error("the library worker has stopped")]
    Stopped,
}
