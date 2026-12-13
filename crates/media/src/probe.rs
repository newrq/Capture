//! Reads basic facts about a media file: kind, duration, picture size, codec.

use std::path::Path;
use std::time::Duration;

use ffmpeg_next::{codec, format, media};

use crate::MediaError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Video,
    Image,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MediaInfo {
    pub kind: MediaKind,
    /// `None` for images and for videos whose length the container does not report.
    pub duration: Option<Duration>,
    pub width: u32,
    pub height: u32,
    pub codec: String,
}

/// Opens the file and reads its first video stream.
pub fn probe(path: &Path) -> Result<MediaInfo, MediaError> {
    crate::init()?;
    let input = format::input(path)?;
    let kind = if is_image_format(input.format().name()) {
        MediaKind::Image
    } else {
        MediaKind::Video
    };
    let stream = input
        .streams()
        .best(media::Type::Video)
        .ok_or(MediaError::NoVideoStream)?;
    let params = stream.parameters();
    let codec_id = params.id();
    if !is_picture_codec(codec_id) {
        return Err(MediaError::Unsupported(path.to_path_buf()));
    }
    let decoder = codec::context::Context::from_parameters(params)?
        .decoder()
        .video()?;
    if decoder.width() == 0 || decoder.height() == 0 {
        return Err(MediaError::Unsupported(path.to_path_buf()));
    }

    let duration = match kind {
        MediaKind::Image => None,
        MediaKind::Video => u64::try_from(input.duration())
            .ok()
            .filter(|&us| us > 0)
            .map(Duration::from_micros),
    };
    Ok(MediaInfo {
        kind,
        duration,
        width: decoder.width(),
        height: decoder.height(),
        codec: codec_id.name().to_owned(),
    })
}

/// FFmpeg reads single pictures with the `image2` demuxer or one of the `*_pipe` demuxers.
pub(crate) fn is_image_format(name: &str) -> bool {
    name.split(',')
        .any(|n| n == "image2" || n.ends_with("_pipe"))
}

/// Rejects "video" streams FFmpeg invents for text files (ANSI art, subtitles and the like).
fn is_picture_codec(id: codec::Id) -> bool {
    !matches!(
        id,
        codec::Id::None | codec::Id::ANSI | codec::Id::BINTEXT | codec::Id::XBIN | codec::Id::IDF
    )
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::fixtures::{write_png, write_video};

    #[test]
    fn probes_video_duration_and_size() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.mp4");
        write_video(&path, 2, 320, 180).unwrap();

        let info = probe(&path).unwrap();
        assert_eq!(info.kind, MediaKind::Video);
        assert_eq!((info.width, info.height), (320, 180));
        let duration = info.duration.unwrap();
        assert!(
            duration >= Duration::from_millis(1900) && duration <= Duration::from_millis(2100),
            "{duration:?}"
        );
    }

    #[test]
    fn probes_png_as_image() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.png");
        write_png(&path, 64, 32, [255, 0, 0], [0, 0, 255]).unwrap();

        let info = probe(&path).unwrap();
        assert_eq!(info.kind, MediaKind::Image);
        assert_eq!((info.width, info.height), (64, 32));
        assert_eq!(info.duration, None);
    }

    #[test]
    fn garbage_file_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.mp4");
        std::fs::write(&path, b"not a video").unwrap();
        assert!(probe(&path).is_err());
    }

    #[test]
    fn empty_file_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("x.mp4");
        std::fs::write(&path, b"").unwrap();
        assert!(probe(&path).is_err());
    }
}
