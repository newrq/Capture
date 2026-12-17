//! The library worker: owns the index, watches the folders, builds thumbnails, uses the recycle bin.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use media::{MediaInfo, Thumbnail};
use notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_full::{DebounceEventResult, Debouncer, RecommendedCache, new_debouncer};

use crate::db::path_key;
use crate::scan::{in_roots, list_files, reconcile};
use crate::{Db, Item, ItemId, LibraryError, MetaEdit, ScanRoots};

const THUMB_WIDTH: u32 = 480;
const THUMB_WORKERS: usize = 2;
const DEBOUNCE: Duration = Duration::from_millis(500);

/// Where the worker keeps its data and which folders it reads.
#[derive(Debug, Clone)]
pub struct Config {
    pub db_path: PathBuf,
    pub thumbs_dir: PathBuf,
    pub roots: ScanRoots,
}

#[derive(Debug, Clone)]
pub enum Command {
    SetRoots(ScanRoots),
    Rescan,
    SetFavorite(ItemId, bool),
    UpdateMeta(ItemId, MetaEdit),
    Trash(ItemId),
    Restore(ItemId),
}

/// What the worker reports. Texts are for the log; the UI picks its own words.
#[derive(Debug, Clone)]
pub enum Event {
    /// The whole library, once at start.
    Snapshot(Vec<Item>),
    /// A new or changed item.
    Upserted(Item),
    /// The file is gone from disk.
    Removed(ItemId),
    /// The file went to the recycle bin and can be restored.
    Trashed(Item),
    TrashFailed(ItemId, String),
    RestoreFailed(ItemId, String),
    /// A background problem, such as a file FFmpeg cannot read.
    Error(String),
}

#[derive(Debug, Clone)]
pub struct LibraryHandle {
    tx: mpsc::Sender<Msg>,
}

impl LibraryHandle {
    pub fn send(&self, command: Command) -> Result<(), LibraryError> {
        self.tx
            .send(Msg::Command(command))
            .map_err(|_| LibraryError::Stopped)
    }
}

#[derive(Debug)]
enum Msg {
    Command(Command),
    Media(MediaDone),
    FilesChanged,
}

#[derive(Debug)]
struct Job {
    id: ItemId,
    path: PathBuf,
    size: u64,
    modified_ms: i64,
    out: PathBuf,
}

#[derive(Debug)]
struct MediaDone {
    job: Job,
    info: Result<MediaInfo, String>,
    thumb: Result<Thumbnail, String>,
}

/// Starts the worker threads. Events go to `sink` from the worker thread.
pub fn spawn(
    config: Config,
    sink: impl Fn(Event) + Send + 'static,
) -> Result<LibraryHandle, LibraryError> {
    let db = Db::open(&config.db_path)?;
    std::fs::create_dir_all(&config.thumbs_dir)?;
    let (tx, rx) = mpsc::channel();
    let (jobs, job_rx) = mpsc::channel::<Job>();
    let job_rx = Arc::new(Mutex::new(job_rx));
    for n in 0..THUMB_WORKERS {
        let job_rx = Arc::clone(&job_rx);
        let tx = tx.clone();
        thread::Builder::new()
            .name(format!("library-thumbs-{n}"))
            .spawn(move || thumb_worker(&job_rx, &tx))?;
    }
    let mut worker = Worker {
        db,
        config,
        sink: Box::new(sink),
        jobs,
        tx: tx.clone(),
        watcher: None,
        watched: Vec::new(),
        started: false,
        pending: HashSet::new(),
        failed: HashMap::new(),
    };
    thread::Builder::new()
        .name("library".into())
        .spawn(move || worker.run(&rx))?;
    Ok(LibraryHandle { tx })
}

fn thumb_worker(jobs: &Mutex<mpsc::Receiver<Job>>, tx: &mpsc::Sender<Msg>) {
    loop {
        let job = {
            let Ok(queue) = jobs.lock() else { return };
            match queue.recv() {
                Ok(job) => job,
                Err(_) => return,
            }
        };
        let info = media::probe(&job.path).map_err(|e| e.to_string());
        let thumb = match &info {
            Ok(_) => media::thumbnail(&job.path, THUMB_WIDTH, &job.out).map_err(|e| e.to_string()),
            Err(_) => Err("not probed".to_owned()),
        };
        if tx.send(Msg::Media(MediaDone { job, info, thumb })).is_err() {
            return;
        }
    }
}

