//! Turning ring segments into a clip file: packets are copied, never re-encoded.

use std::path::{Path, PathBuf};

use ffmpeg_next::{Dictionary, Rational, codec, ffi, format};
use kuroclip_core::settings::Container;

use crate::ReplayError;
use crate::ring::{Snapshot, VIDEO_STREAM};
use crate::segment::{Record, read_segment};

/// One stream of the recording: what the muxer needs to know about it.
#[derive(Clone)]
pub struct StreamInfo {
    pub parameters: codec::Parameters,
    pub time_base: Rational,
    /// Track name players show ("Mix", "Game", "Microphone").
    pub title: &'static str,
    /// Players pick this track first.
    pub default: bool,
}

pub fn extension(container: Container) -> &'static str {
    match container {
        Container::Mp4 => "mp4",
        Container::Mkv => "mkv",
    }
}

pub(crate) fn muxer(container: Container) -> &'static str {
    match container {
        Container::Mp4 => "mp4",
        Container::Mkv => "matroska",
    }
}

/// Writes the packets of `snapshot` to `out`. The file appears under its name only when done.
pub fn save_clip(
    streams: &[StreamInfo],
    snapshot: &Snapshot,
    out: &Path,
    container: Container,
) -> Result<(), ReplayError> {
    let mut records = Vec::new();
    for path in &snapshot.segments {
        records.extend(read_segment(path)?);
    }
    let lead = match &snapshot.lead {
        Some(path) => read_segment(path)?,
        None => Vec::new(),
    };
    let packets = clip_records(streams, lead, records)?;

    let tmp = part_path(out);
    let result = mux(streams, &packets, &tmp, container);
    match result {
        Ok(()) => {
            std::fs::rename(&tmp, out)?;
            Ok(())
        }
        Err(err) => {
            let _ = std::fs::remove_file(&tmp);
            Err(err)
        }
    }
}

fn part_path(out: &Path) -> PathBuf {
    let mut name = out.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    out.with_file_name(name)
}

/// The packets of a clip in order, with timestamps moved so the first video frame is at 0.
/// Audio from `lead` (the segment before) is used when it belongs after that frame.
fn clip_records(
    streams: &[StreamInfo],
    lead: Vec<Record>,
    records: Vec<Record>,
) -> Result<Vec<Record>, ReplayError> {
    let first_video = records
        .iter()
        .find(|r| r.stream == VIDEO_STREAM && r.key)
        .ok_or(ReplayError::Empty)?;
    let start = time(streams, first_video.stream, first_video.pts);
    let offsets: Vec<i64> = streams
        .iter()
        .map(|s| (start / f64::from(s.time_base)).round() as i64)
        .collect();

    let mut out: Vec<Record> = lead
        .into_iter()
        .filter(|r| r.stream != VIDEO_STREAM)
        .chain(records)
        .filter(|r| usize::from(r.stream) < streams.len())
        .filter(|r| r.stream == VIDEO_STREAM || time(streams, r.stream, r.pts) >= start - 1e-6)
        .collect();
    // Video before the first keyframe cannot be decoded.
    out.retain(|r| r.stream != VIDEO_STREAM || r.pts >= first_video_pts(&offsets));
    for r in &mut out {
        let offset = offsets[usize::from(r.stream)];
        r.pts -= offset;
        r.dts -= offset;
    }
    Ok(out)
}

fn first_video_pts(offsets: &[i64]) -> i64 {
    offsets.first().copied().unwrap_or(0)
}

fn time(streams: &[StreamInfo], stream: u8, pts: i64) -> f64 {
    pts as f64 * f64::from(streams[usize::from(stream)].time_base)
}

