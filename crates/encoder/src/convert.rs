//! BGRA → NV12 conversion and scaling on the GPU with the D3D11 video processor.

use std::mem::ManuallyDrop;

use capture::{Frame, Gpu};
use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_TEX2D_ARRAY_VPOV, D3D11_TEX2D_VPIV, D3D11_TEX2D_VPOV, D3D11_TEXTURE2D_DESC,
    D3D11_VIDEO_COLOR, D3D11_VIDEO_COLOR_0, D3D11_VIDEO_COLOR_RGBA,
    D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE, D3D11_VIDEO_PROCESSOR_CONTENT_DESC,
    D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC, D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0,
    D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC, D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0,
    D3D11_VIDEO_PROCESSOR_STREAM, D3D11_VIDEO_USAGE_OPTIMAL_SPEED, D3D11_VPIV_DIMENSION_TEXTURE2D,
    D3D11_VPOV_DIMENSION_TEXTURE2D, D3D11_VPOV_DIMENSION_TEXTURE2DARRAY, ID3D11Texture2D,
    ID3D11VideoContext1, ID3D11VideoDevice, ID3D11VideoProcessor, ID3D11VideoProcessorEnumerator,
    ID3D11VideoProcessorInputView, ID3D11VideoProcessorOutputView,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709, DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709,
    DXGI_RATIONAL,
};
use windows_core::Interface;

use crate::EncoderError;

/// Output views kept at most; the encoder's frame pool stays far below this.
const MAX_OUTPUT_VIEWS: usize = 64;

struct Processor {
    input: (u32, u32),
    enumerator: ID3D11VideoProcessorEnumerator,
    processor: ID3D11VideoProcessor,
}

/// Converts captured frames into NV12 textures of a fixed output size, keeping proportions
/// (black bars when the source shape differs).
pub(crate) struct Converter {
    video_device: ID3D11VideoDevice,
    video_context: ID3D11VideoContext1,
    output: (u32, u32),
    fps: u32,
    processor: Option<Processor>,
    input_view: Option<(usize, ID3D11VideoProcessorInputView)>,
    output_views: Vec<(usize, u32, ID3D11VideoProcessorOutputView)>,
}

impl Converter {
    pub(crate) fn new(gpu: &Gpu, width: u32, height: u32, fps: u32) -> Result<Self, EncoderError> {
        let video_device: ID3D11VideoDevice = gpu
            .device
            .cast()
            .map_err(|_| EncoderError::NoVideoProcessor)?;
        let video_context: ID3D11VideoContext1 = gpu
            .context
            .cast()
            .map_err(|_| EncoderError::NoVideoProcessor)?;
        Ok(Self {
            video_device,
            video_context,
            output: (width, height),
            fps,
            processor: None,
            input_view: None,
            output_views: Vec::new(),
        })
    }

