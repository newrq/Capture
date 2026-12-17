//! The replay ring: segment files of about a second each, oldest deleted beyond the buffer length.

use std::collections::VecDeque;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use ffmpeg_next::{Packet, Rational};

use crate::segment::SegmentWriter;

/// A new segment starts at the first video keyframe at least this long after the last one.
const SEGMENT_SECONDS: f64 = 0.99;
pub const VIDEO_STREAM: u8 = 0;

#[derive(Debug, Clone, PartialEq)]
struct Info {
    path: PathBuf,
    /// Time of the first video frame (a keyframe), seconds.
    start: f64,
    /// Time just after the last video frame, seconds.
    end: f64,
}

/// What a clip needs from the ring: files to read and a pin that stops deletion meanwhile.
pub struct Snapshot {
    /// Segments in order; the first starts with a video keyframe.
    pub segments: Vec<PathBuf>,
    /// The segment before them: its audio packets that belong after the clip start.
    pub lead: Option<PathBuf>,
    _pin: Pin,
}

struct Pin(Arc<AtomicUsize>);

impl Drop for Pin {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

pub struct Ring {
    dir: PathBuf,
    keep: f64,
    video_time_base: Rational,
    next_index: u64,
    closed: VecDeque<Info>,
    current: Option<(SegmentWriter, Info)>,
    pins: Arc<AtomicUsize>,
    /// Segments dropped by [`Ring::clear`] while a clip was being saved from them: deleted
    /// once nothing pins them.
    doomed: Vec<PathBuf>,
}

/// File names the ring owns; nothing else in the folder is ever deleted.
pub fn is_segment_name(name: &str) -> bool {
    name.len() == "seg-00000000.bin".len()
        && name.starts_with("seg-")
        && name.ends_with(".bin")
        && name[4..12].bytes().all(|b| b.is_ascii_digit())
}

impl Ring {
    /// Opens the ring in `dir`, removing segments a previous run left behind.
    pub fn new(dir: &Path, keep_seconds: u32, video_time_base: Rational) -> io::Result<Self> {
        std::fs::create_dir_all(dir)?;
        remove_leftovers(dir);
        Ok(Self {
            dir: dir.to_path_buf(),
            keep: f64::from(keep_seconds),
            video_time_base,
            next_index: 1,
            closed: VecDeque::new(),
            current: None,
            pins: Arc::new(AtomicUsize::new(0)),
            doomed: Vec::new(),
        })
    }

    pub fn write(&mut self, stream: u8, packet: &Packet) -> io::Result<()> {
        if stream == VIDEO_STREAM {
            let time = self.seconds(packet.pts().unwrap_or(0));
            let rotate = packet.is_key()
                && self
                    .current
                    .as_ref()
                    .is_none_or(|(_, info)| time - info.start >= SEGMENT_SECONDS);
            if rotate {
                self.rotate(time)?;
            }
        }
        let tb = f64::from(self.video_time_base);
        // Packets before the first keyframe cannot be played; they are dropped.
        let Some((writer, info)) = self.current.as_mut() else {
            return Ok(());
        };
        writer.write(stream, packet)?;
        if stream == VIDEO_STREAM {
            let pts = packet.pts().unwrap_or(0) + packet.duration().max(1);
            info.end = info.end.max(pts as f64 * tb);
        }
        Ok(())
    }

    /// Picks the segments covering the last `seconds` and pins them until the snapshot drops.
    pub fn snapshot(&mut self, seconds: u32) -> io::Result<Option<Snapshot>> {
        if let Some((writer, _)) = self.current.as_mut() {
            writer.flush()?;
        }
        let list = self.list();
        let Some(last) = list.last() else {
            return Ok(None);
        };
        let from = last.end - f64::from(seconds);
        let first = list.iter().rposition(|s| s.start <= from).unwrap_or(0);
        self.pins.fetch_add(1, Ordering::AcqRel);
        Ok(Some(Snapshot {
            segments: list[first..].iter().map(|s| s.path.clone()).collect(),
            lead: first.checked_sub(1).map(|i| list[i].path.clone()),
            _pin: Pin(Arc::clone(&self.pins)),
        }))
    }

    /// Changes the buffer length; extra segments go at the next rotation.
    pub fn set_keep(&mut self, keep_seconds: u32) {
        self.keep = f64::from(keep_seconds);
    }

