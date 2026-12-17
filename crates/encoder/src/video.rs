//! The video encoder: GPU frames into NVENC / AMF / QSV, or memory frames as a fallback.

use std::sync::Arc;

use capture::{Frame, Gpu};
use ffmpeg_next::software::scaling;
use ffmpeg_next::{Dictionary, Packet, Rational, codec, encoder, ffi, format, frame, picture};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_NV12, DXGI_SAMPLE_DESC};

use crate::EncoderError;
use crate::convert::Converter;
use crate::hw::HwFrames;

/// What to encode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncoderConfig {
    /// FFmpeg encoder name, e.g. `h264_nvenc` (see `media::probe_encoders`).
    pub name: String,
    /// Output size; made even.
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    /// Bits per second.
    pub bitrate: u64,
}

enum Mode {
    /// Frames from FFmpeg's D3D11 pool go straight to the hardware encoder.
    Gpu { pool: HwFrames },
    /// NV12 is read back into memory, and converted to planar YUV for software encoders.
    Memory {
        nv12: ID3D11Texture2D,
        staging: ID3D11Texture2D,
        planar: Option<(scaling::Context, frame::Video)>,
    },
}

/// Encodes captured frames at a fixed size and frame rate. Lives on one thread.
pub struct VideoEncoder {
    gpu: Arc<Gpu>,
    encoder: encoder::Video,
    converter: Converter,
    mode: Mode,
    frame: frame::Video,
    time_base: Rational,
    name: String,
    /// Output size of the stream.
    width: u32,
    height: u32,
    /// Keyframe spacing in `pts` units (one second) and the last forced keyframe.
    key_every: i64,
    last_key: Option<i64>,
}

/// Whether the frame at `pts` must be a keyframe: the first one, then one per second of
/// video time. Recordings, the replay ring and seeking all count on that, and the GOP size
/// alone is not enough: it counts frames, not time (dropped frames stretch it), and some
/// drivers ignore it (AMF HEVC).
fn needs_keyframe(last_key: Option<i64>, pts: i64, key_every: i64) -> bool {
    last_key.is_none_or(|last| pts - last >= key_every || pts < last)
}

/// The software H.264 encoder (LGPL OpenH264): slower, but it opens everywhere.
const SOFTWARE_H264: &str = "libopenh264";

/// Picture sizes the hardware encoders of all three GPU makers accept, largest first:
/// H.264 stops at 4096 wide (and AMD at 2304 high).
const SAFE_SIZES: [(u32, u32); 3] = [(4096, 2304), (3840, 2160), (1920, 1080)];

/// `width`×`height` shrunk to fit in `max_w`×`max_h` with the same shape, even-sized.
pub fn fit_within(width: u32, height: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    let (w, h) = (u64::from(width.max(2)), u64::from(height.max(2)));
    let (max_w, max_h) = (u64::from(max_w), u64::from(max_h));
    let (w, h) = if w <= max_w && h <= max_h {
        (w, h)
    } else if w * max_h > h * max_w {
        (max_w, (h * max_w / w).max(2))
    } else {
        ((w * max_h / h).max(2), max_h)
    };
    ((w as u32) & !1, (h as u32) & !1)
}

/// Sizes to try for a `width`×`height` capture: the picture itself, then ever smaller ones
/// that every encoder takes. Never larger than the picture.
fn fallback_sizes(width: u32, height: u32) -> Vec<(u32, u32)> {
    let own = (width.max(2) & !1, height.max(2) & !1);
    let mut sizes = vec![own];
    for (max_w, max_h) in SAFE_SIZES {
        let fitted = fit_within(own.0, own.1, max_w, max_h);
        if !sizes.contains(&fitted) {
            sizes.push(fitted);
        }
    }
    sizes
}

