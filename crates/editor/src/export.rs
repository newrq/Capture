//! "For Discord": a clip re-encoded to H.264 + AAC in MP4 that fits a size limit.

use std::path::Path;

use encoder::{AudioEncoder, FRAME_SAMPLES};
use ffmpeg_next::format;
use ffmpeg_next::media::Type as Kind;
use player::Layout;
use player::sound::{AudioTrack, RATE, TrackBuf, mix};

use crate::mux::Muxer;
use crate::plan::{ExportPlan, plan_export};
use crate::trim::{frame_rate, seek, time_of};
use crate::video::{VideoIn, VideoOut, h264_encoder};
use crate::{EditError, Job, Range, write_atomically};

/// Streams keep reading this long past the end, so late audio packets are not lost.
const TAIL: f64 = 2.0;

/// What to export.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExportJob {
    pub range: Range,
    pub limit_bytes: u64,
    /// Track volumes from the player; both go into one track.
    pub game_gain: f32,
    pub mic_gain: f32,
}

/// Writes `dst` and returns the plan used and the file size. A file that came out over the
/// limit is encoded once more with a lower bitrate.
pub fn export(
    src: &Path,
    dst: &Path,
    job: &ExportJob,
    ctl: &Job<'_>,
) -> Result<(ExportPlan, u64), EditError> {
    if job.range.is_empty() {
        return Err(EditError::EmptyRange);
    }
    media::init()?;
    let mut plan = {
        let input = format::input(src)?;
        let stream = input
            .streams()
            .best(Kind::Video)
            .ok_or(EditError::NoVideo)?;
        let params = stream.parameters();
        // SAFETY: plain fields of valid codec parameters owned by the stream.
        let (w, h) = unsafe { ((*params.as_ptr()).width, (*params.as_ptr()).height) };
        plan_export(
            job.range.len(),
            w.max(2) as u32,
            h.max(2) as u32,
            frame_rate(&stream),
            job.limit_bytes,
        )
    };
    for pass in 0..2 {
        write_atomically(dst, |part| encode(src, part, job, &plan, ctl))?;
        let size = std::fs::metadata(dst)?.len();
        if size <= job.limit_bytes || pass == 1 {
            return Ok((plan, size));
        }
        let scale = job.limit_bytes as f64 * 0.93 / size as f64;
        tracing::info!(
            size,
            limit = job.limit_bytes,
            "export too big, encoding again"
        );
        plan.video_bitrate = ((plan.video_bitrate as f64 * scale) as u64).max(50_000);
    }
    Err(EditError::EmptyRange)
}

