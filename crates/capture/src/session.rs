//! A running capture session that keeps the newest frame on the GPU: Windows Graphics Capture,
//! or DXGI Desktop Duplication for a whole monitor without the yellow border.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{
    Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession,
};
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_TEXTURE2D_DESC,
    D3D11_USAGE_DEFAULT, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::System::WinRT::Direct3D11::IDirect3DDxgiInterfaceAccess;
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows_core::{IInspectable, Interface};

use crate::duplication::Duplication;
use crate::targets::monitor_handle;
use crate::{CaptureError, Gpu, Target};

const PIXEL_FORMAT: DirectXPixelFormat = DirectXPixelFormat::B8G8R8A8UIntNormalized;
const POOL_BUFFERS: i32 = 2;

/// The newest captured picture: a BGRA texture owned by the session.
#[derive(Clone)]
pub struct Frame {
    pub texture: ID3D11Texture2D,
    /// Size of the picture inside the texture (the texture may be larger after a resize).
    pub width: u32,
    pub height: u32,
    /// Grows by one with every new frame.
    pub seq: u64,
}

/// The newest frame of a session and whether its source is gone.
#[derive(Default)]
pub(crate) struct Latest {
    pub(crate) frame: Mutex<Option<Frame>>,
    pub(crate) closed: AtomicBool,
}

/// Captures one monitor or window until dropped.
pub struct Session {
    inner: Inner,
}

enum Inner {
    Wgc(Wgc),
    Duplication(Duplication),
}

impl Session {
    /// Starts capturing `target` with Windows Graphics Capture. Frames arrive on a system
    /// thread pool thread.
    pub fn start(gpu: Arc<Gpu>, target: &Target) -> Result<Self, CaptureError> {
        Wgc::start(gpu, target).map(|wgc| Self {
            inner: Inner::Wgc(wgc),
        })
    }

    /// Starts capturing a monitor (device name, `None` for the primary one) with DXGI Desktop
    /// Duplication. Fails with [`CaptureError::Unsupported`] when this GPU cannot do it.
    pub fn start_duplication(gpu: Arc<Gpu>, monitor: Option<&str>) -> Result<Self, CaptureError> {
        Duplication::start(gpu, monitor).map(|duplication| Self {
            inner: Inner::Duplication(duplication),
        })
    }

    /// Whether this session uses DXGI Desktop Duplication.
    pub fn is_duplication(&self) -> bool {
        matches!(self.inner, Inner::Duplication(_))
    }

    /// Size of the captured item when the session started.
    pub fn size(&self) -> (u32, u32) {
        match &self.inner {
            Inner::Wgc(wgc) => (wgc.width, wgc.height),
            Inner::Duplication(duplication) => duplication.size(),
        }
    }

    fn shared(&self) -> &Latest {
        match &self.inner {
            Inner::Wgc(wgc) => &wgc.shared.latest,
            Inner::Duplication(duplication) => duplication.latest(),
        }
    }

    /// The newest frame, if one arrived yet.
    pub fn latest(&self) -> Option<Frame> {
        lock(&self.shared().frame).clone()
    }

    /// Whether the captured window was closed (or the monitor unplugged).
    pub fn is_closed(&self) -> bool {
        self.shared().closed.load(Ordering::Relaxed)
    }