    /// Draws `frame` into slice `index` of the NV12 texture `target`.
    pub(crate) fn convert(
        &mut self,
        frame: &Frame,
        target: &ID3D11Texture2D,
        index: u32,
    ) -> Result<(), EncoderError> {
        let input_size = texture_size(&frame.texture);
        if self
            .processor
            .as_ref()
            .is_none_or(|p| p.input != input_size)
        {
            self.processor = Some(self.create_processor(input_size)?);
            self.input_view = None;
            self.output_views.clear();
        }
        let input = self.input_view(&frame.texture)?;
        let output = self.output_view(target, index)?;
        let Some(processor) = &self.processor else {
            return Err(EncoderError::NoVideoProcessor);
        };

        let source = RECT {
            left: 0,
            top: 0,
            right: frame.width as i32,
            bottom: frame.height as i32,
        };
        let dest = fit(frame.width, frame.height, self.output.0, self.output.1);
        let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
            Enable: true.into(),
            pInputSurface: ManuallyDrop::new(Some(input)),
            ..Default::default()
        };
        // SAFETY: all objects belong to the same device; rects lie inside the textures. The
        // stream holds one extra reference to the input view, released right after the call.
        let result = unsafe {
            let ctx = &self.video_context;
            ctx.VideoProcessorSetStreamSourceRect(&processor.processor, 0, true, Some(&source));
            ctx.VideoProcessorSetStreamDestRect(&processor.processor, 0, true, Some(&dest));
            ctx.VideoProcessorBlt(
                &processor.processor,
                &output,
                0,
                std::slice::from_ref(&stream),
            )
        };
        drop(ManuallyDrop::into_inner(std::mem::take(
            &mut stream.pInputSurface,
        )));
        Ok(result?)
    }

    fn create_processor(&self, input: (u32, u32)) -> Result<Processor, EncoderError> {
        let rate = DXGI_RATIONAL {
            Numerator: self.fps,
            Denominator: 1,
        };
        let desc = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: rate,
            InputWidth: input.0,
            InputHeight: input.1,
            OutputFrameRate: rate,
            OutputWidth: self.output.0,
            OutputHeight: self.output.1,
            Usage: D3D11_VIDEO_USAGE_OPTIMAL_SPEED,
        };
        // SAFETY: a filled content description; the returned objects are owned values.
        unsafe {
            let enumerator = self.video_device.CreateVideoProcessorEnumerator(&desc)?;
            let processor = self.video_device.CreateVideoProcessor(&enumerator, 0)?;
            let ctx = &self.video_context;
            ctx.VideoProcessorSetStreamFrameFormat(
                &processor,
                0,
                D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            );
            ctx.VideoProcessorSetStreamAutoProcessingMode(&processor, 0, false);
            ctx.VideoProcessorSetStreamColorSpace1(
                &processor,
                0,
                DXGI_COLOR_SPACE_RGB_FULL_G22_NONE_P709,
            );
            ctx.VideoProcessorSetOutputColorSpace1(
                &processor,
                DXGI_COLOR_SPACE_YCBCR_STUDIO_G22_LEFT_P709,
            );
            let black = D3D11_VIDEO_COLOR {
                Anonymous: D3D11_VIDEO_COLOR_0 {
                    RGBA: D3D11_VIDEO_COLOR_RGBA {
                        R: 0.0,
                        G: 0.0,
                        B: 0.0,
                        A: 1.0,
                    },
                },
            };
            ctx.VideoProcessorSetOutputBackgroundColor(&processor, false, &black);
            Ok(Processor {
                input,
                enumerator,
                processor,
            })
        }
    }

    fn input_view(
        &mut self,
        texture: &ID3D11Texture2D,
    ) -> Result<ID3D11VideoProcessorInputView, EncoderError> {
        let key = texture.as_raw() as usize;
        if let Some((k, view)) = &self.input_view
            && *k == key
        {
            return Ok(view.clone());
        }
        let Some(processor) = &self.processor else {
            return Err(EncoderError::NoVideoProcessor);
        };
        let desc = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
            FourCC: 0,
            ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
            Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                Texture2D: D3D11_TEX2D_VPIV {
                    MipSlice: 0,
                    ArraySlice: 0,
                },
            },
        };
        let mut view = None;
        // SAFETY: the texture and the enumerator belong to the same device.
        unsafe {
            self.video_device.CreateVideoProcessorInputView(
                texture,
                &processor.enumerator,
                &desc,
                Some(&mut view),
            )
        }?;
        let view = view.ok_or(EncoderError::NoVideoProcessor)?;
        self.input_view = Some((key, view.clone()));
        Ok(view)
    }

    fn output_view(
        &mut self,
        texture: &ID3D11Texture2D,
        index: u32,
    ) -> Result<ID3D11VideoProcessorOutputView, EncoderError> {
        let key = texture.as_raw() as usize;
        if let Some((_, _, view)) = self
            .output_views
            .iter()
            .find(|(k, i, _)| *k == key && *i == index)
        {
            return Ok(view.clone());
        }
        let Some(processor) = &self.processor else {
            return Err(EncoderError::NoVideoProcessor);
        };
        let mut info = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: `info` is a valid out-pointer.
        unsafe { texture.GetDesc(&mut info) };
        let desc = if info.ArraySize > 1 {
            D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2DARRAY,
                Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                    Texture2DArray: D3D11_TEX2D_ARRAY_VPOV {
                        MipSlice: 0,
                        FirstArraySlice: index,
                        ArraySize: 1,
                    },
                },
            }
        } else {
            D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_VPOV { MipSlice: 0 },
                },
            }
        };
        let mut view = None;
        // SAFETY: the texture (NV12, render target) and the enumerator share the device.
        unsafe {
            self.video_device.CreateVideoProcessorOutputView(
                texture,
                &processor.enumerator,
                &desc,
                Some(&mut view),
            )
        }?;
        let view = view.ok_or(EncoderError::NoVideoProcessor)?;
        if self.output_views.len() >= MAX_OUTPUT_VIEWS {
            self.output_views.clear();
        }
        self.output_views.push((key, index, view.clone()));
        Ok(view)
    }
}

fn texture_size(texture: &ID3D11Texture2D) -> (u32, u32) {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    // SAFETY: `desc` is a valid out-pointer.
    unsafe { texture.GetDesc(&mut desc) };
    (desc.Width, desc.Height)
}

/// The largest rectangle with the source's proportions centred in the output, even-aligned.
pub(crate) fn fit(src_w: u32, src_h: u32, out_w: u32, out_h: u32) -> RECT {
    let (src_w, src_h) = (u64::from(src_w.max(1)), u64::from(src_h.max(1)));
    let (out_w64, out_h64) = (u64::from(out_w), u64::from(out_h));
    let (w, h) = if src_w * out_h64 > out_w64 * src_h {
        (out_w64, out_w64 * src_h / src_w)
    } else {
        (out_h64 * src_w / src_h, out_h64)
    };
    let (w, h) = ((w as i32) & !1, (h as i32) & !1);
    let left = ((out_w as i32 - w) / 2) & !1;
    let top = ((out_h as i32 - h) / 2) & !1;
    RECT {
        left,
        top,
        right: left + w,
        bottom: top + h,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(r: RECT) -> (i32, i32, i32, i32) {
        (r.left, r.top, r.right, r.bottom)
    }

    #[test]
    fn same_shape_fills_the_output() {
        assert_eq!(rect(fit(1920, 1080, 1920, 1080)), (0, 0, 1920, 1080));
        assert_eq!(rect(fit(3840, 2160, 1920, 1080)), (0, 0, 1920, 1080));
    }

    #[test]
    fn narrow_source_gets_side_bars() {
        assert_eq!(rect(fit(1080, 1080, 1920, 1080)), (420, 0, 1500, 1080));
    }

    #[test]
    fn wide_source_gets_top_and_bottom_bars() {
        assert_eq!(rect(fit(2000, 500, 1000, 1000)), (0, 374, 1000, 624));
    }

    #[test]
    fn zero_source_does_not_divide_by_zero() {
        let r = fit(0, 0, 640, 360);
        assert!(r.right <= 640 && r.bottom <= 360);
    }
}
