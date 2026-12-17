//! Regular recording: packets from the moment it starts until it stops, straight into a file.
//!
//! The file is written as `<name>.rec` in a format that stays readable if the app or the PC
//! crashes (fragmented MP4 or MKV) and gets its real name when recording stops. Files left
//! behind by a crash get their names back with [`recover_recordings`].

use std::path::{Path, PathBuf};

use ffmpeg_next::{Dictionary, Packet, Rational, ffi, format};
use kuroclip_core::settings::Container;

use crate::ReplayError;
use crate::clip::{StreamInfo, muxer};
use crate::ring::VIDEO_STREAM;

/// Suffix of a recording that is still being written.
pub const RECORDING_SUFFIX: &str = "rec";
/// Audio that comes before the first video keyframe waits here; a keyframe comes every second.
const MAX_PENDING: usize = 1024;

/// A recording in progress.
pub(crate) struct Recording {
    path: PathBuf,
    tmp: PathBuf,
    output: format::context::Output,
    streams: Vec<StreamInfo>,
    out_bases: Vec<Rational>,
    /// Per-stream timestamp shift, known from the first video keyframe.
    offsets: Option<Vec<i64>>,
    pending: Vec<(u8, Packet)>,
    /// Seconds of video written, from the last video packet.
    seconds: f64,
}

impl Recording {
    /// Opens `<path>.rec` for writing.
    pub fn start(
        streams: Vec<StreamInfo>,
        path: PathBuf,
        container: Container,
    ) -> Result<Self, ReplayError> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = recording_path(&path);
        let mut output = format::output_as(&tmp, muxer(container))?;
        for info in &streams {
            let mut stream = output.add_stream(info.parameters.id())?;
            stream.set_parameters(info.parameters.clone());
            stream.set_time_base(info.time_base);
            let mut meta = Dictionary::new();
            meta.set("title", info.title);
            meta.set("handler_name", info.title);
            stream.set_metadata(meta);
            // SAFETY: plain fields of a stream that belongs to `output`, set before the header.
            unsafe {
                let raw = stream.as_mut_ptr();
                (*(*raw).codecpar).codec_tag = 0;
                (*raw).disposition = if info.default {
                    ffi::AV_DISPOSITION_DEFAULT
                } else {
                    0
                };
            }
        }
        let mut options = Dictionary::new();
        if container == Container::Mp4 {
            // A fragment per keyframe: a crash loses at most the last second.
            options.set("movflags", "+frag_keyframe+empty_moov+default_base_moof");
        }
        let header = output.write_header_with(options).map(|_| ());
        if let Err(err) = header {
            drop(output);
            let _ = std::fs::remove_file(&tmp);
            return Err(err.into());
        }
        let out_bases = output.streams().map(|s| s.time_base()).collect();
        Ok(Self {
            path,
            tmp,
            output,
            streams,
            out_bases,
            offsets: None,
            pending: Vec::new(),
            seconds: 0.0,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Seconds of video in the file so far.
    pub fn seconds(&self) -> f64 {
        self.seconds
    }

    pub fn write(&mut self, stream: u8, packet: &Packet) -> Result<(), ReplayError> {
        if usize::from(stream) >= self.streams.len() {
            return Ok(());
        }
        if self.offsets.is_none() {
            if stream == VIDEO_STREAM && packet.is_key() {
                let start = self.time(stream, packet.pts().unwrap_or(0));
                self.offsets = Some(
                    self.streams
                        .iter()
                        .map(|s| (start / f64::from(s.time_base)).round() as i64)
                        .collect(),
                );
                self.put(stream, packet.clone())?;
                for (stream, packet) in std::mem::take(&mut self.pending) {
                    self.put(stream, packet)?;
                }
            } else if stream != VIDEO_STREAM && self.pending.len() < MAX_PENDING {
                self.pending.push((stream, packet.clone()));
            }
            return Ok(());
        }
        self.put(stream, packet.clone())
    }

    /// Writes one packet with its time moved so the recording starts at 0; earlier ones are dropped.
    fn put(&mut self, stream: u8, mut packet: Packet) -> Result<(), ReplayError> {
        let index = usize::from(stream);
        let Some(offset) = self.offsets.as_ref().map(|o| o[index]) else {
            return Ok(());
        };
        let pts = packet.pts().unwrap_or(0) - offset;
        if pts < 0 {
            return Ok(());
        }
        packet.set_pts(Some(pts));
        packet.set_dts(packet.dts().map(|dts| dts - offset));
        if stream == VIDEO_STREAM {
            self.seconds =
                (pts + packet.duration().max(1)) as f64 * f64::from(self.streams[index].time_base);
        }
        packet.set_stream(index);
        packet.set_position(-1);
        packet.rescale_ts(self.streams[index].time_base, self.out_bases[index]);
        let key = stream == VIDEO_STREAM && packet.is_key();
        packet.write_interleaved(&mut self.output)?;
        if key {
            // A keyframe closes a fragment: put it on disk now, not when the write buffer fills.
            // SAFETY: `pb` is the open file of `output`, which lives as long as `self`.
            unsafe {
                let pb = (*self.output.as_mut_ptr()).pb;
                if !pb.is_null() {
                    ffi::avio_flush(pb);
                }
            }
        }
        Ok(())
    }

    fn time(&self, stream: u8, pts: i64) -> f64 {
        pts as f64 * f64::from(self.streams[usize::from(stream)].time_base)
    }

    /// Closes the file and gives it its real name. A recording with no video is deleted.
    pub fn finish(mut self) -> Result<Option<PathBuf>, ReplayError> {
        if self.offsets.is_none() {
            drop(self.output);
            std::fs::remove_file(&self.tmp)?;
            return Ok(None);
        }
        let trailer = self.output.write_trailer();
        drop(self.output);
        if let Err(err) = trailer {
            // The fragments written so far are still readable: keep them under the real name.
            tracing::warn!(error = %err, "recording trailer was not written");
        }
        std::fs::rename(&self.tmp, &self.path)?;
        Ok(Some(self.path))
    }
}

/// `<path>.rec`: the name while recording.
pub fn recording_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".");
    name.push(RECORDING_SUFFIX);
    path.with_file_name(name)
}