fn encode(
    src: &Path,
    dst: &Path,
    job: &ExportJob,
    plan: &ExportPlan,
    ctl: &Job<'_>,
) -> Result<(), EditError> {
    let name = h264_encoder().ok_or(EditError::NoEncoder)?;
    let range = job.range;
    let mut input = format::input(src)?;
    let start = player::file_start(&input);
    let stream = input
        .streams()
        .best(Kind::Video)
        .ok_or(EditError::NoVideo)?;
    let video = stream.index();
    let mut decoder = VideoIn::new(&stream, start)?;
    let mut encoder = VideoOut::open(
        name,
        plan.width,
        plan.height,
        plan.fps,
        plan.video_bitrate,
        true,
    )?;

    let indices = match player::layout_of(&input) {
        Layout::NoAudio => vec![],
        Layout::Single(i) => vec![i],
        Layout::GameMic { game, mic } => vec![game, mic],
    };
    let first = (range.start * RATE as f64).round() as i64;
    let mut tracks = Vec::new();
    let mut bufs = Vec::new();
    for (index, gain) in indices.into_iter().zip([job.game_gain, job.mic_gain]) {
        if let Some(stream) = input.stream(index) {
            tracks.push(AudioTrack::new(&stream, start)?);
            bufs.push((TrackBuf::new(first), gain));
        }
    }
    let mut aac = if tracks.is_empty() {
        None
    } else {
        Some(AudioEncoder::new(plan.audio_bitrate as usize)?)
    };
    let total_samples = (range.len() * RATE as f64).round() as i64;
    seek(&mut input, start, range.start);

    let mut mux = Muxer::create(dst, "mp4")?;
    let video_out = mux.add_encoded(encoder.parameters(), encoder.time_base())?;
    let audio_out = match &aac {
        Some(aac) => Some(mux.add_encoded(aac.parameters(), aac.time_base())?),
        None => None,
    };
    mux.start()?;
    let video_base = encoder.time_base();
    let audio_base = aac.as_ref().map(AudioEncoder::time_base);

    let step = 1.0 / plan.fps.max(1.0);
    let mut next_frame = range.start;
    let mut samples_done = 0i64;
    let mut mixed = Vec::new();

    let mut on_picture = |picture: &ffmpeg_next::frame::Video,
                          t: f64,
                          encoder: &mut VideoOut,
                          mux: &mut Muxer|
     -> Result<(), EditError> {
        // Frames before the start, after the end, or between kept frames at a lower rate.
        if t < range.start - 1e-4 || t >= range.end || t < next_frame - step * 0.5 {
            return Ok(());
        }
        next_frame += step;
        while next_frame <= t {
            next_frame += step;
        }
        encoder.encode(picture, t - range.start, &mut |p| {
            mux.write(video_out, p, video_base)
        })
    };

    for (stream, packet) in input.packets() {
        ctl.check()?;
        let tb = stream.time_base();
        let t = time_of(&packet, tb, start);
        if stream.index() == video {
            if t >= range.end + TAIL {
                break;
            }
            decoder.decode(Some(&packet), &mut |pic, ft| {
                on_picture(pic, ft, &mut encoder, &mut mux)
            })?;
            (ctl.progress)(((t - range.start) / range.len()).clamp(0.0, 1.0) as f32 * 0.99);
        } else if let Some(k) = tracks.iter().position(|a| a.index == stream.index()) {
            let buf = &mut bufs[k].0;
            tracks[k].send(&packet);
            tracks[k].receive(&mut |samples, pos| buf.push(samples, pos));
        }
        if let (Some(aac), Some(out), Some(base)) = (aac.as_mut(), audio_out, audio_base) {
            write_audio(
                aac,
                &mut bufs,
                &mut mixed,
                &mut samples_done,
                total_samples,
                &mut |p| mux.write(out, p, base),
            )?;
        }
    }
    decoder.decode(None, &mut |pic, ft| {
        on_picture(pic, ft, &mut encoder, &mut mux)
    })?;
    encoder.finish(&mut |p| mux.write(video_out, p, video_base))?;
    if let (Some(aac), Some(out), Some(base)) = (aac.as_mut(), audio_out, audio_base) {
        for (k, track) in tracks.iter_mut().enumerate() {
            track.send_eof();
            let buf = &mut bufs[k].0;
            track.receive(&mut |samples, pos| buf.push(samples, pos));
            buf.ended = true;
        }
        let mut sink = |p| mux.write(out, p, base);
        write_audio(
            aac,
            &mut bufs,
            &mut mixed,
            &mut samples_done,
            total_samples,
            &mut sink,
        )?;
        aac.finish(&mut |p| {
            let _ = sink(p);
        })?;
    }
    (ctl.progress)(1.0);
    mux.finish()
}

/// Mixes and encodes whole AAC blocks while every track has sound, up to `total` samples.
fn write_audio(
    aac: &mut AudioEncoder,
    bufs: &mut [(TrackBuf, f32)],
    mixed: &mut Vec<f32>,
    done: &mut i64,
    total: i64,
    sink: &mut impl FnMut(ffmpeg_next::Packet) -> Result<(), EditError>,
) -> Result<(), EditError> {
    let mut failed = None;
    while *done < total {
        let n = mix(bufs, FRAME_SAMPLES, mixed);
        if n == 0 {
            break;
        }
        // The last block may be short: AAC frames are always full, so pad with silence.
        mixed.resize(FRAME_SAMPLES * 2, 0.0);
        aac.encode(mixed, *done)?;
        aac.receive(&mut |p| {
            if failed.is_none()
                && let Err(err) = sink(p)
            {
                failed = Some(err);
            }
        });
        *done += n as i64;
        if n < FRAME_SAMPLES {
            break;
        }
    }
    failed.map_or(Ok(()), Err)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use media::fixtures::write_clip;

    use super::*;

    #[test]
    fn export_fits_the_limit_with_one_mixed_track() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("clip.mp4");
        write_clip(
            &src,
            4,
            640,
            360,
            30,
            &[("Mix", 300.0), ("Game", 440.0), ("Microphone", 880.0)],
        )
        .unwrap();
        let dst = dir.path().join("discord.mp4");
        let cancel = AtomicBool::new(false);
        let ctl = Job {
            progress: &|_| {},
            cancel: &cancel,
        };
        let job = ExportJob {
            range: Range {
                start: 1.0,
                end: 3.0,
            },
            limit_bytes: 1024 * 1024,
            game_gain: 1.0,
            mic_gain: 0.0,
        };
        let (plan, size) = export(&src, &dst, &job, &ctl).unwrap();
        assert!(size <= job.limit_bytes, "{size}");
        assert_eq!(std::fs::metadata(&dst).unwrap().len(), size);
        let input = format::input(&dst).unwrap();
        let kinds: Vec<_> = input.streams().map(|s| s.parameters().medium()).collect();
        assert_eq!(kinds, vec![Kind::Video, Kind::Audio]);
        let video = input.streams().best(Kind::Video).unwrap();
        assert_eq!(video.parameters().id(), ffmpeg_next::codec::Id::H264);
        let seconds = input.duration() as f64 / 1e6;
        assert!((seconds - 2.0).abs() < 0.15, "{seconds}");
        assert_eq!(plan.height, 360);
    }
}
