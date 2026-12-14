//! FFmpeg D3D11 device and frame pool built on the capture device.

use std::ptr;

use capture::Gpu;
use ffmpeg_next::ffi;
use ffmpeg_next::frame;
use windows::Win32::Graphics::Direct3D11::{D3D11_BIND_RENDER_TARGET, ID3D11Texture2D};
use windows_core::Interface;

use crate::EncoderError;

/// FFmpeg's hardware device and NV12 frame pool, both on the capture GPU.
pub(crate) struct HwFrames {
    device: *mut ffi::AVBufferRef,
    frames: *mut ffi::AVBufferRef,
}

impl HwFrames {
    pub(crate) fn new(gpu: &Gpu, width: u32, height: u32) -> Result<Self, EncoderError> {
        // SAFETY: plain allocation; checked for null below and owned by `Self` from then on.
        let device =
            unsafe { ffi::av_hwdevice_ctx_alloc(ffi::AVHWDeviceType::AV_HWDEVICE_TYPE_D3D11VA) };
        if device.is_null() {
            return Err(EncoderError::HwFrames(-1));
        }
        let mut this = Self {
            device,
            frames: ptr::null_mut(),
        };
        // SAFETY: `device` is a fresh D3D11VA device context; its `hwctx` is an
        // AVD3D11VADeviceContext. FFmpeg releases `device` on uninit, so it gets its own reference.
        // The other fields stay null and are filled by av_hwdevice_ctx_init.
        unsafe {
            let ctx = (*this.device).data as *mut ffi::AVHWDeviceContext;
            let d3d = (*ctx).hwctx as *mut ffi::AVD3D11VADeviceContext;
            (*d3d).device = gpu.device.clone().into_raw() as *mut ffi::ID3D11Device;
            check(ffi::av_hwdevice_ctx_init(this.device))?;
        }

        // SAFETY: `this.device` is an initialized device reference.
        let frames = unsafe { ffi::av_hwframe_ctx_alloc(this.device) };
        if frames.is_null() {
            return Err(EncoderError::HwFrames(-1));
        }
        this.frames = frames;
        // SAFETY: a fresh frames context of a D3D11VA device: its `hwctx` is an
        // AVD3D11VAFramesContext. Pool size 0 lets FFmpeg allocate single textures on demand.
        unsafe {
            let ctx = (*frames).data as *mut ffi::AVHWFramesContext;
            (*ctx).format = ffi::AVPixelFormat::AV_PIX_FMT_D3D11;
            (*ctx).sw_format = ffi::AVPixelFormat::AV_PIX_FMT_NV12;
            (*ctx).width = width as i32;
            (*ctx).height = height as i32;
            (*ctx).initial_pool_size = 0;
            let d3d = (*ctx).hwctx as *mut ffi::AVD3D11VAFramesContext;
            // The video processor writes into these textures.
            (*d3d).BindFlags = D3D11_BIND_RENDER_TARGET.0 as u32;
            check(ffi::av_hwframe_ctx_init(frames))?;
        }
        Ok(this)
    }

    /// A new reference to the frame pool, for `AVCodecContext::hw_frames_ctx`.
    pub(crate) fn new_ref(&self) -> *mut ffi::AVBufferRef {
        // SAFETY: `self.frames` is a valid buffer reference while `self` lives.
        unsafe { ffi::av_buffer_ref(self.frames) }
    }

    /// Puts a pool texture into `frame` (dropping what it held) and returns it with its
    /// array slice.
    pub(crate) fn fill(
        &self,
        frame: &mut frame::Video,
    ) -> Result<(ID3D11Texture2D, u32), EncoderError> {
        // SAFETY: `frame` owns a valid AVFrame; unref then refill from our pool.
        unsafe {
            ffi::av_frame_unref(frame.as_mut_ptr());
            check(ffi::av_hwframe_get_buffer(
                self.frames,
                frame.as_mut_ptr(),
                0,
            ))?;
            let raw = (*frame.as_ptr()).data[0] as *mut std::ffi::c_void;
            let index = (*frame.as_ptr()).data[1] as usize as u32;
            // A borrowed pointer owned by the frame; `cloned` adds our own reference.
            let texture = ID3D11Texture2D::from_raw_borrowed(&raw)
                .cloned()
                .ok_or(EncoderError::HwFrames(-1))?;
            Ok((texture, index))
        }
    }
}

impl Drop for HwFrames {
    fn drop(&mut self) {
        // SAFETY: both are references we own (null ones are ignored by av_buffer_unref).
        unsafe {
            ffi::av_buffer_unref(&mut self.frames);
            ffi::av_buffer_unref(&mut self.device);
        }
    }
}

fn check(code: i32) -> Result<(), EncoderError> {
    if code < 0 {
        Err(EncoderError::HwFrames(code))
    } else {
        Ok(())
    }
}
