//! Small generated media files for tests. Uses only encoders present in the LGPL FFmpeg build.

use std::path::Path;

use ffmpeg_next::{Packet, Rational, codec, encoder, format, frame};

use crate::MediaError;

const FPS: i32 = 10;

/// Writes an MPEG-4 video in an MP4 container, 10 fps. Brightness changes over time.
pub fn write_video(path: &Path, seconds: u32, width: u32, height: u32) -> Result<(), MediaError> {
    crate::init()?;
    let mut octx = format::output(path)?;
    let codec = encoder::find(codec::Id::MPEG4).ok_or(ffmpeg_next::Error::EncoderNotFound)?;
    let global_header = octx
        .format()
        .flags()
        .contains(format::flag::Flags::GLOBAL_HEADER);

    let mut ost = octx.add_stream(codec)?;
    let mut enc = codec::context::Context::new_with_codec(codec)
        .encoder()
        .video()?;
    let time_base = Rational(1, FPS);
    enc.set_width(width);
    enc.set_height(height);
    enc.set_format(format::Pixel::YUV420P);
    enc.set_time_base(time_base);
    enc.set_frame_rate(Some(Rational(FPS, 1)));
    enc.set_gop(FPS as u32);
    if global_header {
        enc.set_flags(codec::Flags::GLOBAL_HEADER);
    }
    let mut enc = enc.open_as(codec)?;
    ost.set_parameters(&enc);
    ost.set_time_base(time_base);
    octx.write_header()?;
    let ost_time_base = octx
        .stream(0)
        .map_or(time_base, |stream| stream.time_base());

    let frames = i64::from(seconds) * i64::from(FPS);
    for i in 0..frames {
        let mut picture = frame::Video::new(format::Pixel::YUV420P, width, height);
        let luma = (40 + (i * 180 / frames.max(1))) as u8;
        fill_plane(&mut picture, 0, luma);
        fill_plane(&mut picture, 1, 128);
        fill_plane(&mut picture, 2, 128);
        picture.set_pts(Some(i));
        enc.send_frame(&picture)?;
        drain(&mut enc, &mut octx, time_base, ost_time_base)?;
    }
    enc.send_eof()?;
    drain(&mut enc, &mut octx, time_base, ost_time_base)?;
    octx.write_trailer()?;
    Ok(())
}

/// Writes a PNG: the top half is `top`, the bottom half is `bottom`.
pub fn write_png(
    path: &Path,
    width: u32,
    height: u32,
    top: [u8; 3],
    bottom: [u8; 3],
) -> Result<(), MediaError> {
    crate::init()?;
    let codec = encoder::find(codec::Id::PNG).ok_or(ffmpeg_next::Error::EncoderNotFound)?;
    let mut enc = codec::context::Context::new_with_codec(codec)
        .encoder()
        .video()?;
    enc.set_width(width);
    enc.set_height(height);
    enc.set_format(format::Pixel::RGB24);
    enc.set_time_base(Rational(1, 1));
    let mut enc = enc.open_as(codec)?;

    let mut picture = frame::Video::new(format::Pixel::RGB24, width, height);
    let stride = picture.stride(0);
    let data = picture.data_mut(0);
    for y in 0..height as usize {
        let color = if y < height as usize / 2 { top } else { bottom };
        for x in 0..width as usize {
            let at = y * stride + x * 3;
            data[at..at + 3].copy_from_slice(&color);
        }
    }
    picture.set_pts(Some(0));
    enc.send_frame(&picture)?;
    enc.send_eof()?;

    let mut bytes = Vec::new();
    let mut packet = Packet::empty();
    while enc.receive_packet(&mut packet).is_ok() {
        if let Some(data) = packet.data() {
            bytes.extend_from_slice(data);
        }
    }
    std::fs::write(path, bytes)?;
    Ok(())
}

