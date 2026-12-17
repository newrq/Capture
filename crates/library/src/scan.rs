//! Listing the clip folders and matching the files against the index.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::db::path_key;
use crate::{Item, ItemId, Kind, kind_of};

/// Folders the library reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScanRoots {
    pub clips: PathBuf,
    pub screenshots: PathBuf,
    /// Folders inside the roots that never hold library files (buffer, exports).
    pub exclude: Vec<PathBuf>,
}

/// Extensions of the app's own working files: buffer segments, clips and recordings still
/// being written, pictures being saved. Their changes never change the library.
const WORKING_FILES: [&str; 4] = ["bin", "part", "rec", "tmp"];

impl ScanRoots {
    /// The excluded folders as path keys, without any that is a library folder or holds
    /// one: a Discord or buffer folder set to the clips folder (or above it) hid the whole
    /// library.
    fn exclusions(&self) -> Vec<String> {
        let roots = [path_key(&self.clips), path_key(&self.screenshots)];
        self.exclude
            .iter()
            .map(|p| path_key(p))
            .filter(|ex| {
                !roots
                    .iter()
                    .any(|root| is_under_any(root, std::slice::from_ref(ex)))
            })
            .collect()
    }

    /// Whether a change at `path` can matter to the library. A running replay buffer writes
    /// a new segment every second, and each change used to rescan the whole library.
    pub(crate) fn concerns(&self, path: &Path) -> bool {
        let working = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| WORKING_FILES.iter().any(|w| ext.eq_ignore_ascii_case(w)));
        let key = path_key(path);
        !working && !is_under_any(&key, &self.exclusions()) && !in_hidden_folder(&key, self)
    }
}

/// Files on disk plus the roots that could not be read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Listing {
    pub files: Vec<FileEntry>,
    pub missing_roots: Vec<PathBuf>,
}

/// What changed between the index and the disk.
#[derive(Debug, Default, PartialEq)]
pub struct Diff {
    pub added: Vec<FileEntry>,
    pub changed: Vec<(ItemId, FileEntry)>,
    pub moved: Vec<(ItemId, FileEntry)>,
    pub gone: Vec<ItemId>,
}

impl Diff {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty()
            && self.changed.is_empty()
            && self.moved.is_empty()
            && self.gone.is_empty()
    }
}

/// A media file found on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    pub path: PathBuf,
    pub kind: Kind,
    pub size: u64,
    /// Milliseconds since the UNIX epoch.
    pub modified_ms: i64,
    /// Milliseconds since the UNIX epoch.
    pub created_ms: i64,
}

/// Lists media files in both roots and their subfolders, each file once.
pub fn list_files(roots: &ScanRoots) -> Listing {
    let exclude = roots.exclusions();
    let mut seen = HashSet::new();
    let mut listing = Listing::default();
    for root in [&roots.clips, &roots.screenshots] {
        if !root.is_dir() {
            listing.missing_roots.push(root.clone());
            continue;
        }
        walk(root, &exclude, &mut seen, &mut listing.files);
    }
    listing
}

fn walk(dir: &Path, exclude: &[String], seen: &mut HashSet<String>, out: &mut Vec<FileEntry>) {
    if is_under_any(&path_key(dir), exclude) {
        return;
    }
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) => {
            tracing::warn!(error = %err, path = %dir.display(), "cannot read folder");
            return;
        }
    };
    for entry in entries.flatten() {
        let path = entry.path();
        // `file_type` does not follow links, so linked folders are not walked twice.
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            if is_hidden(&path) {
                continue;
            }
            walk(&path, exclude, seen, out);
            continue;
        }
        let Some(kind) = kind_of(&path) else { continue };
        if !seen.insert(path_key(&path)) {
            continue;
        }
        let Ok(meta) = entry.metadata() else { continue };
        let modified_ms = meta.modified().map_or(0, millis);
        out.push(FileEntry {
            path,
            kind,
            size: meta.len(),
            modified_ms,
            created_ms: meta.created().map_or(modified_ms, millis),
        });
    }
}