/// Gives recordings left by a crash (`*.mp4.rec`, `*.mkv.rec` in `dir`) their names back.
/// Returns the recovered files. Must not run while this app records into `dir`.
pub fn recover_recordings(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut recovered = Vec::new();
    for entry in entries.flatten() {
        let tmp = entry.path();
        if tmp.extension().is_none_or(|e| e != RECORDING_SUFFIX) {
            continue;
        }
        let real = tmp.with_extension("");
        let is_video = real
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("mp4") || e.eq_ignore_ascii_case("mkv"));
        if !is_video {
            continue;
        }
        let target = free_name(&real);
        let mkv = real
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("mkv"));
        let result = if mkv {
            recover_matroska(&tmp, &target)
        } else {
            // A fragmented MP4 keeps its length in the fragments: the name is all it needs.
            std::fs::rename(&tmp, &target)
        };
        match result {
            Ok(()) => {
                tracing::info!(path = %target.display(), "recording recovered after a crash");
                recovered.push(target);
            }
            Err(err) => {
                tracing::warn!(error = %err, path = %tmp.display(), "cannot recover recording")
            }
        }
    }
    recovered
}

/// A Matroska recording cut off by a crash has no length and no seek index (both are written
/// at the end), so players show 0:00 and cannot seek or trim it. Its packets are copied into a
/// complete file; the cut-off original goes to the recycle bin. If copying fails, the original
/// just gets its name back, as before.
fn recover_matroska(tmp: &Path, target: &Path) -> std::io::Result<()> {
    let part = crate::clip::part_path(target);
    if let Err(err) = remux(tmp, &part, "matroska") {
        tracing::warn!(error = %err, path = %tmp.display(), "cannot rebuild the recording, keeping it as it is");
        let _ = std::fs::remove_file(&part);
        return std::fs::rename(tmp, target);
    }
    std::fs::rename(&part, target)?;
    if let Err(err) = to_recycle_bin(tmp) {
        // Too large for the recycle bin, say: it stays, under a name that is not recovered again.
        let kept = free_name(&original_name(target));
        tracing::warn!(error = %err, path = %kept.display(), "the cut-off original stays next to the rebuilt recording");
        std::fs::rename(tmp, &kept)?;
    }
    Ok(())
}

/// Moves `path` to the recycle bin, on a thread of its own: the recycle bin needs a COM
/// apartment of its own kind, and the calling thread may already be in another one.
fn to_recycle_bin(path: &Path) -> Result<(), String> {
    let path = path.to_path_buf();
    std::thread::Builder::new()
        .name("recycle".into())
        .spawn(move || trash::delete(&path).map_err(|err| err.to_string()))
        .map_err(|err| err.to_string())?
        .join()
        .map_err(|_| "the recycle bin call failed".to_owned())?
}