struct Worker {
    db: Db,
    config: Config,
    sink: Box<dyn Fn(Event) + Send>,
    jobs: mpsc::Sender<Job>,
    tx: mpsc::Sender<Msg>,
    watcher: Option<Debouncer<RecommendedWatcher, RecommendedCache>>,
    /// The folders the watcher covers. A folder that does not exist yet (a fresh install has
    /// no clip folder until the first save) is picked up by a later rescan.
    watched: Vec<PathBuf>,
    /// The first scan is reported as one snapshot.
    started: bool,
    /// Items waiting for a thumbnail.
    pending: HashSet<ItemId>,
    /// Size and time of files FFmpeg could not read; retried once the file changes.
    failed: HashMap<ItemId, (u64, i64)>,
}

impl Worker {
    fn run(&mut self, rx: &mpsc::Receiver<Msg>) {
        match self.db.purge_trashed() {
            Ok(ids) => ids.iter().for_each(|&id| self.drop_thumbs(id, None)),
            Err(err) => self.report(&err),
        }
        self.watch();
        self.rescan();
        while let Ok(msg) = rx.recv() {
            let result = match msg {
                Msg::Command(command) => self.handle(command),
                Msg::Media(done) => self.media_done(done),
                Msg::FilesChanged => {
                    self.rescan();
                    Ok(())
                }
            };
            if let Err(err) = result {
                self.report(&err);
            }
        }
    }

    fn handle(&mut self, command: Command) -> Result<(), LibraryError> {
        match command {
            Command::SetRoots(roots) => {
                self.config.roots = roots;
                // The visible set changes as a whole: send a fresh snapshot.
                self.started = false;
                self.watch();
                self.rescan();
            }
            Command::Rescan => self.rescan(),
            Command::SetFavorite(id, on) => {
                self.db.set_favorite(id, on)?;
                self.emit_item(id)?;
            }
            Command::UpdateMeta(id, edit) => {
                self.db.update_meta(id, &edit)?;
                self.emit_item(id)?;
            }
            Command::Trash(id) => {
                let Some(item) = self.db.item(id)? else {
                    return Ok(());
                };
                match trash::delete(&item.path) {
                    Ok(()) => {
                        self.db.set_trashed(id, true)?;
                        self.send(Event::Trashed(item));
                    }
                    Err(err) => {
                        tracing::warn!(error = %err, path = %item.path.display(), "cannot move to the recycle bin");
                        self.send(Event::TrashFailed(id, err.to_string()));
                    }
                }
            }
            Command::Restore(id) => {
                let Some(item) = self.db.item(id)? else {
                    return Ok(());
                };
                match restore_file(&item.path) {
                    Ok(()) => {
                        self.db.set_trashed(id, false)?;
                        self.emit_item(id)?;
                    }
                    Err(err) => {
                        tracing::warn!(error = %err, path = %item.path.display(), "cannot restore from the recycle bin");
                        self.send(Event::RestoreFailed(id, err.to_string()));
                    }
                }
            }
        }
        Ok(())
    }

