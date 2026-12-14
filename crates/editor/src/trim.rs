//! Trimming: packets copied from the keyframe before the start, or re-encoded frame-exact.

use std::collections::HashMap;
use std::path::Path;

use ffmpeg_next::media::Type as Kind;
use ffmpeg_next::{Packet, Rational, format};

use crate::mux::Muxer;
use crate::video::{VideoIn, VideoOut, h264_encoder};
use crate::{EditError, Job, Range, muxer_for, write_atomically};

/// Streams keep reading this long past the end, so late audio packets are not lost.
const TAIL: f64 = 2.0;

/// Keeps `range` of `src` in `dst` without re-encoding. The cut starts at the keyframe at or
/// before `range.start` (within a second for our clips), so the clip may start a little early.
pub fn trim_copy(src: &Path, dst: &Path, range: Range, job: &Job<'_>) -> Result<(), EditError> {
    if range.is_empty() {
        return Err(EditError::EmptyRange);
    }
    media::init()?;
    let mut input = format::input(src)?;
    let start = player::file_start(&input);
    let video = input
        .streams()
        .best(Kind::Video)
        .ok_or(EditError::NoVideo)?
        .index();
    let kept: Vec<usize> = input
        .streams()
        .filter(|s| matches!(s.parameters().medium(), Kind::Video | Kind::Audio))
        .map(|s| s.index())
        .collect();
    seek(&mut input, start, range.start);

    write_atomically(dst, |part| {
        let mut mux = Muxer::create(part, muxer_for(dst))?;
        let mut map = HashMap::new();
        for &index in &kept {
            if let Some(stream) = input.stream(index) {
                map.insert(index, mux.add_copy(&stream)?);
            }
        }
        mux.start()?;

        let mut cut: Option<f64> = None;
        let mut waiting: Vec<(usize, Packet, Rational, f64)> = Vec::new();
        for (stream, packet) in input.packets() {
            job.check()?;
            let Some(&out) = map.get(&stream.index()) else {
                continue;
            };
            let tb = stream.time_base();
            let t = time_of(&packet, tb, start);
            if stream.index() == video {
                if t >= range.end + TAIL {
                    break;
                }
                if cut.is_none() {
                    if !packet.is_key() {
                        continue;
                    }
                    cut = Some(t);
                    for (o, p, b, pt) in waiting.drain(..) {
                        if pt >= t - 1e-3 {
                            write_shifted(&mut mux, o, p, b, t)?;
                        }
                    }
                }
                if t >= range.end {
                    continue;
                }
            } else if t >= range.end {
                continue;
            }
            match cut {
                Some(c) if t >= c - 1e-3 => write_shifted(&mut mux, out, packet, tb, c)?,
                Some(_) => {}
                None => waiting.push((out, packet, tb, t)),
            }
            (job.progress)(((t - range.start) / range.len()).clamp(0.0, 1.0) as f32);
        }
        if cut.is_none() {
            return Err(EditError::EmptyRange);
        }
        mux.finish()
    })
}