/// Whether a file belongs to the current library folders.
pub(crate) fn in_roots(path: &Path, roots: &ScanRoots) -> bool {
    let key = path_key(path);
    let inside = is_under_any(
        &key,
        &[path_key(&roots.clips), path_key(&roots.screenshots)],
    );
    inside && !is_under_any(&key, &roots.exclusions()) && !in_hidden_folder(&key, roots)
}

/// Folders named like `.buffer` are app or system data (an old replay buffer, caches),
/// never clips.
fn is_hidden(dir: &Path) -> bool {
    dir.file_name()
        .is_some_and(|name| name.to_string_lossy().starts_with('.'))
}

/// Whether the file with this path key lies in a hidden folder below a library root.
fn in_hidden_folder(key: &str, roots: &ScanRoots) -> bool {
    [&roots.clips, &roots.screenshots].iter().any(|root| {
        let root = path_key(root);
        key.strip_prefix(root.trim_end_matches('/'))
            .and_then(|rest| rest.strip_prefix('/'))
            .and_then(|rest| rest.rsplit_once('/'))
            .is_some_and(|(dirs, _file)| dirs.split('/').any(|d| d.starts_with('.')))
    })
}

/// Whether the path key `key` is one of `dirs` or inside one. A folder may end in a slash:
/// the root of a drive does ("d:/").
fn is_under_any(key: &str, dirs: &[String]) -> bool {
    let key = key.trim_end_matches('/');
    dirs.iter().any(|dir| {
        let dir = dir.trim_end_matches('/');
        key == dir
            || key
                .strip_prefix(dir)
                .is_some_and(|rest| rest.starts_with('/'))
    })
}