    /// Matches the index with the folders and reports what changed.
    fn rescan(&mut self) {
        if self.existing_roots() != self.watched {
            self.watch();
        }
        if let Err(err) = self.try_rescan() {
            self.report(&err);
            if !self.started {
                // The UI waits for the first snapshot to stop showing "loading": send what
                // the index has rather than leave it waiting.
                self.started = true;
                let roots = &self.config.roots;
                let items = self
                    .db
                    .items()
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|item| in_roots(&item.path, roots))
                    .collect();
                self.send(Event::Snapshot(items));
            }
        }
    }

    fn try_rescan(&mut self) -> Result<(), LibraryError> {
        let listing = list_files(&self.config.roots);
        let known = self.db.items()?;
        let diff = reconcile(&known, &listing);
        let initial = !self.started;
        let mut touched = Vec::new();

        for file in &diff.added {
            let id = match self.db.find_by_path(&file.path)? {
                // Restored outside the app, or the worker missed the restore.
                Some((id, true)) => {
                    self.db.set_trashed(id, false)?;
                    self.db.touch(id, file)?;
                    id
                }
                Some((id, false)) => {
                    self.db.touch(id, file)?;
                    id
                }
                None => self.db.insert(file)?,
            };
            touched.push(id);
        }
        for (id, file) in &diff.changed {
            self.db.touch(*id, file)?;
            touched.push(*id);
        }
        for (id, file) in &diff.moved {
            self.db.move_to(*id, file)?;
            touched.push(*id);
        }
        for &id in &diff.gone {
            // A file that still exists only left the library folders (the user picked other
            // folders); keep its title and tags for when the folders change back.
            let still_there = known
                .iter()
                .find(|item| item.id == id)
                .is_some_and(|item| item.path.exists());
            if still_there {
                continue;
            }
            self.db.remove(id)?;
            self.drop_thumbs(id, None);
            if !initial {
                self.send(Event::Removed(id));
            }
        }

        let roots = &self.config.roots;
        let items: Vec<Item> = self
            .db
            .items()?
            .into_iter()
            .filter(|item| in_roots(&item.path, roots))
            .collect();
        if initial {
            self.started = true;
            self.send(Event::Snapshot(items.clone()));
        } else {
            for item in items.iter().filter(|item| touched.contains(&item.id)) {
                self.send(Event::Upserted(item.clone()));
            }
        }
        for item in &items {
            let thumb_lost = initial && item.thumb.as_ref().is_some_and(|t| !t.exists());
            if item.thumb.is_none() || thumb_lost {
                self.queue(item);
            }
        }
        Ok(())
    }

    fn queue(&mut self, item: &Item) {
        if self.pending.contains(&item.id)
            || self.failed.get(&item.id) == Some(&(item.size, item.modified_ms))
        {
            return;
        }
        let job = Job {
            id: item.id,
            path: item.path.clone(),
            size: item.size,
            modified_ms: item.modified_ms,
            out: self.thumb_path(item),
        };
        if self.jobs.send(job).is_ok() {
            self.pending.insert(item.id);
        }
    }

    fn media_done(&mut self, done: MediaDone) -> Result<(), LibraryError> {
        let MediaDone { job, info, thumb } = done;
        self.pending.remove(&job.id);
        let Some(item) = self.db.item(job.id)? else {
            return Ok(());
        };
        if item.size != job.size || item.modified_ms != job.modified_ms {
            // The file changed while FFmpeg read it; read it again.
            self.queue(&item);
            return Ok(());
        }
        let mut problem = None;
        match info {
            Ok(info) => {
                let duration_ms = info.duration.map(|d| d.as_millis() as u64);
                self.db
                    .set_media(job.id, duration_ms, info.width, info.height)?;
                match thumb {
                    Ok(thumb) => {
                        self.db.set_thumb(job.id, &job.out, thumb.glow)?;
                        self.drop_thumbs(job.id, Some(&job.out));
                    }
                    Err(err) => problem = Some(err),
                }
            }
            Err(err) => problem = Some(err),
        }
        if let Some(err) = problem {
            self.failed.insert(job.id, (job.size, job.modified_ms));
            tracing::warn!(error = %err, path = %job.path.display(), "cannot read media file");
            self.send(Event::Error(format!("{}: {err}", job.path.display())));
        }
        self.emit_item(job.id)
    }

    /// Sends the current state of an item unless it sits in the recycle bin.
    fn emit_item(&mut self, id: ItemId) -> Result<(), LibraryError> {
        if let Some(item) = self.db.item(id)?
            && self.db.find_by_path(&item.path)? == Some((id, false))
        {
            self.send(Event::Upserted(item));
        }
        Ok(())
    }

    /// The library folders that exist right now.
    fn existing_roots(&self) -> Vec<PathBuf> {
        [&self.config.roots.clips, &self.config.roots.screenshots]
            .into_iter()
            .filter(|root| root.is_dir())
            .cloned()
            .collect()
    }

    fn watch(&mut self) {
        self.watcher = None;
        self.watched.clear();
        let tx = self.tx.clone();
        let scope = self.config.roots.clone();
        let mut debouncer =
            match new_debouncer(DEBOUNCE, None, move |result: DebounceEventResult| {
                let matters = match result {
                    Ok(events) => events
                        .iter()
                        .any(|event| event.paths.iter().any(|path| scope.concerns(path))),
                    // Windows dropped changes (too many at once): look at the folders again.
                    Err(_) => true,
                };
                if matters {
                    let _ = tx.send(Msg::FilesChanged);
                }
            }) {
                Ok(debouncer) => debouncer,
                Err(err) => {
                    tracing::warn!(error = %err, "cannot watch the clip folders");
                    return;
                }
            };
        let roots = self.existing_roots();
        for root in &roots {
            if let Err(err) = debouncer.watch(root, RecursiveMode::Recursive) {
                tracing::warn!(error = %err, path = %root.display(), "cannot watch folder");
            }
        }
        tracing::debug!(?roots, "watching the clip folders");
        self.watched = roots;
        self.watcher = Some(debouncer);
    }

    /// The file time is part of the name: the UI caches pictures by path, so a changed file
    /// or a reused id must never point at an old picture.
    fn thumb_path(&self, item: &Item) -> PathBuf {
        self.config
            .thumbs_dir
            .join(format!("{}-{}.jpg", item.id, item.modified_ms))
    }

    /// Removes the thumbnails of an item, except `keep`.
    fn drop_thumbs(&self, id: ItemId, keep: Option<&Path>) {
        let Ok(entries) = std::fs::read_dir(&self.config.thumbs_dir) else {
            return;
        };
        let prefix = format!("{id}-");
        for path in entries.flatten().map(|e| e.path()) {
            let ours = path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(&prefix) && n.ends_with(".jpg"));
            if ours
                && Some(path.as_path()) != keep
                && let Err(err) = std::fs::remove_file(&path)
            {
                tracing::debug!(error = %err, path = %path.display(), "cannot remove old thumbnail");
            }
        }
    }

    fn report(&self, err: &LibraryError) {
        tracing::error!(error = %err, "library worker error");
        self.send(Event::Error(err.to_string()));
    }

    fn send(&self, event: Event) {
        (self.sink)(event);
    }
}