/// Keeps exactly `range`: video is re-encoded to H.264 from the first frame at `range.start`;
/// sound is copied.
pub fn trim_precise(src: &Path, dst: &Path, range: Range, job: &Job<'_>) -> Result<(), EditError> {
    if range.is_empty() {
        return Err(EditError::EmptyRange);
    }
    media::init()?;
    let name = h264_encoder().ok_or(EditError::NoEncoder)?;
    let mut input = format::input(src)?;
    let start = player::file_start(&input);
    let stream = input
        .streams()
        .best(Kind::Video)
        .ok_or(EditError::NoVideo)?;
    let video = stream.index();
    let mut decoder = VideoIn::new(&stream, start)?;
    let params = stream.parameters();
    // SAFETY: plain fields of valid codec parameters owned by the stream.
    let (width, height, bitrate) = unsafe {
        let p = params.as_ptr();
        (
            (*p).width.max(2) as u32,
            (*p).height.max(2) as u32,
            (*p).bit_rate,
        )
    };
    let fps = frame_rate(&stream);
    let bitrate = if bitrate > 0 {
        bitrate as u64
    } else {
        estimate_bitrate(src, &input)
    }
    .clamp(2_000_000, 80_000_000);
    let audio: Vec<usize> = input
        .streams()
        .filter(|s| s.parameters().medium() == Kind::Audio)
        .map(|s| s.index())
        .collect();
    let mut encoder = VideoOut::open(name, width, height, fps, bitrate, false)?;
    seek(&mut input, start, range.start);

    write_atomically(dst, |part| {
        let mut mux = Muxer::create(part, muxer_for(dst))?;
        let video_out = mux.add_encoded(encoder.parameters(), encoder.time_base())?;
        let mut map = HashMap::new();
        for &index in &audio {
            if let Some(stream) = input.stream(index) {
                map.insert(index, mux.add_copy(&stream)?);
            }
        }
        mux.start()?;
        let base = encoder.time_base();
        let mut frames = 0usize;
        let mut encode = |picture: &ffmpeg_next::frame::Video,
                          t: f64,
                          encoder: &mut VideoOut,
                          mux: &mut Muxer|
         -> Result<(), EditError> {
            if t < range.start - 1e-4 || t >= range.end {
                return Ok(());
            }
            frames += 1;
            encoder.encode(picture, t - range.start, &mut |p| {
                mux.write(video_out, p, base)
            })
        };
        for (stream, packet) in input.packets() {
            job.check()?;
            let tb = stream.time_base();
            let t = time_of(&packet, tb, start);
            if stream.index() == video {
                if t >= range.end + TAIL {
                    break;
                }
                decoder.decode(Some(&packet), &mut |pic, ft| {
                    encode(pic, ft, &mut encoder, &mut mux)
                })?;
                (job.progress)(((t - range.start) / range.len()).clamp(0.0, 1.0) as f32);
            } else if let Some(&out) = map.get(&stream.index())
                && t >= range.start - 1e-3
                && t < range.end
            {
                write_shifted(&mut mux, out, packet, tb, range.start)?;
            }
        }
        decoder.decode(None, &mut |pic, ft| encode(pic, ft, &mut encoder, &mut mux))?;
        encoder.finish(&mut |p| mux.write(video_out, p, base))?;
        if frames == 0 {
            return Err(EditError::EmptyRange);
        }
        mux.finish()
    })
}

/// Seeks to the keyframe at or before `at` seconds.
pub(crate) fn seek(input: &mut format::context::Input, file_start: f64, at: f64) {
    let ts = ((at.max(0.0) + file_start) * f64::from(ffmpeg_next::ffi::AV_TIME_BASE)) as i64;
    if let Err(err) = input.seek(ts, ..ts) {
        tracing::debug!(error = %err, "seek failed, reading from the start");
    }
}

pub(crate) fn time_of(packet: &Packet, tb: Rational, file_start: f64) -> f64 {
    let pts = packet.pts().or(packet.dts()).unwrap_or(0);
    pts as f64 * f64::from(tb) - file_start
}

/// Moves a copied packet so that `zero` seconds become 0.
fn write_shifted(
    mux: &mut Muxer,
    out: usize,
    mut packet: Packet,
    tb: Rational,
    zero: f64,
) -> Result<(), EditError> {
    let shift = (zero / f64::from(tb)).round() as i64;
    packet.set_pts(packet.pts().map(|p| p - shift));
    packet.set_dts(packet.dts().map(|d| d - shift));
    mux.write(out, packet, tb)
}

pub(crate) fn frame_rate(stream: &ffmpeg_next::format::stream::Stream<'_>) -> f64 {
    [stream.rate(), stream.avg_frame_rate()]
        .into_iter()
        .find(|r| r.numerator() > 0 && r.denominator() > 0 && f64::from(*r) <= 240.0)
        .map_or(30.0, f64::from)
}

