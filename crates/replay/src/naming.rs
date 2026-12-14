//! File names for clips and screenshots: "<prefix> 2026-12-14 15-30-12.mp4", never clashing.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Local};

/// A free name in `dir`. `taken` lists names reserved by saves still in progress.
pub fn unique_path(
    dir: &Path,
    prefix: &str,
    extension: &str,
    now: DateTime<Local>,
    taken: &[PathBuf],
) -> PathBuf {
    let stamp = now.format("%Y-%m-%d %H-%M-%S");
    let free = |path: &Path| {
        !path.exists()
            && !taken.iter().any(|t| t == path)
            && !path
                .with_file_name(format!("{}.part", file_name(path)))
                .exists()
            && !crate::record::recording_path(path).exists()
    };
    let first = dir.join(format!("{prefix} {stamp}.{extension}"));
    if free(&first) {
        return first;
    }
    (2..)
        .map(|n| dir.join(format!("{prefix} {stamp} ({n}).{extension}")))
        .find(|p| free(p))
        .unwrap_or(first)
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use chrono::TimeZone;

    use super::*;

    fn at() -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, 14, 15, 30, 12).unwrap()
    }

    #[test]
    fn names_carry_the_time() {
        let dir = tempfile::tempdir().unwrap();
        let path = unique_path(dir.path(), "Clip", "mp4", at(), &[]);
        assert_eq!(path.file_name().unwrap(), "Clip 2026-12-14 15-30-12.mp4");
    }

    #[test]
    fn clashes_get_a_number() {
        let dir = tempfile::tempdir().unwrap();
        let first = unique_path(dir.path(), "Clip", "mp4", at(), &[]);
        std::fs::write(&first, b"x").unwrap();
        let second = unique_path(dir.path(), "Clip", "mp4", at(), &[]);
        assert_eq!(
            second.file_name().unwrap(),
            "Clip 2026-12-14 15-30-12 (2).mp4"
        );
        // A save still writing its .part file, and one only reserved, also count.
        std::fs::write(
            dir.path().join("Clip 2026-12-14 15-30-12 (2).mp4.part"),
            b"x",
        )
        .unwrap();
        let reserved = dir.path().join("Clip 2026-12-14 15-30-12 (3).mp4");
        let fourth = unique_path(dir.path(), "Clip", "mp4", at(), &[reserved]);
        assert_eq!(
            fourth.file_name().unwrap(),
            "Clip 2026-12-14 15-30-12 (4).mp4"
        );
    }
}