/// "<stem> (original).<ext>" next to `path`.
fn original_name(path: &Path) -> PathBuf {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = path
        .extension()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    path.with_file_name(format!("{stem} (original).{ext}"))
}

/// Copies every packet of `from` into a new `to` (`muxer` format), without re-encoding.
fn remux(from: &Path, to: &Path, muxer: &str) -> Result<(), ReplayError> {
    media::init()?;
    let mut input = format::input(from)?;
    let mut output = format::output_as(to, muxer)?;
    let mut in_bases = Vec::new();
    for stream in input.streams() {
        let mut copy = output.add_stream(stream.parameters().id())?;
        copy.set_parameters(stream.parameters());
        copy.set_time_base(stream.time_base());
        copy.set_metadata(stream.metadata().to_owned());
        let disposition = stream.disposition().bits();
        // SAFETY: plain fields of a stream of `output`, set before the header.
        unsafe {
            let raw = copy.as_mut_ptr();
            (*(*raw).codecpar).codec_tag = 0;
            (*raw).disposition = disposition;
        }
        in_bases.push(stream.time_base());
    }
    output.write_header()?;
    let out_bases: Vec<Rational> = output.streams().map(|s| s.time_base()).collect();
    for (stream, mut packet) in input.packets() {
        let index = stream.index();
        let (Some(&from_base), Some(&to_base)) = (in_bases.get(index), out_bases.get(index)) else {
            continue;
        };
        packet.rescale_ts(from_base, to_base);
        packet.set_stream(index);
        packet.set_position(-1);
        packet.write_interleaved(&mut output)?;
    }
    output.write_trailer()?;
    Ok(())
}