/// Bits per second from the file size, when the stream does not say.
fn estimate_bitrate(src: &Path, input: &format::context::Input) -> u64 {
    let seconds = input.duration().max(1) as f64 / f64::from(ffmpeg_next::ffi::AV_TIME_BASE);
    let bytes = std::fs::metadata(src).map(|m| m.len()).unwrap_or(0);
    (bytes as f64 * 8.0 / seconds.max(0.1) * 0.9) as u64
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use media::fixtures::write_clip;

    use super::*;

    fn clip(dir: &Path) -> std::path::PathBuf {
        let path = dir.join("clip.mp4");
        write_clip(
            &path,
            4,
            320,
            180,
            30,
            &[("Mix", 300.0), ("Game", 440.0), ("Microphone", 880.0)],
        )
        .unwrap();
        path
    }

    fn info(path: &Path) -> (f64, usize, Vec<String>) {
        let input = format::input(path).unwrap();
        let names = input
            .streams()
            .map(|s| s.metadata().get("handler_name").unwrap_or("").to_owned())
            .collect();
        (
            input.duration() as f64 / 1e6,
            input.streams().count(),
            names,
        )
    }

    #[test]
    fn copy_trim_keeps_every_track_and_starts_at_a_keyframe() {
        let dir = tempfile::tempdir().unwrap();
        let src = clip(dir.path());
        let dst = dir.path().join("cut.mp4");
        let cancel = AtomicBool::new(false);
        let job = Job {
            progress: &|_| {},
            cancel: &cancel,
        };
        trim_copy(
            &src,
            &dst,
            Range {
                start: 1.5,
                end: 3.0,
            },
            &job,
        )
        .unwrap();
        let (duration, streams, names) = info(&dst);
        // Keyframes are 1 s apart: the cut starts at 1.0.
        assert!((duration - 2.0).abs() < 0.15, "{duration}");
        assert_eq!(streams, 4);
        assert!(names.contains(&"Microphone".to_owned()));
        assert!(!crate::part_path(&dst).exists());
    }

    #[test]
    fn precise_trim_is_exact() {
        let dir = tempfile::tempdir().unwrap();
        let src = clip(dir.path());
        let dst = dir.path().join("exact.mp4");
        let cancel = AtomicBool::new(false);
        let last = std::sync::Mutex::new(0.0f32);
        let job = Job {
            progress: &|p| *last.lock().unwrap() = p,
            cancel: &cancel,
        };
        trim_precise(
            &src,
            &dst,
            Range {
                start: 1.5,
                end: 3.0,
            },
            &job,
        )
        .unwrap();
        let (duration, streams, _) = info(&dst);
        assert!((duration - 1.5).abs() < 0.1, "{duration}");
        assert_eq!(streams, 4);
        assert!(*last.lock().unwrap() > 0.9);
        let probe = media::probe(&dst).unwrap();
        assert_eq!((probe.width, probe.height), (320, 180));
    }

    #[test]
    fn cancel_stops_and_leaves_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let src = clip(dir.path());
        let dst = dir.path().join("cancelled.mp4");
        let cancel = AtomicBool::new(true);
        let job = Job {
            progress: &|_| {},
            cancel: &cancel,
        };
        assert!(matches!(
            trim_precise(
                &src,
                &dst,
                Range {
                    start: 0.0,
                    end: 3.0
                },
                &job
            ),
            Err(EditError::Cancelled)
        ));
        assert!(!dst.exists());
        assert!(!crate::part_path(&dst).exists());
    }

    #[test]
    fn empty_range_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let src = clip(dir.path());
        let cancel = AtomicBool::new(false);
        let job = Job {
            progress: &|_| {},
            cancel: &cancel,
        };
        let dst = dir.path().join("x.mp4");
        assert!(matches!(
            trim_copy(
                &src,
                &dst,
                Range {
                    start: 2.0,
                    end: 2.0
                },
                &job
            ),
            Err(EditError::EmptyRange)
        ));
    }
}