/// Writes a JPEG (4:4:4, like FFmpeg makes from RGB sources), one color.
pub fn write_jpeg(path: &Path, width: u32, height: u32, color: u8) -> Result<(), MediaError> {
    crate::init()?;
    let codec = encoder::find(codec::Id::MJPEG).ok_or(ffmpeg_next::Error::EncoderNotFound)?;
    let mut enc = codec::context::Context::new_with_codec(codec)
        .encoder()
        .video()?;
    enc.set_width(width);
    enc.set_height(height);
    enc.set_format(format::Pixel::YUVJ444P);
    enc.set_time_base(Rational(1, 1));
    let mut enc = enc.open_as(codec)?;
    let mut picture = frame::Video::new(format::Pixel::YUVJ444P, width, height);
    fill_plane(&mut picture, 0, color);
    fill_plane(&mut picture, 1, 128);
    fill_plane(&mut picture, 2, 200);
    picture.set_pts(Some(0));
    enc.send_frame(&picture)?;
    enc.send_eof()?;
    let mut bytes = Vec::new();
    let mut packet = Packet::empty();
    while enc.receive_packet(&mut packet).is_ok() {
        if let Some(data) = packet.data() {
            bytes.extend_from_slice(data);
        }
    }
    std::fs::write(path, bytes)?;
    Ok(())
}

fn fill_plane(picture: &mut frame::Video, plane: usize, value: u8) {
    picture.data_mut(plane).fill(value);
}

fn drain(
    enc: &mut encoder::Video,
    octx: &mut format::context::Output,
    from: Rational,
    to: Rational,
) -> Result<(), MediaError> {
    let mut packet = Packet::empty();
    while enc.receive_packet(&mut packet).is_ok() {
        packet.set_stream(0);
        packet.rescale_ts(from, to);
        packet.write_interleaved(octx)?;
    }
    Ok(())
}

/// Luma of frame `i` in [`write_clip`] videos, so tests can tell frames apart.
pub fn clip_luma(i: i64) -> u8 {
    (16 + (i * 3) % 220) as u8
}

/// Writes an MP4 like the app's clips: MPEG-4 video (`fps`, a keyframe every second, frame `i`
/// has luma [`clip_luma`]) and one 48 kHz stereo AAC track per `(title, tone in Hz)`.
pub fn write_clip(
    path: &Path,
    seconds: u32,
    width: u32,
    height: u32,
    fps: i32,
    tracks: &[(&str, f32)],
) -> Result<(), MediaError> {
    write_clip_as(path, seconds, width, height, fps, tracks, false)
}

/// Like [`write_clip`], laid out like the app's recordings: a fragment per keyframe (one second),
/// in which all pictures come before the sound of that second.
pub fn write_fragmented_clip(
    path: &Path,
    seconds: u32,
    width: u32,
    height: u32,
    fps: i32,
    tracks: &[(&str, f32)],
) -> Result<(), MediaError> {
    write_clip_as(path, seconds, width, height, fps, tracks, true)
}