    /// Seconds of video in the ring.
    pub fn buffered_seconds(&self) -> f64 {
        let list = self.list();
        match (list.first(), list.last()) {
            (Some(a), Some(b)) => b.end - a.start,
            _ => 0.0,
        }
    }

    /// Closes the current segment and deletes all segment files. Segments a clip is being
    /// saved from stay until the save is done ([`Ring::collect`] deletes them then).
    pub fn clear(&mut self) {
        let current = self.current.take().map(|(_, info)| info);
        if self.pins.load(Ordering::Acquire) > 0 {
            self.doomed
                .extend(self.closed.drain(..).chain(current).map(|info| info.path));
            return;
        }
        self.closed.clear();
        self.doomed.clear();
        remove_leftovers(&self.dir);
    }

    /// Deletes the segments [`Ring::clear`] had to keep, once no clip is saved from them.
    pub fn collect(&mut self) {
        if self.pins.load(Ordering::Acquire) > 0 {
            return;
        }
        for path in self.doomed.drain(..) {
            if let Err(err) = std::fs::remove_file(&path) {
                tracing::warn!(error = %err, path = %path.display(), "cannot delete a segment");
            }
        }
    }

    /// Stops writing the current segment after a failed write. What it holds stays readable
    /// (a record cut short at its end is skipped); the next keyframe starts a new segment.
    pub fn abandon_current(&mut self) {
        if let Some((writer, info)) = self.current.take() {
            drop(writer);
            self.closed.push_back(info);
        }
    }

    /// Whether a segment is being written (false after a failed write until a keyframe).
    pub fn is_writing(&self) -> bool {
        self.current.is_some()
    }

    fn list(&self) -> Vec<&Info> {
        self.closed
            .iter()
            .chain(self.current.as_ref().map(|(_, info)| info))
            .collect()
    }

    fn rotate(&mut self, start: f64) -> io::Result<()> {
        if let Some((mut writer, info)) = self.current.take() {
            // Kept even when the flush fails: the file is the ring's to delete later.
            let flushed = writer.flush();
            self.closed.push_back(info);
            flushed?;
        }
        let path = self.dir.join(format!("seg-{:08}.bin", self.next_index));
        self.next_index += 1;
        let writer = SegmentWriter::create(&path)?;
        self.current = Some((
            writer,
            Info {
                path,
                start,
                end: start,
            },
        ));
        self.prune();
        Ok(())
    }

    /// Deletes the oldest segments that neither the buffer nor the audio lead needs.
    fn prune(&mut self) {
        if self.pins.load(Ordering::Acquire) > 0 {
            return;
        }
        self.collect();
        loop {
            let list = self.list();
            let Some(last) = list.last() else { return };
            let needed_from = last.end - self.keep;
            // list[1] is the lead of list[2]; list[0] is no longer needed once list[2] covers.
            if list.len() < 3 || list[2].start > needed_from {
                return;
            }
            if let Some(old) = self.closed.pop_front()
                && let Err(err) = std::fs::remove_file(&old.path)
            {
                tracing::warn!(error = %err, path = %old.path.display(), "cannot delete a segment");
            }
        }
    }

