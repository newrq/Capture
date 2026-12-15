//! Where Kuroclip keeps its files on disk.

use std::path::{Path, PathBuf};

use directories::{BaseDirs, UserDirs};

const APP_DIR: &str = "Kuroclip";
/// The folder name from before the app was renamed to Kuroclip.
const LEGACY_APP_DIR: &str = "Capture";

/// Folders used by the app itself (settings, logs, caches).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    /// Roaming folder with `config.toml` and the library index.
    pub config_dir: PathBuf,
    /// Local folder with logs and caches.
    pub local_dir: PathBuf,
}

impl AppPaths {
    /// Resolves the standard per-user folders. Returns `None` if Windows does not report them.
    pub fn from_system() -> Option<Self> {
        let base = BaseDirs::new()?;
        Some(Self {
            config_dir: base.config_dir().join(APP_DIR),
            local_dir: base.data_local_dir().join(APP_DIR),
        })
    }

    /// Puts every folder under one root. Used by tests and portable runs.
    pub fn in_root(root: &Path) -> Self {
        Self {
            config_dir: root.join("config"),
            local_dir: root.join("local"),
        }
    }

    pub fn settings_file(&self) -> PathBuf {
        self.config_dir.join("config.toml")
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.local_dir.join("logs")
    }
}

/// Moves the folder the app used under its old name (`Capture`) to `dir`, so settings, the
/// library index and caches carry over after the rename. Does nothing when `dir` already
/// exists or there is no old folder next to it. Returns whether a folder was moved.
pub fn adopt_legacy_dir(dir: &Path) -> std::io::Result<bool> {
    let Some(parent) = dir.parent() else {
        return Ok(false);
    };
    let old = parent.join(LEGACY_APP_DIR);
    if dir.exists() || !old.is_dir() {
        return Ok(false);
    }
    std::fs::rename(&old, dir)?;
    Ok(true)
}

/// Default root for clips and screenshots: `Videos\Kuroclip`, or the current folder as a last resort.
pub fn default_media_root() -> PathBuf {
    UserDirs::new()
        .and_then(|dirs| dirs.video_dir().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
        .join(APP_DIR)
}

/// Checks that files can be created in `dir` (creating the folder if needed).
pub fn check_writable(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let probe = dir.join(format!(".kuroclip-write-test-{}", std::process::id()));
    std::fs::write(&probe, b"")?;
    std::fs::remove_file(&probe)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_live_inside_their_folders() {
        let paths = AppPaths::in_root(Path::new("root"));
        assert!(paths.settings_file().starts_with(&paths.config_dir));
        assert!(paths.logs_dir().starts_with(&paths.local_dir));
    }

    #[test]
    fn media_root_ends_with_app_folder() {
        assert!(default_media_root().ends_with(APP_DIR));
    }

    #[test]
    fn legacy_folder_moves_to_the_new_name() {
        let root = tempfile::tempdir().unwrap();
        let old = root.path().join(LEGACY_APP_DIR);
        std::fs::create_dir(&old).unwrap();
        std::fs::write(old.join("config.toml"), b"x").unwrap();
        let new = root.path().join(APP_DIR);
        assert!(adopt_legacy_dir(&new).unwrap());
        assert!(new.join("config.toml").is_file());
        assert!(!old.exists());
    }

    #[test]
    fn existing_new_folder_is_left_alone() {
        let root = tempfile::tempdir().unwrap();
        let old = root.path().join(LEGACY_APP_DIR);
        let new = root.path().join(APP_DIR);
        std::fs::create_dir(&old).unwrap();
        std::fs::create_dir(&new).unwrap();
        assert!(!adopt_legacy_dir(&new).unwrap());
        assert!(old.is_dir(), "the old folder is not touched");
        assert!(!adopt_legacy_dir(&root.path().join("none").join(APP_DIR)).unwrap());
    }

    #[test]
    fn temp_dir_is_writable() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("new folder");
        check_writable(&sub).unwrap();
        assert!(sub.is_dir());
        assert_eq!(
            std::fs::read_dir(&sub).unwrap().count(),
            0,
            "no probe file left"
        );
    }

    #[test]
    fn folder_under_a_file_is_not_writable() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("file");
        std::fs::write(&file, b"x").unwrap();
        assert!(check_writable(&file.join("sub")).is_err());
    }
}
