//! Copies a captured frame to memory (screenshots only, never per video frame).

use windows::Win32::Graphics::Direct3D11::{
    D3D11_BOX, D3D11_CPU_ACCESS_READ, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};

use crate::{CaptureError, Frame, Gpu};

/// A picture in memory: BGRA, rows from the top, no padding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bgra {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

/// Reads the visible part of `frame` into memory.
pub fn read_bgra(gpu: &Gpu, frame: &Frame) -> Result<Bgra, CaptureError> {
    let (width, height) = (frame.width, frame.height);
    let desc = D3D11_TEXTURE2D_DESC {
        Width: width,
        Height: height,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_STAGING,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        ..Default::default()
    };
    let mut staging = None;
    // SAFETY: a plain staging texture description; no initial data.
    unsafe { gpu.device.CreateTexture2D(&desc, None, Some(&mut staging)) }?;
    let staging = staging.ok_or(CaptureError::Unsupported)?;
    let region = D3D11_BOX {
        left: 0,
        top: 0,
        front: 0,
        right: width,
        bottom: height,
        back: 1,
    };
    // SAFETY: the box lies inside the source frame and matches the staging size; same format.
    unsafe {
        gpu.context
            .CopySubresourceRegion(&staging, 0, 0, 0, 0, &frame.texture, 0, Some(&region));
    }
    let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
    // SAFETY: the staging texture has CPU read access; unmapped below.
    unsafe {
        gpu.context
            .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
    }?;
    let row = width as usize * 4;
    let mut data = Vec::with_capacity(row * height as usize);
    for y in 0..height as usize {
        // SAFETY: Map returned `height` rows `RowPitch` bytes apart, each at least `row` long.
        let line = unsafe {
            std::slice::from_raw_parts(
                (mapped.pData as *const u8).add(y * mapped.RowPitch as usize),
                row,
            )
        };
        data.extend_from_slice(line);
    }
    // SAFETY: matches the Map above.
    unsafe { gpu.context.Unmap(&staging, 0) };
    Ok(Bgra {
        width,
        height,
        data,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use super::*;
    use crate::{Session, Target, init_thread};

    #[test]
    fn reads_a_monitor_frame() {
        init_thread();
        let gpu = Arc::new(Gpu::new().unwrap());
        let session = Session::start(Arc::clone(&gpu), &Target::Monitor(None)).unwrap();
        let frame = session.wait_frame(Duration::from_secs(3)).unwrap();
        let picture = read_bgra(&gpu, &frame).unwrap();
        assert_eq!(
            picture.data.len(),
            (picture.width * picture.height * 4) as usize
        );
    }
}