fn mux(
    streams: &[StreamInfo],
    packets: &[Record],
    path: &Path,
    container: Container,
) -> Result<(), ReplayError> {
    media::init()?;
    let mut output = format::output_as(path, muxer(container))?;
    for info in streams {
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
        // The index goes to the front, so the clip starts playing before it is fully loaded.
        options.set("movflags", "+faststart");
    }
    output.write_header_with(options)?;
    let out_bases: Vec<Rational> = output.streams().map(|s| s.time_base()).collect();
    for record in packets {
        let index = usize::from(record.stream);
        let mut packet = record.to_packet();
        packet.set_stream(index);
        packet.set_position(-1);
        packet.rescale_ts(streams[index].time_base, out_bases[index]);
        packet.write_interleaved(&mut output)?;
    }
    output.write_trailer()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use capture::{Gpu, Session, Target, init_thread};
    use encoder::{AudioEncoder, EncoderConfig, FRAME_SAMPLES, VideoEncoder};

    use super::*;
    use crate::ring::Ring;

    fn record(stream: u8, pts: i64, key: bool) -> Record {
        Record {
            stream,
            key,
            pts,
            dts: pts,
            duration: 1,
            data: vec![0],
        }
    }

    fn fake_streams() -> Vec<StreamInfo> {
        let info = |tb, title| StreamInfo {
            parameters: codec::Parameters::new(),
            time_base: tb,
            title,
            default: false,
        };
        vec![
            info(Rational(1, 10), "video"),
            info(Rational(1, 1000), "audio"),
        ]
    }

    #[test]
    fn clip_starts_at_the_first_keyframe() {
        let streams = fake_streams();
        let lead = vec![
            record(0, 15, false),
            record(1, 1900, true),
            record(1, 2100, true),
        ];
        let records = vec![
            record(0, 20, true),
            record(1, 2200, true),
            record(0, 21, false),
        ];
        let out = clip_records(&streams, lead, records).unwrap();
        let pairs: Vec<(u8, i64)> = out.iter().map(|r| (r.stream, r.pts)).collect();
        // Lead video and audio from before 2.0 s are gone; the rest shifts to start at 0.
        assert_eq!(pairs, vec![(1, 100), (0, 0), (1, 200), (0, 1)]);
    }

    #[test]
    fn no_keyframe_is_an_error() {
        let streams = fake_streams();
        assert!(matches!(
            clip_records(&streams, vec![], vec![record(1, 0, true)]),
            Err(ReplayError::Empty)
        ));
    }

    /// Real encoders into a ring, then a clip with 1 video and 3 audio tracks.
    #[test]
    fn saves_a_playable_clip() {
        init_thread();
        let dir = tempfile::tempdir().unwrap();
        let gpu = Arc::new(Gpu::new().unwrap());
        let session = Session::start(Arc::clone(&gpu), &Target::Monitor(None)).unwrap();
        let frame = session.wait_frame(Duration::from_secs(3)).unwrap();
        let name = media::probe_encoders().h264.unwrap();
        let mut video = VideoEncoder::new(
            Arc::clone(&gpu),
            &EncoderConfig {
                name: name.into(),
                width: 640,
                height: 360,
                fps: 30,
                bitrate: 2_000_000,
            },
        )
        .unwrap();
        let mut audio: Vec<AudioEncoder> = (0..3)
            .map(|_| AudioEncoder::new(128_000).unwrap())
            .collect();
        let mut ring = Ring::new(dir.path(), 60, video.time_base()).unwrap();
        let block = vec![0.1f32; FRAME_SAMPLES * 2];
        let mut written = Vec::new();
        let mut blocks = 0i64;
        for pts in 0..90i64 {
            video.encode(&frame, pts).unwrap();
            video.receive(&mut |p| written.push((0u8, p)));
            // 48000 / 30 = 1600 samples per frame; audio blocks follow the same clock.
            while (blocks + 1) * FRAME_SAMPLES as i64 <= pts * 1600 {
                for (i, enc) in audio.iter_mut().enumerate() {
                    enc.encode(&block, blocks * FRAME_SAMPLES as i64).unwrap();
                    enc.receive(&mut |p| written.push((i as u8 + 1, p)));
                }
                blocks += 1;
            }
            for (stream, packet) in written.drain(..) {
                ring.write(stream, &packet).unwrap();
            }
        }
        let titles = ["Mix", "Game", "Microphone"];
        let mut streams = vec![StreamInfo {
            parameters: video.parameters(),
            time_base: video.time_base(),
            title: "Video",
            default: true,
        }];
        for (enc, title) in audio.iter().zip(titles) {
            streams.push(StreamInfo {
                parameters: enc.parameters(),
                time_base: enc.time_base(),
                title,
                default: title == "Mix",
            });
        }
        let snap = ring.snapshot(60).unwrap().unwrap();
        for container in [Container::Mp4, Container::Mkv] {
            let out = dir.path().join(format!("clip.{}", extension(container)));
            save_clip(&streams, &snap, &out, container).unwrap();
            let input = format::input(&out).unwrap();
            let kinds: Vec<_> = input.streams().map(|s| s.parameters().medium()).collect();
            assert_eq!(
                kinds,
                vec![
                    ffmpeg_next::media::Type::Video,
                    ffmpeg_next::media::Type::Audio,
                    ffmpeg_next::media::Type::Audio,
                    ffmpeg_next::media::Type::Audio
                ]
            );
            let duration = input.duration() as f64 / f64::from(ffi::AV_TIME_BASE);
            assert!(
                (2.5..=3.2).contains(&duration),
                "{container:?} duration {duration}"
            );
            let info = media::probe(&out).unwrap();
            assert_eq!((info.width, info.height), (640, 360));
            assert!(!part_path(&out).exists());
        }
    }
}