/// The same codec's encoder made by the capture GPU's vendor, when `name` is another
/// vendor's (`h264_nvenc` on an Intel adapter gives `h264_qsv`).
fn sibling_encoder(name: &str, vendor: u32) -> Option<String> {
    let (codec, maker) = name.split_once('_')?;
    let own = match vendor {
        capture::vendor::NVIDIA => "nvenc",
        capture::vendor::AMD => "amf",
        capture::vendor::INTEL => "qsv",
        _ => return None,
    };
    let known = matches!(maker, "nvenc" | "amf" | "qsv");
    (known && maker != own).then(|| format!("{codec}_{own}"))
}

impl VideoEncoder {
    /// Opens the encoder. Hardware encoders try D3D11 frames first, then memory frames.
    pub fn new(gpu: Arc<Gpu>, config: &EncoderConfig) -> Result<Self, EncoderError> {
        media::init()?;
        let config = EncoderConfig {
            width: config.width.max(2) & !1,
            height: config.height.max(2) & !1,
            fps: config.fps.max(1),
            ..config.clone()
        };
        let software = config.name.starts_with("lib");
        if !software {
            match Self::open_gpu(Arc::clone(&gpu), &config) {
                Ok(this) => return Ok(this),
                Err(err) => tracing::warn!(
                    encoder = %config.name,
                    error = %err,
                    "the encoder does not take GPU frames"
                ),
            }
            // A laptop whose screen hangs on the integrated GPU: the capture device is that
            // GPU, and only its own encoder takes the frames without a trip through memory.
            if let Some(sibling) = sibling_encoder(&config.name, gpu.vendor()) {
                let other = EncoderConfig {
                    name: sibling,
                    ..config.clone()
                };
                match Self::open_gpu(Arc::clone(&gpu), &other) {
                    Ok(this) => {
                        tracing::info!(
                            wanted = %config.name,
                            used = %other.name,
                            "the capture GPU's own encoder takes the frames directly"
                        );
                        return Ok(this);
                    }
                    Err(err) => tracing::debug!(
                        encoder = %other.name,
                        error = %err,
                        "the capture GPU's own encoder does not work either"
                    ),
                }
            }
            tracing::warn!(encoder = %config.name, "encoding from memory");
        }
        Self::open_memory(gpu, &config, software)
    }

    /// Opens `config` like [`Self::new`], and when that fails tries smaller pictures (hardware
    /// H.264 stops at 4096 pixels wide, so a 32:9 monitor of 5120×1440 is too wide) and, for
    /// H.264, the software encoder. The stream size and encoder actually used are in
    /// [`Self::size`] and [`Self::name`].
    pub fn open_best(gpu: Arc<Gpu>, config: &EncoderConfig) -> Result<Self, EncoderError> {
        let mut names = vec![config.name.clone()];
        if config.name.starts_with("h264_") {
            names.push(SOFTWARE_H264.to_owned());
        }
        let mut last = None;
        for name in names {
            for (width, height) in fallback_sizes(config.width, config.height) {
                let attempt = EncoderConfig {
                    name: name.clone(),
                    width,
                    height,
                    ..config.clone()
                };
                match Self::new(Arc::clone(&gpu), &attempt) {
                    Ok(this) => {
                        if attempt != *config {
                            tracing::warn!(
                                wanted = %config.name,
                                used = %name,
                                width,
                                height,
                                "the encoder did not open as asked; using what works"
                            );
                        }
                        return Ok(this);
                    }
                    Err(err) => {
                        tracing::warn!(encoder = %name, width, height, error = %err, "encoder did not open");
                        last = Some(err);
                    }
                }
            }
        }
        Err(last.unwrap_or_else(|| EncoderError::NotFound(config.name.clone())))
    }

    fn open_gpu(gpu: Arc<Gpu>, config: &EncoderConfig) -> Result<Self, EncoderError> {
        let pool = HwFrames::new(&gpu, config.width, config.height)?;
        let frames = pool.new_ref();
        let encoder = open(config, ffi::AVPixelFormat::AV_PIX_FMT_D3D11, Some(frames))?;
        let converter = Converter::new(&gpu, config.width, config.height, config.fps)?;
        tracing::info!(encoder = %config.name, width = config.width, height = config.height,
            fps = config.fps, "video encoder opened with GPU frames");
        Ok(Self {
            gpu,
            encoder,
            converter,
            mode: Mode::Gpu { pool },
            frame: frame::Video::empty(),
            time_base: Rational(1, config.fps as i32),
            name: config.name.clone(),
            width: config.width,
            height: config.height,
            key_every: i64::from(config.fps),
            last_key: None,
        })
    }