fn write_clip_as(
    path: &Path,
    seconds: u32,
    width: u32,
    height: u32,
    fps: i32,
    tracks: &[(&str, f32)],
    fragmented: bool,
) -> Result<(), MediaError> {
    use ffmpeg_next::format::Sample;
    use ffmpeg_next::format::sample::Type;
    use ffmpeg_next::{ChannelLayout, Dictionary};

    crate::init()?;
    let mut octx = format::output(path)?;
    let vcodec = encoder::find(codec::Id::MPEG4).ok_or(ffmpeg_next::Error::EncoderNotFound)?;
    let acodec = encoder::find(codec::Id::AAC).ok_or(ffmpeg_next::Error::EncoderNotFound)?;

    let vtb = Rational(1, fps);
    let mut venc = codec::context::Context::new_with_codec(vcodec)
        .encoder()
        .video()?;
    venc.set_width(width);
    venc.set_height(height);
    venc.set_format(format::Pixel::YUV420P);
    venc.set_time_base(vtb);
    venc.set_frame_rate(Some(Rational(fps, 1)));
    venc.set_gop(fps as u32);
    venc.set_max_b_frames(0);
    venc.set_bit_rate(2_000_000);
    venc.set_flags(codec::Flags::GLOBAL_HEADER);
    // Every frame has a new brightness; without this each one would become a keyframe.
    let mut options = Dictionary::new();
    options.set("sc_threshold", "1000000000");
    let mut venc = venc.open_as_with(vcodec, options)?;
    let mut vst = octx.add_stream(vcodec)?;
    vst.set_parameters(&venc);
    vst.set_time_base(vtb);

    let atb = Rational(1, 48_000);
    let mut aencs = Vec::new();
    for (title, _) in tracks {
        let mut enc = codec::context::Context::new_with_codec(acodec)
            .encoder()
            .audio()?;
        enc.set_rate(48_000);
        enc.set_channel_layout(ChannelLayout::STEREO);
        enc.set_format(Sample::F32(Type::Planar));
        enc.set_bit_rate(128_000);
        enc.set_time_base(atb);
        enc.set_flags(codec::Flags::GLOBAL_HEADER);
        let enc = enc.open_as(acodec)?;
        let mut st = octx.add_stream(acodec)?;
        st.set_parameters(&enc);
        st.set_time_base(atb);
        let mut meta = Dictionary::new();
        meta.set("handler_name", title);
        meta.set("title", title);
        st.set_metadata(meta);
        aencs.push(enc);
    }
    if fragmented {
        let mut options = Dictionary::new();
        options.set("movflags", "+frag_keyframe+empty_moov+default_base_moof");
        octx.write_header_with(options)?;
    } else {
        octx.write_header()?;
    }
    let bases: Vec<Rational> = octx.streams().map(|s| s.time_base()).collect();

    let frames = i64::from(seconds) * i64::from(fps);
    let total_samples = i64::from(seconds) * 48_000;
    let mut sample = 0i64;
    let mut packet = Packet::empty();
    for i in 0..=frames {
        if i < frames {
            let mut picture = frame::Video::new(format::Pixel::YUV420P, width, height);
            fill_plane(&mut picture, 0, clip_luma(i));
            fill_plane(&mut picture, 1, 128);
            fill_plane(&mut picture, 2, 128);
            picture.set_pts(Some(i));
            venc.send_frame(&picture)?;
        } else {
            venc.send_eof()?;
        }
        while venc.receive_packet(&mut packet).is_ok() {
            packet.set_stream(0);
            packet.rescale_ts(vtb, bases[0]);
            packet.write_interleaved(&mut octx)?;
        }
        // Audio up to the end of this video frame.
        let until = ((i + 1) * 48_000 / i64::from(fps)).min(total_samples);
        while sample + 1024 <= until || (i == frames && sample < total_samples) {
            for (k, enc) in aencs.iter_mut().enumerate() {
                let tone = tracks[k].1;
                let mut block =
                    frame::Audio::new(Sample::F32(Type::Planar), 1024, ChannelLayout::STEREO);
                block.set_rate(48_000);
                for ch in 0..2 {
                    let plane = block.plane_mut::<f32>(ch);
                    for (n, s) in plane.iter_mut().enumerate() {
                        let t = (sample + n as i64) as f32 / 48_000.0;
                        *s = (t * tone * std::f32::consts::TAU).sin() * 0.3;
                    }
                }
                block.set_pts(Some(sample));
                enc.send_frame(&block)?;
                while enc.receive_packet(&mut packet).is_ok() {
                    packet.set_stream(k + 1);
                    packet.rescale_ts(atb, bases[k + 1]);
                    packet.write_interleaved(&mut octx)?;
                }
            }
            sample += 1024;
        }
    }
    for (k, enc) in aencs.iter_mut().enumerate() {
        enc.send_eof()?;
        while enc.receive_packet(&mut packet).is_ok() {
            packet.set_stream(k + 1);
            packet.rescale_ts(atb, bases[k + 1]);
            packet.write_interleaved(&mut octx)?;
        }
    }
    octx.write_trailer()?;
    Ok(())
}