fn millis(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

/// Compares the index with the files on disk. Items under a missing root are left alone,
/// so a disconnected drive does not wipe titles and tags. A file that vanished while another
/// with the same size and time appeared is treated as renamed, when the match is unique.
pub fn reconcile(known: &[Item], listing: &Listing) -> Diff {
    let missing: Vec<String> = listing.missing_roots.iter().map(|p| path_key(p)).collect();
    let mut found: HashMap<String, &FileEntry> = listing
        .files
        .iter()
        .map(|f| (path_key(&f.path), f))
        .collect();

    let mut diff = Diff::default();
    let mut gone: Vec<&Item> = Vec::new();
    for item in known {
        let key = path_key(&item.path);
        match found.remove(&key) {
            Some(file) => {
                if file.size != item.size || file.modified_ms != item.modified_ms {
                    diff.changed.push((item.id, file.clone()));
                }
            }
            None if is_under_any(&key, &missing) => {}
            None => gone.push(item),
        }
    }

    // Keep the disk order for new files.
    let added: Vec<&FileEntry> = listing
        .files
        .iter()
        .filter(|f| found.contains_key(&path_key(&f.path)))
        .collect();

    let same = |item: &Item, file: &FileEntry| {
        item.size == file.size && item.modified_ms == file.modified_ms
    };
    let mut taken = HashSet::new();
    let mut moved = HashSet::new();
    for item in &gone {
        let candidates: Vec<usize> = (0..added.len()).filter(|&i| same(item, added[i])).collect();
        if let [only] = candidates[..] {
            let rivals = gone.iter().filter(|other| same(other, added[only])).count();
            if rivals == 1 && taken.insert(only) {
                moved.insert(item.id);
                diff.moved.push((item.id, added[only].clone()));
            }
        }
    }

    diff.added = added
        .iter()
        .enumerate()
        .filter(|(i, _)| !taken.contains(i))
        .map(|(_, f)| (*f).clone())
        .collect();
    diff.gone = gone
        .iter()
        .map(|item| item.id)
        .filter(|id| !moved.contains(id))
        .collect();
    diff
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::Item;

    fn touch(path: &Path, bytes: usize) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, vec![0u8; bytes]).unwrap();
    }

    fn roots(clips: &Path, screenshots: &Path, exclude: &[&Path]) -> ScanRoots {
        ScanRoots {
            clips: clips.to_path_buf(),
            screenshots: screenshots.to_path_buf(),
            exclude: exclude.iter().map(|p| p.to_path_buf()).collect(),
        }
    }

    fn names(listing: &Listing) -> Vec<String> {
        let mut names: Vec<String> = listing
            .files
            .iter()
            .map(|f| f.path.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    fn file(path: &str, size: u64, modified_ms: i64) -> FileEntry {
        FileEntry {
            path: PathBuf::from(path),
            kind: crate::kind_of(Path::new(path)).unwrap(),
            size,
            modified_ms,
            created_ms: modified_ms,
        }
    }

    fn item(id: ItemId, path: &str, size: u64, modified_ms: i64) -> Item {
        let f = file(path, size, modified_ms);
        Item {
            id,
            path: f.path,
            kind: f.kind,
            title: String::new(),
            description: String::new(),
            tags: Vec::new(),
            favorite: false,
            duration_ms: None,
            width: 0,
            height: 0,
            size,
            modified_ms,
            created_ms: modified_ms,
            thumb: None,
            glow: None,
        }
    }

    fn listing(files: Vec<FileEntry>, missing_roots: Vec<&str>) -> Listing {
        Listing {
            files,
            missing_roots: missing_roots.into_iter().map(PathBuf::from).collect(),
        }
    }

    #[test]
    fn lists_media_recursively_and_skips_other_files() {
        let dir = tempfile::tempdir().unwrap();
        let clips = dir.path().join("clips");
        touch(&clips.join("a.mp4"), 3);
        touch(&clips.join("sub/b.mkv"), 3);
        touch(&clips.join("notes.txt"), 3);
        touch(&dir.path().join("shots/s.png"), 3);

        let found = list_files(&roots(&clips, &dir.path().join("shots"), &[]));
        assert_eq!(names(&found), ["a.mp4", "b.mkv", "s.png"]);
        let shot = found
            .files
            .iter()
            .find(|f| f.path.ends_with("s.png"))
            .unwrap();
        assert_eq!(shot.kind, Kind::Screenshot);
        assert_eq!(shot.size, 3);
        assert!(shot.modified_ms > 0);
        assert!(found.missing_roots.is_empty());
    }

    #[test]
    fn nested_screenshot_dir_is_not_listed_twice() {
        let dir = tempfile::tempdir().unwrap();
        let clips = dir.path().join("clips");
        let shots = clips.join("Screenshots");
        touch(&shots.join("s.png"), 3);

        let found = list_files(&roots(&clips, &shots, &[]));
        assert_eq!(names(&found), ["s.png"]);
    }

    #[test]
    fn excluded_dirs_are_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let clips = dir.path().join("clips");
        touch(&clips.join(".buffer/seg.mp4"), 3);
        touch(&clips.join("Discord/x.mp4"), 3);
        touch(&clips.join("keep.mp4"), 3);

        let found = list_files(&roots(
            &clips,
            &clips.join("Screenshots"),
            &[&clips.join(".buffer"), &clips.join("Discord")],
        ));
        assert_eq!(names(&found), ["keep.mp4"]);
    }

    #[test]
    fn hidden_folders_are_skipped() {
        let dir = tempfile::tempdir().unwrap();
        let clips = dir.path().join("clips");
        // An old buffer folder that is no longer in the settings.
        touch(&clips.join(".buffer/seg.mp4"), 3);
        touch(&clips.join("keep.mp4"), 3);
        let found = list_files(&roots(&clips, &clips.join("Screenshots"), &[]));
        assert_eq!(names(&found), ["keep.mp4"]);
    }

    #[test]
    fn files_in_hidden_folders_are_not_in_roots() {
        let clips = Path::new("C:/c");
        let r = roots(clips, &clips.join("Screenshots"), &[]);
        assert!(!in_roots(&clips.join(".buffer/seg.mp4"), &r));
        assert!(in_roots(&clips.join("sub/clip.mp4"), &r));
    }

    #[test]
    fn a_library_folder_is_never_excluded() {
        // The Discord folder set to the clips folder, the buffer folder above it.
        let dir = tempfile::tempdir().unwrap();
        let clips = dir.path().join("clips");
        touch(&clips.join("a.mp4"), 3);
        let r = roots(&clips, &clips.join("Screenshots"), &[&clips, dir.path()]);
        assert_eq!(names(&list_files(&r)), ["a.mp4"]);
        assert!(in_roots(&clips.join("a.mp4"), &r));
        // A folder inside the clips folder still is excluded.
        let r = roots(
            &clips,
            &clips.join("Screenshots"),
            &[&clips.join("Discord")],
        );
        assert!(!in_roots(&clips.join("Discord").join("x.mp4"), &r));
    }

    #[test]
    fn a_drive_root_works_as_the_clips_folder() {
        let r = roots(Path::new("D:\\"), Path::new("D:\\Screenshots"), &[]);
        assert!(in_roots(Path::new("D:\\a.mp4"), &r));
        assert!(in_roots(Path::new("D:\\sub\\b.mp4"), &r));
        assert!(!in_roots(Path::new("E:\\a.mp4"), &r));
    }

    #[test]
    fn working_files_do_not_concern_the_library() {
        let clips = Path::new("C:/c");
        let r = roots(clips, &clips.join("Screenshots"), &[&clips.join("Discord")]);
        assert!(!r.concerns(&clips.join(".buffer").join("seg-00000001.bin")));
        assert!(!r.concerns(&clips.join("Clip 1.mp4.part")));
        assert!(!r.concerns(&clips.join("Rec 1.mp4.rec")));
        assert!(!r.concerns(&clips.join("Screenshots").join("s.png.tmp")));
        assert!(!r.concerns(&clips.join("Discord").join("x.mp4")));
        assert!(r.concerns(&clips.join("Clip 1.mp4")));
        assert!(r.concerns(&clips.join("new folder")));
    }

    #[test]
    fn missing_root_is_reported() {
        let dir = tempfile::tempdir().unwrap();
        let clips = dir.path().join("nope");
        let found = list_files(&roots(&clips, &clips.join("Screenshots"), &[]));
        assert!(found.files.is_empty());
        assert_eq!(
            found.missing_roots,
            [clips.clone(), clips.join("Screenshots")]
        );
    }

    #[test]
    fn reconcile_new_changed_gone() {
        let known = [item(1, "C:/c/a.mp4", 10, 5), item(2, "C:/c/b.mp4", 10, 5)];
        let found = listing(
            vec![file("C:/c/a.mp4", 20, 6), file("C:/c/c.mp4", 7, 7)],
            vec![],
        );
        let diff = reconcile(&known, &found);
        assert_eq!(diff.changed, [(1, file("C:/c/a.mp4", 20, 6))]);
        assert_eq!(diff.added, [file("C:/c/c.mp4", 7, 7)]);
        assert_eq!(diff.gone, [2]);
        assert!(diff.moved.is_empty());
    }

    #[test]
    fn reconcile_detects_rename() {
        let known = [item(1, "C:/c/a.mp4", 10, 5)];
        let found = listing(vec![file("C:/c/b.mp4", 10, 5)], vec![]);
        let diff = reconcile(&known, &found);
        assert_eq!(diff.moved, [(1, file("C:/c/b.mp4", 10, 5))]);
        assert!(diff.added.is_empty());
        assert!(diff.gone.is_empty());
    }

    #[test]
    fn ambiguous_rename_is_add_and_gone() {
        let known = [item(1, "C:/c/a.mp4", 10, 5), item(2, "C:/c/b.mp4", 10, 5)];
        let found = listing(vec![file("C:/c/x.mp4", 10, 5)], vec![]);
        let diff = reconcile(&known, &found);
        assert!(diff.moved.is_empty());
        assert_eq!(diff.added.len(), 1);
        assert_eq!(diff.gone, [1, 2]);
    }

    #[test]
    fn files_under_missing_root_are_not_gone() {
        let known = [item(1, "D:/clips/a.mp4", 10, 5)];
        let found = listing(vec![], vec!["D:/clips"]);
        assert_eq!(reconcile(&known, &found), Diff::default());
    }

    #[test]
    fn path_case_does_not_matter() {
        let known = [item(1, "C:/Clips/A.mp4", 10, 5)];
        let found = listing(vec![file("c:\\clips\\a.mp4", 10, 5)], vec![]);
        assert_eq!(reconcile(&known, &found), Diff::default());
    }

    #[test]
    fn unchanged_file_gives_empty_diff() {
        let known = [item(1, "C:/c/a.mp4", 10, 5)];
        let found = listing(vec![file("C:/c/a.mp4", 10, 5)], vec![]);
        assert_eq!(reconcile(&known, &found), Diff::default());
    }
}