    fn open_memory(
        gpu: Arc<Gpu>,
        config: &EncoderConfig,
        software: bool,
    ) -> Result<Self, EncoderError> {
        let pixel = if software {
            ffi::AVPixelFormat::AV_PIX_FMT_YUV420P
        } else {
            ffi::AVPixelFormat::AV_PIX_FMT_NV12
        };
        let encoder = open(config, pixel, None)?;
        let converter = Converter::new(&gpu, config.width, config.height, config.fps)?;
        let nv12 = nv12_texture(&gpu, config.width, config.height, false)?;
        let staging = nv12_texture(&gpu, config.width, config.height, true)?;
        let planar = if software {
            let scaler = scaling::Context::get(
                format::Pixel::NV12,
                config.width,
                config.height,
                format::Pixel::YUV420P,
                config.width,
                config.height,
                scaling::Flags::POINT,
            )?;
            Some((
                scaler,
                frame::Video::new(format::Pixel::YUV420P, config.width, config.height),
            ))
        } else {
            None
        };
        tracing::info!(encoder = %config.name, width = config.width, height = config.height,
            fps = config.fps, "video encoder opened with memory frames");
        Ok(Self {
            gpu,
            encoder,
            converter,
            mode: Mode::Memory {
                nv12,
                staging,
                planar,
            },
            frame: frame::Video::new(format::Pixel::NV12, config.width, config.height),
            time_base: Rational(1, config.fps as i32),
            name: config.name.clone(),
            width: config.width,
            height: config.height,
            key_every: i64::from(config.fps),
            last_key: None,
        })
    }

    /// Encodes `frame` with presentation time `pts` (in frames, see [`Self::time_base`]).
    pub fn encode(&mut self, frame: &Frame, pts: i64) -> Result<(), EncoderError> {
        let kind = if needs_keyframe(self.last_key, pts, self.key_every) {
            self.last_key = Some(pts);
            picture::Type::I
        } else {
            picture::Type::None
        };
        match &mut self.mode {
            Mode::Gpu { pool } => {
                let (texture, index) = pool.fill(&mut self.frame)?;
                self.converter.convert(frame, &texture, index)?;
                self.frame.set_pts(Some(pts));
                self.frame.set_kind(kind);
                self.encoder.send_frame(&self.frame)?;
            }
            Mode::Memory {
                nv12,
                staging,
                planar,
            } => {
                self.converter.convert(frame, nv12, 0)?;
                // SAFETY: same size and format; the context locks itself.
                unsafe { self.gpu.context.CopyResource(&*staging, &*nv12) };
                make_writable(&mut self.frame)?;
                read_nv12(&self.gpu, staging, &mut self.frame)?;
                let out = match planar {
                    Some((scaler, yuv)) => {
                        make_writable(yuv)?;
                        scaler.run(&self.frame, yuv)?;
                        yuv
                    }
                    None => &mut self.frame,
                };
                out.set_pts(Some(pts));
                out.set_kind(kind);
                self.encoder.send_frame(out)?;
            }
        }
        Ok(())
    }

    /// Hands every finished packet to `sink`.
    pub fn receive(&mut self, sink: &mut impl FnMut(Packet)) {
        loop {
            let mut packet = Packet::empty();
            if self.encoder.receive_packet(&mut packet).is_err() {
                break;
            }
            sink(packet);
        }
    }

    /// Finishes the stream and hands out the last packets.
    pub fn finish(&mut self, sink: &mut impl FnMut(Packet)) -> Result<(), EncoderError> {
        self.encoder.send_eof()?;
        self.receive(sink);
        Ok(())
    }