/// `path`, or "<stem> (2).<ext>" and so on when it is taken.
fn free_name(path: &Path) -> PathBuf {
    if !path.exists() {
        return path.to_path_buf();
    }
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let ext = path
        .extension()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    (2..)
        .map(|n| path.with_file_name(format!("{stem} ({n}).{ext}")))
        .find(|p| !p.exists())
        .unwrap_or_else(|| path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use capture::{Gpu, Session, Target, init_thread};
    use encoder::{AudioEncoder, EncoderConfig, FRAME_SAMPLES, VideoEncoder};

    use super::*;

    #[test]
    fn recording_names() {
        let path = Path::new("x").join("Rec 1.mp4");
        assert_eq!(recording_path(&path), Path::new("x").join("Rec 1.mp4.rec"));
    }

    #[test]
    fn crash_leftovers_get_their_names_back() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("A.mp4.rec"), b"x").unwrap();
        std::fs::write(dir.path().join("B.mkv.rec"), b"x").unwrap();
        std::fs::write(dir.path().join("B.mkv"), b"taken").unwrap();
        std::fs::write(dir.path().join("C.txt.rec"), b"x").unwrap();
        let mut found: Vec<String> = recover_recordings(dir.path())
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        found.sort();
        assert_eq!(found, ["A.mp4", "B (2).mkv"]);
        assert!(dir.path().join("C.txt.rec").exists());
    }

    struct Encoders {
        video: VideoEncoder,
        audio: AudioEncoder,
        frame: capture::Frame,
        blocks: i64,
    }

    fn encoders() -> (Encoders, Vec<StreamInfo>) {
        init_thread();
        let gpu = Arc::new(Gpu::new().unwrap());
        let session = Session::start(Arc::clone(&gpu), &Target::Monitor(None)).unwrap();
        let frame = session.wait_frame(Duration::from_secs(3)).unwrap();
        let video = VideoEncoder::new(
            Arc::clone(&gpu),
            &EncoderConfig {
                name: media::probe_encoders().h264.unwrap().into(),
                width: 640,
                height: 360,
                fps: 30,
                bitrate: 2_000_000,
            },
        )
        .unwrap();
        let audio = AudioEncoder::new(128_000).unwrap();
        let streams = vec![
            StreamInfo {
                parameters: video.parameters(),
                time_base: video.time_base(),
                title: "Video",
                default: true,
            },
            StreamInfo {
                parameters: audio.parameters(),
                time_base: audio.time_base(),
                title: "Mix",
                default: true,
            },
        ];
        (
            Encoders {
                video,
                audio,
                frame,
                blocks: 0,
            },
            streams,
        )
    }

    /// Encodes frames `from..to` (30 fps) with matching audio, in arrival order.
    fn packets(enc: &mut Encoders, from: i64, to: i64) -> Vec<(u8, Packet)> {
        let mut out = Vec::new();
        let block = vec![0.1f32; FRAME_SAMPLES * 2];
        for pts in from..to {
            while (enc.blocks + 1) * FRAME_SAMPLES as i64 <= pts * 1600 {
                enc.audio
                    .encode(&block, enc.blocks * FRAME_SAMPLES as i64)
                    .unwrap();
                enc.audio.receive(&mut |p| out.push((1u8, p)));
                enc.blocks += 1;
            }
            enc.video.encode(&enc.frame, pts).unwrap();
            enc.video.receive(&mut |p| out.push((0u8, p)));
        }
        out
    }

    #[test]
    fn records_from_the_first_keyframe() {
        let (mut enc, streams) = encoders();
        let dir = tempfile::tempdir().unwrap();
        // Recording starts mid-stream: the frames before the next keyframe are skipped.
        let _ = packets(&mut enc, 0, 10);
        let mut next = 10;
        for container in [Container::Mp4, Container::Mkv] {
            let path = dir
                .path()
                .join(format!("rec.{}", crate::clip::extension(container)));
            let mut rec = Recording::start(streams.clone(), path.clone(), container).unwrap();
            assert!(recording_path(&path).exists());
            for (stream, packet) in packets(&mut enc, next, next + 90) {
                rec.write(stream, &packet).unwrap();
            }
            next += 90;
            assert!(rec.seconds() > 1.5, "{}", rec.seconds());
            let saved = rec.finish().unwrap().unwrap();
            assert_eq!(saved, path);
            assert!(!recording_path(&path).exists());
            let input = format::input(&path).unwrap();
            assert_eq!(input.streams().count(), 2);
            let seconds = input.duration() as f64 / f64::from(ffi::AV_TIME_BASE);
            assert!((1.5..=3.2).contains(&seconds), "{container:?}: {seconds} s");
        }
    }

    #[test]
    fn a_cut_off_recording_is_still_readable() {
        let (mut enc, streams) = encoders();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("crash.mp4");
        let mut rec = Recording::start(streams, path.clone(), Container::Mp4).unwrap();
        for (stream, packet) in packets(&mut enc, 0, 100) {
            rec.write(stream, &packet).unwrap();
        }
        // A crash: the trailer is never written, only the fragments so far are on disk.
        let crashed = tempfile::tempdir().unwrap();
        let copy = crashed.path().join("crash.mp4");
        std::fs::copy(&rec.tmp, recording_path(&copy)).unwrap();
        drop(rec);
        let recovered = recover_recordings(crashed.path());
        assert_eq!(recovered, vec![copy.clone()]);
        let info = media::probe(&copy).unwrap();
        assert_eq!((info.width, info.height), (640, 360));
        assert!(
            info.duration.unwrap_or_default() >= Duration::from_secs(1),
            "{info:?}"
        );
    }

    /// Matroska writes the length and the seek index only at the end: a recording cut off by
    /// a crash must still come back with a length, or the player cannot seek or trim it.
    #[test]
    fn a_cut_off_mkv_recording_gets_its_length_back() {
        let (mut enc, streams) = encoders();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("crash.mkv");
        let mut rec = Recording::start(streams, path.clone(), Container::Mkv).unwrap();
        for (stream, packet) in packets(&mut enc, 0, 100) {
            rec.write(stream, &packet).unwrap();
        }
        let crashed = tempfile::tempdir().unwrap();
        let copy = crashed.path().join("crash.mkv");
        // SAFETY: the muxer's own file context; this only pushes its buffer to the file, as a
        // crash would leave it after the last keyframe.
        unsafe {
            let pb = (*rec.output.as_mut_ptr()).pb;
            ffmpeg_next::ffi::avio_flush(pb);
        }
        std::fs::copy(&rec.tmp, recording_path(&copy)).unwrap();
        drop(rec);
        let recovered = recover_recordings(crashed.path());
        assert_eq!(recovered, vec![copy.clone()]);
        let info = media::probe(&copy).unwrap();
        assert!(
            info.duration.unwrap_or_default() >= Duration::from_secs(1),
            "{info:?}"
        );
        assert!(!recording_path(&copy).exists());
    }

    #[test]
    fn a_recording_without_video_leaves_no_file() {
        let (enc, streams) = encoders();
        drop(enc);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("empty.mkv");
        let rec = Recording::start(streams, path.clone(), Container::Mkv).unwrap();
        assert_eq!(rec.finish().unwrap(), None);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