/// Brings the most recently deleted copy of `path` back from the recycle bin.
fn restore_file(path: &Path) -> Result<(), LibraryError> {
    let key = path_key(path);
    let item = trash::os_limited::list()
        .map_err(|e| LibraryError::Trash(e.to_string()))?
        .into_iter()
        .filter(|item| path_key(&item.original_path()) == key)
        .max_by_key(|item| item.time_deleted)
        .ok_or_else(|| LibraryError::NotInTrash(path.to_path_buf()))?;
    trash::os_limited::restore_all([item]).map_err(|e| LibraryError::Trash(e.to_string()))
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use media::fixtures::{write_png, write_video};

    use super::*;
    use crate::{MetaEdit, ScanRoots};

    const WAIT: Duration = Duration::from_secs(10);

    struct Fixture {
        _dir: tempfile::TempDir,
        clips: PathBuf,
        handle: LibraryHandle,
        events: mpsc::Receiver<Event>,
    }

    fn start(prepare: impl FnOnce(&Path)) -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let clips = dir.path().join("clips");
        std::fs::create_dir_all(&clips).unwrap();
        prepare(&clips);
        let config = Config {
            db_path: dir.path().join("library.db"),
            thumbs_dir: dir.path().join("thumbs"),
            roots: ScanRoots {
                clips: clips.clone(),
                screenshots: clips.join("Screenshots"),
                exclude: vec![clips.join(".buffer")],
            },
        };
        let (tx, events) = mpsc::channel();
        let handle = spawn(config, move |event| {
            let _ = tx.send(event);
        })
        .unwrap();
        Fixture {
            _dir: dir,
            clips,
            handle,
            events,
        }
    }

    /// Waits for the first event that `pick` accepts; other events are skipped.
    fn wait_for<T>(events: &mpsc::Receiver<Event>, mut pick: impl FnMut(&Event) -> Option<T>) -> T {
        let deadline = Instant::now() + WAIT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let event = events
                .recv_timeout(left)
                .unwrap_or_else(|_| panic!("no matching event within {WAIT:?}"));
            if let Some(found) = pick(&event) {
                return found;
            }
        }
    }

    fn snapshot(events: &mpsc::Receiver<Event>) -> Vec<Item> {
        wait_for(events, |e| match e {
            Event::Snapshot(items) => Some(items.clone()),
            _ => None,
        })
    }

    fn upserted_with(events: &mpsc::Receiver<Event>, ok: impl Fn(&Item) -> bool) -> Item {
        wait_for(events, |e| match e {
            Event::Upserted(item) if ok(item) => Some(item.clone()),
            _ => None,
        })
    }

    #[test]
    fn startup_sends_snapshot_then_thumbnails() {
        let f = start(|clips| {
            write_video(&clips.join("a.mp4"), 2, 320, 180).unwrap();
            write_png(&clips.join("s.png"), 64, 32, [200, 0, 0], [0, 0, 200]).unwrap();
        });
        let items = snapshot(&f.events);
        assert_eq!(items.len(), 2);
        assert!(items.iter().all(|i| i.thumb.is_none()));

        let mut done = Vec::new();
        while done.len() < 2 {
            let item = upserted_with(&f.events, |i| i.thumb.is_some());
            assert!(item.thumb.as_ref().unwrap().exists());
            done.push(item);
        }
        let video = done.iter().find(|i| i.path.ends_with("a.mp4")).unwrap();
        assert!(video.duration_ms.unwrap() >= 1900);
        assert!(video.glow.is_some());
    }

    #[test]
    fn new_file_appears_after_debounce() {
        let f = start(|_| {});
        assert!(snapshot(&f.events).is_empty());
        write_png(&f.clips.join("b.png"), 16, 16, [0, 0, 0], [9, 9, 9]).unwrap();
        let item = upserted_with(&f.events, |i| i.path.ends_with("b.png"));
        assert_eq!(item.title, "b");
    }

    #[test]
    fn folder_created_after_start_is_watched() {
        // A fresh install: the clip folder appears only with the first saved clip.
        let f = start(|clips| std::fs::remove_dir(clips).unwrap());
        assert!(snapshot(&f.events).is_empty());

        std::fs::create_dir_all(&f.clips).unwrap();
        write_png(&f.clips.join("first.png"), 16, 16, [0, 0, 0], [9, 9, 9]).unwrap();
        f.handle.send(Command::Rescan).unwrap();
        upserted_with(&f.events, |i| i.path.ends_with("first.png"));

        // Later files show up without a command: the new folder is watched now.
        write_png(&f.clips.join("second.png"), 16, 16, [0, 0, 0], [9, 9, 9]).unwrap();
        upserted_with(&f.events, |i| i.path.ends_with("second.png"));
    }

    #[test]
    fn trash_then_restore_keeps_tags() {
        let f = start(|clips| {
            write_png(&clips.join("t.png"), 16, 16, [1, 2, 3], [4, 5, 6]).unwrap();
        });
        let item = snapshot(&f.events).remove(0);
        let edit = MetaEdit {
            title: "Kept".into(),
            description: String::new(),
            tags: vec!["x".into()],
            favorite: true,
        };
        f.handle.send(Command::UpdateMeta(item.id, edit)).unwrap();
        upserted_with(&f.events, |i| i.tags == ["x"]);

        f.handle.send(Command::Trash(item.id)).unwrap();
        let trashed = wait_for(&f.events, |e| match e {
            Event::Trashed(i) => Some(i.clone()),
            _ => None,
        });
        assert_eq!(trashed.id, item.id);
        assert!(!item.path.exists());

        f.handle.send(Command::Restore(item.id)).unwrap();
        let back = upserted_with(&f.events, |i| i.id == item.id);
        assert_eq!(back.tags, ["x"]);
        assert_eq!(back.title, "Kept");
        assert!(item.path.exists());
    }

    #[test]
    fn restore_after_trash_emptied_reports_error() {
        let f = start(|clips| {
            write_png(&clips.join("gone.png"), 16, 16, [1, 2, 3], [4, 5, 6]).unwrap();
        });
        let item = snapshot(&f.events).remove(0);
        f.handle.send(Command::Trash(item.id)).unwrap();
        wait_for(&f.events, |e| matches!(e, Event::Trashed(_)).then_some(()));

        let key = item.path.to_string_lossy().to_lowercase();
        let in_bin: Vec<_> = trash::os_limited::list()
            .unwrap()
            .into_iter()
            .filter(|t| t.original_path().to_string_lossy().to_lowercase() == key)
            .collect();
        assert!(!in_bin.is_empty());
        trash::os_limited::purge_all(in_bin).unwrap();

        f.handle.send(Command::Restore(item.id)).unwrap();
        let failed = wait_for(&f.events, |e| match e {
            Event::RestoreFailed(id, _) => Some(*id),
            _ => None,
        });
        assert_eq!(failed, item.id);
    }

    #[test]
    fn growing_file_is_retried() {
        let source = tempfile::tempdir().unwrap();
        let full = source.path().join("full.mp4");
        write_video(&full, 2, 320, 180).unwrap();
        let bytes = std::fs::read(&full).unwrap();

        let f = start(|clips| {
            std::fs::write(clips.join("g.mp4"), &bytes[..bytes.len() / 3]).unwrap();
        });
        let items = snapshot(&f.events);
        assert_eq!(items.len(), 1);
        wait_for(&f.events, |e| matches!(e, Event::Error(_)).then_some(()));

        std::fs::write(f.clips.join("g.mp4"), &bytes).unwrap();
        let item = upserted_with(&f.events, |i| i.thumb.is_some());
        assert!(item.duration_ms.is_some());
    }

    #[test]
    fn switching_folders_keeps_tags() {
        let f = start(|clips| {
            write_png(&clips.join("old.png"), 16, 16, [1, 2, 3], [4, 5, 6]).unwrap();
        });
        let item = snapshot(&f.events).remove(0);
        let edit = MetaEdit {
            title: "Kept".into(),
            description: String::new(),
            tags: vec!["x".into()],
            favorite: false,
        };
        f.handle.send(Command::UpdateMeta(item.id, edit)).unwrap();
        upserted_with(&f.events, |i| i.tags == ["x"]);

        let other = f.clips.with_file_name("other");
        std::fs::create_dir_all(&other).unwrap();
        let roots = |clips: &Path| ScanRoots {
            clips: clips.to_path_buf(),
            screenshots: clips.join("Screenshots"),
            exclude: Vec::new(),
        };
        f.handle.send(Command::SetRoots(roots(&other))).unwrap();
        assert!(snapshot(&f.events).is_empty());

        f.handle.send(Command::SetRoots(roots(&f.clips))).unwrap();
        let back = snapshot(&f.events);
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].id, item.id);
        assert_eq!(back[0].tags, ["x"]);
    }

    #[test]
    fn changed_file_gets_a_new_thumbnail_path() {
        let f = start(|clips| {
            write_png(&clips.join("c.png"), 16, 16, [1, 2, 3], [4, 5, 6]).unwrap();
        });
        snapshot(&f.events);
        let first = upserted_with(&f.events, |i| i.thumb.is_some());
        let old_thumb = first.thumb.clone().unwrap();

        std::thread::sleep(Duration::from_millis(20));
        write_png(&f.clips.join("c.png"), 64, 32, [9, 9, 9], [200, 0, 0]).unwrap();
        let second = upserted_with(&f.events, |i| {
            i.id == first.id && i.thumb.as_ref().is_some_and(|t| *t != old_thumb)
        });
        assert!(second.thumb.unwrap().exists());
        assert!(!old_thumb.exists());
    }

    #[test]
    fn missing_root_keeps_items() {
        let f = start(|clips| {
            write_png(&clips.join("k.png"), 16, 16, [1, 2, 3], [4, 5, 6]).unwrap();
        });
        let item = snapshot(&f.events).remove(0);
        // FFmpeg must be done with the file before its folder can be renamed.
        upserted_with(&f.events, |i| i.thumb.is_some());
        // The drive with the clips is gone: the folder itself disappears.
        std::fs::rename(&f.clips, f.clips.with_file_name("unplugged")).unwrap();
        f.handle.send(Command::Rescan).unwrap();
        // The worker answers a favorite change after both rescans; no removal may come first.
        f.handle.send(Command::SetFavorite(item.id, true)).unwrap();
        let seen = wait_for(&f.events, |e| match e {
            Event::Removed(id) => Some(Err(*id)),
            Event::Upserted(i) if i.id == item.id && i.favorite => Some(Ok(())),
            _ => None,
        });
        assert_eq!(seen, Ok(()));
    }
}