    fn seconds(&self, pts: i64) -> f64 {
        pts as f64 * f64::from(self.video_time_base)
    }
}

fn remove_leftovers(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        if name.to_str().is_some_and(is_segment_name)
            && let Err(err) = std::fs::remove_file(entry.path())
        {
            tracing::warn!(error = %err, "cannot delete an old segment");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::segment::read_segment;

    fn video(pts: i64, key: bool) -> Packet {
        let mut p = Packet::copy(&[0; 4]);
        p.set_pts(Some(pts));
        p.set_dts(Some(pts));
        p.set_duration(1);
        if key {
            p.set_flags(ffmpeg_next::packet::Flags::KEY);
        }
        p
    }

    /// Writes `seconds` of 10 fps video with a keyframe every second.
    fn fill(ring: &mut Ring, from: i64, seconds: i64) {
        for pts in from * 10..(from + seconds) * 10 {
            ring.write(VIDEO_STREAM, &video(pts, pts % 10 == 0))
                .unwrap();
            ring.write(1, &video(pts, true)).unwrap();
        }
    }

    fn segment_files(dir: &Path) -> usize {
        std::fs::read_dir(dir).unwrap().count()
    }

    #[test]
    fn keeps_the_buffer_length_plus_a_lead() {
        let dir = tempfile::tempdir().unwrap();
        let mut ring = Ring::new(dir.path(), 5, Rational(1, 10)).unwrap();
        fill(&mut ring, 0, 30);
        // 5 s buffer: the segment holding second 25 is #26, plus lead #25, plus the current one.
        assert_eq!(segment_files(dir.path()), 7);
        assert!((ring.buffered_seconds() - 7.0).abs() < 1e-9);
    }

    #[test]
    fn snapshot_covers_the_requested_seconds() {
        let dir = tempfile::tempdir().unwrap();
        let mut ring = Ring::new(dir.path(), 5, Rational(1, 10)).unwrap();
        fill(&mut ring, 0, 30);
        let snap = ring.snapshot(5).unwrap().unwrap();
        assert_eq!(snap.segments.len(), 5);
        assert!(snap.lead.is_some());
        let first = read_segment(&snap.segments[0]).unwrap();
        assert!(first[0].key && first[0].pts == 250);
        // The newest segment is still being written but already readable.
        assert_eq!(
            read_segment(snap.segments.last().unwrap()).unwrap().len(),
            20
        );
    }

    #[test]
    fn short_buffer_gives_everything() {
        let dir = tempfile::tempdir().unwrap();
        let mut ring = Ring::new(dir.path(), 60, Rational(1, 10)).unwrap();
        fill(&mut ring, 0, 3);
        let snap = ring.snapshot(60).unwrap().unwrap();
        assert_eq!(snap.segments.len(), 3);
        assert!(snap.lead.is_none());
    }

    #[test]
    fn empty_ring_has_no_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let mut ring = Ring::new(dir.path(), 60, Rational(1, 10)).unwrap();
        // Audio before the first keyframe is dropped.
        ring.write(1, &video(0, true)).unwrap();
        assert!(ring.snapshot(10).unwrap().is_none());
    }

    #[test]
    fn pinned_segments_are_not_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let mut ring = Ring::new(dir.path(), 2, Rational(1, 10)).unwrap();
        fill(&mut ring, 0, 5);
        let snap = ring.snapshot(2).unwrap().unwrap();
        fill(&mut ring, 5, 10);
        assert!(snap.segments.iter().all(|p| p.exists()));
        drop(snap);
        fill(&mut ring, 15, 1);
        assert_eq!(segment_files(dir.path()), 4);
    }

    #[test]
    fn old_runs_are_cleaned_but_other_files_stay() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("seg-00000042.bin"), b"old").unwrap();
        std::fs::write(dir.path().join("notes.txt"), b"mine").unwrap();
        let mut ring = Ring::new(dir.path(), 5, Rational(1, 10)).unwrap();
        assert!(!dir.path().join("seg-00000042.bin").exists());
        assert!(dir.path().join("notes.txt").exists());
        fill(&mut ring, 0, 2);
        ring.clear();
        assert_eq!(segment_files(dir.path()), 1);
    }

    #[test]
    fn clearing_keeps_what_a_clip_is_saved_from() {
        let dir = tempfile::tempdir().unwrap();
        let mut ring = Ring::new(dir.path(), 5, Rational(1, 10)).unwrap();
        fill(&mut ring, 0, 4);
        let snap = ring.snapshot(5).unwrap().unwrap();
        // The buffer is turned off (or the engine stops) while the clip is still being saved.
        ring.clear();
        assert!(snap.segments.iter().all(|p| p.exists()));
        drop(snap);
        ring.collect();
        assert_eq!(segment_files(dir.path()), 0);
    }

    #[test]
    fn a_failed_write_ends_the_segment_and_a_keyframe_starts_the_next() {
        let dir = tempfile::tempdir().unwrap();
        let mut ring = Ring::new(dir.path(), 60, Rational(1, 10)).unwrap();
        fill(&mut ring, 0, 1);
        ring.abandon_current();
        assert!(!ring.is_writing());
        // Without a keyframe nothing is written.
        ring.write(VIDEO_STREAM, &video(10, false)).unwrap();
        assert!(!ring.is_writing());
        fill(&mut ring, 1, 2);
        assert!(ring.is_writing());
        let snap = ring.snapshot(60).unwrap().unwrap();
        assert_eq!(snap.segments.len(), 3);
        assert_eq!(read_segment(&snap.segments[0]).unwrap().len(), 20);
    }

    #[test]
    fn segment_names() {
        assert!(is_segment_name("seg-00000001.bin"));
        assert!(!is_segment_name("seg-1.bin"));
        assert!(!is_segment_name("seg-0000000x.bin"));
        assert!(!is_segment_name("clip.mp4"));
    }
}