    /// Waits for the first frame, up to `timeout`.
    pub fn wait_frame(&self, timeout: Duration) -> Result<Frame, CaptureError> {
        let start = Instant::now();
        loop {
            if let Some(frame) = self.latest() {
                return Ok(frame);
            }
            if start.elapsed() > timeout || self.is_closed() {
                return Err(CaptureError::NoFrame);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

struct Shared {
    latest: Latest,
    pool_size: Mutex<SizeInt32>,
}

/// A Windows Graphics Capture session.
struct Wgc {
    shared: Arc<Shared>,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    width: u32,
    height: u32,
}

impl Wgc {
    fn start(gpu: Arc<Gpu>, target: &Target) -> Result<Self, CaptureError> {
        if !GraphicsCaptureSession::IsSupported()? {
            return Err(CaptureError::Unsupported);
        }
        let item = create_item(target)?;
        let size = item.Size()?;
        if size.Width <= 0 || size.Height <= 0 {
            return Err(CaptureError::NoWindow);
        }
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &gpu.winrt,
            PIXEL_FORMAT,
            POOL_BUFFERS,
            size,
        )?;
        let shared = Arc::new(Shared {
            latest: Latest::default(),
            pool_size: Mutex::new(size),
        });

        let on_frame = {
            let shared = Arc::clone(&shared);
            let gpu = Arc::clone(&gpu);
            TypedEventHandler::<Direct3D11CaptureFramePool, IInspectable>::new(move |pool, _| {
                if let Some(pool) = pool.as_ref()
                    && let Err(err) = take_frame(&gpu, &shared, pool)
                {
                    tracing::debug!(error = %err, "capture frame skipped");
                }
                Ok(())
            })
        };
        pool.FrameArrived(&on_frame)?;
        let on_closed = {
            let shared = Arc::clone(&shared);
            TypedEventHandler::<GraphicsCaptureItem, IInspectable>::new(move |_, _| {
                shared.latest.closed.store(true, Ordering::Relaxed);
                Ok(())
            })
        };
        item.Closed(&on_closed)?;

        let session = pool.CreateCaptureSession(&item)?;
        // Both properties are missing on older Windows 10 builds; capture still works there.
        let _ = session.SetIsCursorCaptureEnabled(true);
        if let Err(err) = session.SetIsBorderRequired(false) {
            tracing::debug!(error = %err, "cannot hide the capture border");
        }
        session.StartCapture()?;
        tracing::info!(
            ?target,
            width = size.Width,
            height = size.Height,
            "capture started"
        );
        Ok(Self {
            shared,
            pool,
            session,
            width: size.Width as u32,
            height: size.Height as u32,
        })
    }
}

impl Drop for Wgc {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
        tracing::info!("capture stopped");
    }
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic elsewhere cannot leave a texture handle half-written, so the value stays usable.
    mutex.lock().unwrap_or_else(|poison| poison.into_inner())
}

fn create_item(target: &Target) -> Result<GraphicsCaptureItem, CaptureError> {
    let interop = windows_core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
    match target {
        Target::Monitor(id) => {
            let monitor = monitor_handle(id.as_deref()).ok_or(CaptureError::NoMonitor)?;
            // SAFETY: a valid monitor handle from EnumDisplayMonitors.
            Ok(unsafe { interop.CreateForMonitor(monitor) }?)
        }
        Target::Window(hwnd) => {
            // SAFETY: the handle may be stale; the call then fails with an error, not UB.
            unsafe { interop.CreateForWindow(HWND(*hwnd as *mut _)) }
                .map_err(|_| CaptureError::NoWindow)
        }
    }
}

/// Copies the newest pool frame into the session's own texture.
fn take_frame(
    gpu: &Gpu,
    shared: &Shared,
    pool: &Direct3D11CaptureFramePool,
) -> Result<(), CaptureError> {
    let frame = pool.TryGetNextFrame()?;
    let content = frame.ContentSize()?;
    let access: IDirect3DDxgiInterfaceAccess = frame.Surface()?.cast()?;
    // SAFETY: the surface of a WGC frame is always backed by a D3D11 texture.
    let source: ID3D11Texture2D = unsafe { access.GetInterface() }?;
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    // SAFETY: `desc` is a valid out-pointer.
    unsafe { source.GetDesc(&mut desc) };

    {
        let mut latest = lock(&shared.latest.frame);
        let reuse = latest
            .as_ref()
            .filter(|f| texture_size(&f.texture) == (desc.Width, desc.Height))
            .map(|f| f.texture.clone());
        let texture = match reuse {
            Some(texture) => texture,
            None => new_texture(gpu, desc.Width, desc.Height)?,
        };
        // SAFETY: both textures have the same size and format; the context locks itself.
        unsafe { gpu.context.CopyResource(&texture, &source) };
        let seq = latest.as_ref().map_or(1, |f| f.seq + 1);
        *latest = Some(Frame {
            texture,
            width: (content.Width.max(1) as u32).min(desc.Width),
            height: (content.Height.max(1) as u32).min(desc.Height),
            seq,
        });
    }
    let _ = frame.Close();

    // A window changed size: the pool follows so the next frames are not cropped.
    let mut pool_size = lock(&shared.pool_size);
    if content.Width > 0
        && content.Height > 0
        && (content.Width != pool_size.Width || content.Height != pool_size.Height)
    {
        pool.Recreate(&gpu.winrt, PIXEL_FORMAT, POOL_BUFFERS, content)?;
        *pool_size = content;
    }
    Ok(())
}

fn texture_size(texture: &ID3D11Texture2D) -> (u32, u32) {
    let mut desc = D3D11_TEXTURE2D_DESC::default();
    // SAFETY: `desc` is a valid out-pointer.
    unsafe { texture.GetDesc(&mut desc) };
    (desc.Width, desc.Height)
}

fn new_texture(gpu: &Gpu, width: u32, height: u32) -> Result<ID3D11Texture2D, CaptureError> {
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
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
        ..Default::default()
    };
    let mut texture = None;
    // SAFETY: `desc` describes a plain 2D texture; no initial data.
    unsafe { gpu.device.CreateTexture2D(&desc, None, Some(&mut texture)) }?;
    texture.ok_or(CaptureError::Unsupported)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{init_thread, monitors};

    #[test]
    fn captures_the_primary_monitor() {
        init_thread();
        let gpu = Arc::new(Gpu::new().unwrap());
        let session = Session::start(Arc::clone(&gpu), &Target::Monitor(None)).unwrap();
        let frame = session.wait_frame(Duration::from_secs(3)).unwrap();
        let primary = &monitors()[0];
        assert_eq!((frame.width, frame.height), (primary.width, primary.height));
        assert_eq!(session.size(), (primary.width, primary.height));
        assert!(!session.is_closed());
    }

    #[test]
    fn a_session_thread_can_end() {
        // When the only COM thread ended, Windows tore the apartment down under WGC's
        // background callbacks and the process crashed a moment later.
        std::thread::spawn(|| {
            init_thread();
            let gpu = Arc::new(Gpu::new().unwrap());
            let session = Session::start(gpu, &Target::Monitor(None)).unwrap();
            session.wait_frame(Duration::from_secs(3)).unwrap();
        })
        .join()
        .unwrap();
        std::thread::sleep(Duration::from_secs(2));
    }

    #[test]
    fn a_missing_window_is_an_error() {
        init_thread();
        let gpu = Arc::new(Gpu::new().unwrap());
        assert!(matches!(
            Session::start(gpu, &Target::Window(0x1234_5678)),
            Err(CaptureError::NoWindow)
        ));
    }
}