    /// Codec parameters for muxing (extradata included).
    pub fn parameters(&self) -> codec::Parameters {
        codec::Parameters::from(&*self.encoder)
    }

    /// Packet timestamps count frames: `1 / fps`.
    pub fn time_base(&self) -> Rational {
        self.time_base
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Width and height of the stream.
    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Whether frames go to the encoder without leaving video memory.
    pub fn is_gpu(&self) -> bool {
        matches!(self.mode, Mode::Gpu { .. })
    }
}

/// Opens `config.name` for `pixel` input; `frames` is a D3D11 pool reference it takes over.
fn open(
    config: &EncoderConfig,
    pixel: ffi::AVPixelFormat,
    frames: Option<*mut ffi::AVBufferRef>,
) -> Result<encoder::Video, EncoderError> {
    let codec =
        encoder::find_by_name(&config.name).ok_or(EncoderError::NotFound(config.name.clone()))?;
    let mut enc = codec::context::Context::new_with_codec(codec)
        .encoder()
        .video()?;
    enc.set_width(config.width);
    enc.set_height(config.height);
    enc.set_time_base(Rational(1, config.fps as i32));
    enc.set_frame_rate(Some(Rational(config.fps as i32, 1)));
    enc.set_gop(config.fps);
    enc.set_max_b_frames(0);
    enc.set_bit_rate(config.bitrate as usize);
    enc.set_max_bit_rate(config.bitrate as usize * 3 / 2);
    // Clips are muxed later, so parameter sets go to extradata.
    enc.set_flags(codec::Flags::GLOBAL_HEADER);
    // SAFETY: plain fields of a context that is not open yet; `frames` is a fresh reference
    // that the context owns from here on (freed by avcodec_free_context).
    unsafe {
        let ctx = enc.as_mut_ptr();
        (*ctx).pix_fmt = pixel;
        (*ctx).rc_buffer_size = (config.bitrate * 2).min(i32::MAX as u64) as i32;
        (*ctx).colorspace = ffi::AVColorSpace::AVCOL_SPC_BT709;
        (*ctx).color_primaries = ffi::AVColorPrimaries::AVCOL_PRI_BT709;
        (*ctx).color_trc = ffi::AVColorTransferCharacteristic::AVCOL_TRC_BT709;
        (*ctx).color_range = ffi::AVColorRange::AVCOL_RANGE_MPEG;
        if let Some(frames) = frames {
            (*ctx).hw_frames_ctx = frames;
        }
    }
    Ok(enc.open_as_with(codec, options(&config.name))?)
}

/// Encoder settings for fast, steady game recording.
fn options(name: &str) -> Dictionary<'static> {
    let mut dict = Dictionary::new();
    let pairs: &[(&str, &str)] = if name.ends_with("_nvenc") {
        &[
            ("preset", "p4"),
            ("tune", "hq"),
            ("rc", "vbr"),
            // Keyframes asked for by `encode` become IDR frames, which the muxers mark as keys.
            ("forced-idr", "1"),
        ]
    } else if name.ends_with("_amf") {
        &[
            ("usage", "transcoding"),
            ("quality", "balanced"),
            ("rc", "vbr_peak"),
        ]
    } else if name.ends_with("_qsv") {
        &[("preset", "veryfast"), ("forced_idr", "1")]
    } else if name == "libopenh264" {
        &[("rc_mode", "bitrate"), ("allow_skip_frames", "0")]
    } else {
        &[]
    };
    for (key, value) in pairs {
        dict.set(key, value);
    }
    dict
}

fn make_writable(frame: &mut frame::Video) -> Result<(), EncoderError> {
    // SAFETY: `frame` owns a valid, allocated AVFrame. If the encoder still holds its buffer,
    // FFmpeg gives the frame a new one (only then does this allocate).
    let code = unsafe { ffi::av_frame_make_writable(frame.as_mut_ptr()) };
    if code < 0 {
        return Err(ffmpeg_next::Error::from(code).into());
    }
    Ok(())
}

