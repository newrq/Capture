//! How to fit a clip into a size limit: bitrate, resolution and frame rate.

/// How the result will look.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    Good,
    Ok,
    /// Too long for the limit: blocky picture, trimming is advised.
    Low,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ExportPlan {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    /// Bits per second.
    pub video_bitrate: u64,
    pub audio_bitrate: u64,
    pub quality: Quality,
}

/// Share of the limit we aim for: the container and rate control need some room.
const FILL: f64 = 0.95;
/// Bits per pixel per frame where H.264 still looks good / acceptable.
const GOOD_BPP: f64 = 0.08;
const OK_BPP: f64 = 0.045;
/// Steps tried from best to smallest: picture height and frame rate.
const STEPS: [(u32, f64); 7] = [
    (1080, 60.0),
    (1080, 30.0),
    (720, 60.0),
    (720, 30.0),
    (540, 30.0),
    (480, 30.0),
    (360, 30.0),
];
/// More is wasted on a phone screen in a chat.
const MAX_VIDEO_BITRATE: u64 = 12_000_000;

/// The plan for `seconds` of a `width`×`height` clip at `fps` within `limit_bytes`.
pub fn plan_export(
    seconds: f64,
    width: u32,
    height: u32,
    fps: f64,
    limit_bytes: u64,
) -> ExportPlan {
    let seconds = seconds.max(0.1);
    let total = limit_bytes as f64 * 8.0 * FILL / seconds;
    let audio = if total < 1_000_000.0 { 64_000 } else { 128_000 };
    let video = (total - audio as f64)
        .max(50_000.0)
        .min(MAX_VIDEO_BITRATE as f64);
    let height = height.max(2);
    let fps = if fps > 0.0 { fps } else { 30.0 };
    let candidates = STEPS
        .iter()
        .map(|&(h, f)| (h.min(height), f.min(fps)))
        .collect::<Vec<_>>();
    let bpp = |h: u32, f: f64| {
        let w = f64::from(width) * f64::from(h) / f64::from(height);
        video / (w * f64::from(h) * f)
    };
    let (h, f, quality) = candidates
        .iter()
        .find(|&&(h, f)| bpp(h, f) >= OK_BPP)
        .map(|&(h, f)| {
            let q = if bpp(h, f) >= GOOD_BPP {
                Quality::Good
            } else {
                Quality::Ok
            };
            (h, f, q)
        })
        .unwrap_or_else(|| {
            let &(h, f) = candidates.last().unwrap_or(&(360, 30.0));
            (h, f, Quality::Low)
        });
    let w = ((u64::from(width) * u64::from(h) / u64::from(height)) as u32).max(2) & !1;
    ExportPlan {
        width: w,
        height: h & !1,
        fps: f,
        video_bitrate: video as u64,
        audio_bitrate: audio,
        quality,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1024 * 1024;

    #[test]
    fn short_clip_keeps_full_quality() {
        let plan = plan_export(10.0, 1920, 1080, 60.0, 50 * MB);
        assert_eq!((plan.width, plan.height, plan.fps), (1920, 1080, 60.0));
        assert_eq!(plan.quality, Quality::Good);
        assert!(plan.video_bitrate <= MAX_VIDEO_BITRATE);
    }

    #[test]
    fn longer_clip_steps_down() {
        let plan = plan_export(30.0, 1920, 1080, 60.0, 20 * MB);
        assert!(plan.height < 1080 || plan.fps < 60.0);
        assert_ne!(plan.quality, Quality::Low);
        // Video + audio fit the limit.
        let bytes = (plan.video_bitrate + plan.audio_bitrate) as f64 * 30.0 / 8.0;
        assert!(bytes <= 20.0 * MB as f64);
    }

    #[test]
    fn very_long_clip_is_low_quality() {
        let plan = plan_export(600.0, 1920, 1080, 60.0, 20 * MB);
        assert_eq!(plan.quality, Quality::Low);
        assert_eq!(plan.height, 360);
        assert_eq!(plan.audio_bitrate, 64_000);
    }

    #[test]
    fn never_upscales_or_adds_frames() {
        let plan = plan_export(5.0, 1280, 720, 30.0, 1000 * MB);
        assert_eq!((plan.width, plan.height, plan.fps), (1280, 720, 30.0));
    }
}
