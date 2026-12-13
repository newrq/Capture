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