fn nv12_texture(
    gpu: &Gpu,
    width: u32,
    height: u32,
    staging: bool,
) -> Result<ID3D11Texture2D, EncoderError> {
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_NV12,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: if staging {
            D3D11_USAGE_STAGING
        } else {
            D3D11_USAGE_DEFAULT
        },
        BindFlags: if staging {
            0
        } else {
            D3D11_BIND_RENDER_TARGET.0 as u32
        },
        CPUAccessFlags: if staging {
            D3D11_CPU_ACCESS_READ.0 as u32
        } else {
            0
        },
        ..Default::default()
    };
    let mut texture = None;
    // SAFETY: a plain NV12 texture description; no initial data.
    unsafe { gpu.device.CreateTexture2D(&desc, None, Some(&mut texture)) }?;
    texture.ok_or(EncoderError::NoVideoProcessor)
}

/// Copies a mapped NV12 staging texture into an NV12 frame.
fn read_nv12(
    gpu: &Gpu,
    staging: &ID3D11Texture2D,
    frame: &mut frame::Video,
) -> Result<(), EncoderError> {
    let (width, height) = (frame.width() as usize, frame.height() as usize);
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    // SAFETY: the staging texture has CPU read access; unmapped below.
    unsafe {
        gpu.context
            .Map(staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
    }?;
    let pitch = mapped.RowPitch as usize;
    let base = mapped.pData as *const u8;
    // NV12: `height` rows of Y, then `height / 2` rows of interleaved UV, both `pitch` apart.
    for (plane, rows, offset) in [(0usize, height, 0usize), (1, height / 2, pitch * height)] {
        let stride = frame.stride(plane);
        let data = frame.data_mut(plane);
        for y in 0..rows {
            // SAFETY: Map returned the full NV12 layout described above; `width` ≤ `pitch`.
            let line = unsafe { std::slice::from_raw_parts(base.add(offset + y * pitch), width) };
            data[y * stride..y * stride + width].copy_from_slice(line);
        }
    }
    // SAFETY: matches the Map above.
    unsafe { gpu.context.Unmap(staging, 0) };
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use capture::{Session, Target, init_thread};

    use super::*;

    fn encode_frames(name: &str, force_memory: bool) -> Vec<(i64, bool)> {
        encode_frames_at(name, force_memory, (0..65).collect())
    }

    fn encode_frames_at(name: &str, force_memory: bool, times: Vec<i64>) -> Vec<(i64, bool)> {
        init_thread();
        let gpu = Arc::new(Gpu::new().unwrap());
        let session = Session::start(Arc::clone(&gpu), &Target::Monitor(None)).unwrap();
        let frame = session.wait_frame(Duration::from_secs(3)).unwrap();
        let config = EncoderConfig {
            name: name.into(),
            width: 1280,
            height: 720,
            fps: 30,
            bitrate: 4_000_000,
        };
        let mut enc = if force_memory {
            VideoEncoder::open_memory(Arc::clone(&gpu), &config, name.starts_with("lib")).unwrap()
        } else {
            VideoEncoder::new(Arc::clone(&gpu), &config).unwrap()
        };
        assert_eq!(enc.is_gpu(), !force_memory && !name.starts_with("lib"));
        let mut packets = Vec::new();
        let mut sink = |p: Packet| packets.push((p.pts().unwrap_or(-1), p.is_key()));
        for pts in times {
            enc.encode(&frame, pts).unwrap();
            enc.receive(&mut sink);
        }
        enc.finish(&mut sink).unwrap();
        assert!(enc.parameters().id() != codec::Id::None);
        packets
    }

    fn assert_keyframes_every_second(packets: &[(i64, bool)]) {
        assert_eq!(packets.len(), 65);
        assert!(packets[0].1, "the first packet is a keyframe");
        for (pts, key) in packets {
            if pts % 30 == 0 {
                assert!(key, "frame {pts} should be a keyframe");
            }
        }
    }

    #[test]
    fn hardware_encoder_takes_gpu_frames() {
        let Some(name) = media::probe_encoders()
            .h264
            .filter(|n| !n.starts_with("lib"))
        else {
            return; // No hardware H.264 encoder on this machine.
        };
        assert_keyframes_every_second(&encode_frames(name, false));
    }

    #[test]
    fn hardware_encoder_takes_memory_frames() {
        let Some(name) = media::probe_encoders()
            .h264
            .filter(|n| !n.starts_with("lib"))
        else {
            return;
        };
        assert_keyframes_every_second(&encode_frames(name, true));
    }

    #[test]
    fn software_fallback_encodes() {
        assert_keyframes_every_second(&encode_frames("libopenh264", false));
    }

    #[test]
    fn sizes_shrink_to_what_every_encoder_takes() {
        // A 32:9 monitor: too wide for hardware H.264.
        assert_eq!(
            fallback_sizes(5120, 1440),
            [(5120, 1440), (4096, 1152), (3840, 1080), (1920, 540)]
        );
        // A rotated 4K monitor keeps its shape.
        assert_eq!(fit_within(2160, 3840, 3840, 2160), (1214, 2160));
        // Small pictures stay as they are.
        assert_eq!(fallback_sizes(1280, 720), [(1280, 720)]);
        assert_eq!(fallback_sizes(1921, 1081)[0], (1920, 1080));
    }

    #[test]
    fn the_capture_gpu_picks_its_own_encoder() {
        use capture::vendor;
        assert_eq!(
            sibling_encoder("h264_nvenc", vendor::INTEL).as_deref(),
            Some("h264_qsv")
        );
        assert_eq!(
            sibling_encoder("hevc_amf", vendor::NVIDIA).as_deref(),
            Some("hevc_nvenc")
        );
        assert_eq!(sibling_encoder("av1_qsv", vendor::INTEL), None);
        assert_eq!(sibling_encoder("libopenh264", vendor::INTEL), None);
        assert_eq!(sibling_encoder("h264_nvenc", 0), None);
    }

    #[test]
    fn too_wide_a_picture_still_gets_an_encoder() {
        let Some(name) = media::probe_encoders()
            .h264
            .filter(|n| !n.starts_with("lib"))
        else {
            return; // No hardware H.264 encoder on this machine.
        };
        init_thread();
        let gpu = Arc::new(Gpu::new().unwrap());
        let config = EncoderConfig {
            name: name.into(),
            width: 8192,
            height: 2304,
            fps: 30,
            bitrate: 4_000_000,
        };
        let enc = VideoEncoder::open_best(gpu, &config).unwrap();
        let (width, height) = enc.size();
        assert!(width <= 4096 && height <= 2304, "{width}x{height}");
        assert_eq!(width * 2304, height * 8192);
    }

    #[test]
    fn keyframes_follow_video_time() {
        assert!(needs_keyframe(None, 0, 30));
        assert!(!needs_keyframe(Some(0), 29, 30));
        assert!(needs_keyframe(Some(0), 30, 30));
        // Dropped frames: the next frame after a second has passed is the keyframe.
        assert!(needs_keyframe(Some(0), 45, 30));
        // Time went back (a new clock): start over.
        assert!(needs_keyframe(Some(100), 5, 30));
    }

    #[test]
    fn hevc_hardware_encoder_makes_keyframes_every_second() {
        // AMF HEVC ignored the GOP size: long recordings got almost no keyframes.
        let Some(name) = media::probe_encoders()
            .hevc
            .filter(|n| !n.starts_with("lib"))
        else {
            return;
        };
        assert_keyframes_every_second(&encode_frames(name, false));
    }

    #[test]
    fn keyframes_come_every_second_with_dropped_frames() {
        let Some(name) = media::probe_encoders()
            .h264
            .filter(|n| !n.starts_with("lib"))
        else {
            return;
        };
        // A slow machine: only every 7th frame time gets a frame.
        let packets = encode_frames_at(name, false, (0..200).step_by(7).collect());
        let keys: Vec<i64> = packets.iter().filter(|p| p.1).map(|p| p.0).collect();
        assert_eq!(keys, [0, 35, 70, 105, 140, 175]);
    }
}
