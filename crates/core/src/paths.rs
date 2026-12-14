//! Where Capture keeps its files on disk.

use std::path::{Path, PathBuf};

use directories::{BaseDirs, UserDirs};

const APP_DIR: &str = "Capture";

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

/// Default root for clips and screenshots: `Videos\Capture`, or the current folder as a last resort.
pub fn default_media_root() -> PathBuf {
    UserDirs::new()
        .and_then(|dirs| dirs.video_dir().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
        .join(APP_DIR)
}

/// Checks that files can be created in `dir` (creating the folder if needed).
pub fn check_writable(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let probe = dir.join(format!(".capture-write-test-{}", std::process::id()));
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
