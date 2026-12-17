//! Monitor capture with DXGI Desktop Duplication: no yellow border on any Windows version,
//! but only whole monitors. The cursor is not part of the picture, so it is drawn here.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{E_ACCESSDENIED, POINT, RECT};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_BOX,
    D3D11_RESOURCE_MISC_GDI_COMPATIBLE, D3D11_TEXTURE2D_DESC, D3D11_USAGE_DEFAULT, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_MODE_ROTATION_IDENTITY, DXGI_MODE_ROTATION_UNSPECIFIED,
    DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::{
    DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_MODE_CHANGE_IN_PROGRESS, DXGI_ERROR_NOT_CURRENTLY_AVAILABLE,
    DXGI_ERROR_SESSION_DISCONNECTED, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_DESC,
    DXGI_OUTDUPL_FRAME_INFO, IDXGIDevice, IDXGIOutput1, IDXGIOutputDuplication, IDXGIResource,
    IDXGISurface1,
};
use windows::Win32::Graphics::Gdi::{DeleteObject, HMONITOR};
use windows::Win32::UI::WindowsAndMessaging::{
    CURSOR_SHOWING, CURSORINFO, DI_NORMAL, DrawIconEx, GetCursorInfo, GetIconInfo, HCURSOR, HICON,
    ICONINFO,
};
use windows_core::{HRESULT, Interface};

use crate::session::{Frame, Latest, lock};
use crate::targets::monitor_handle;
use crate::{CaptureError, Gpu};

/// Pause between two looks for a new picture. `AcquireNextFrame` holds the device lock for as
/// long as it waits, and the encoder shares the device: waiting inside it stalled every encoded
/// frame by up to a desktop frame (20–40 ms in games, dropped frames in the video). So the
/// duplication is only asked without waiting, and the thread sleeps between asks.
const POLL: Duration = Duration::from_millis(2);
/// Pause between attempts to get the picture back (mode change, UAC prompt, fullscreen switch).
const REOPEN_EVERY: Duration = Duration::from_millis(250);
/// A look for a new picture that takes this long blocked the encoder meanwhile: worth a log line.
const SLOW_CALL: Duration = Duration::from_millis(100);
/// At most one such line per this long.
const SLOW_LOG_EVERY: Duration = Duration::from_secs(60);

/// A running duplication of one monitor; frames come from its own thread.
pub(crate) struct Duplication {
    latest: Arc<Latest>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    width: u32,
    height: u32,
}

impl Duplication {
    /// Starts duplicating a monitor by device name; `None` is the primary one.
    /// Fails right away when this GPU cannot duplicate it (a laptop with two GPUs,
    /// a rotated monitor, a remote session), so the caller can use WGC instead.
    /// [`CaptureError::NotNow`] means it may work in a moment (the lock screen or a UAC
    /// prompt is in front).
    pub(crate) fn start(gpu: Arc<Gpu>, monitor: Option<&str>) -> Result<Self, CaptureError> {
        let monitor = monitor.map(str::to_owned);
        let latest = Arc::new(Latest::default());
        let stop = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = mpsc::channel();
        let thread = {
            let latest = Arc::clone(&latest);
            let stop = Arc::clone(&stop);
            std::thread::Builder::new()
                .name("capture-duplication".into())
                .spawn(move || run(&gpu, monitor.as_deref(), &latest, &stop, &ready_tx))
                .map_err(|_| CaptureError::Unsupported)?
        };
        match ready_rx.recv() {
            Ok(Ok((width, height))) => {
                tracing::info!(width, height, "duplication started");
                Ok(Self {
                    latest,
                    stop,
                    thread: Some(thread),
                    width,
                    height,
                })
            }
            Ok(Err(err)) => {
                let _ = thread.join();
                Err(err)
            }
            Err(_) => {
                let _ = thread.join();
                Err(CaptureError::Unsupported)
            }
        }
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    pub(crate) fn latest(&self) -> &Latest {
        &self.latest
    }
}

impl Drop for Duplication {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        tracing::info!("duplication stopped");
    }
}

type Ready = mpsc::Sender<Result<(u32, u32), CaptureError>>;

fn run(gpu: &Gpu, monitor: Option<&str>, latest: &Latest, stop: &AtomicBool, ready: &Ready) {
    let opened = monitor_handle(monitor)
        .ok_or(CaptureError::NoMonitor)
        .and_then(|handle| Output::open(gpu, handle));
    let mut output = match opened {
        Ok(output) => {
            let _ = ready.send(Ok((output.width, output.height)));
            output
        }
        Err(err) => {
            let _ = ready.send(Err(err));
            return;
        }
    };
    let mut cursor = Cursor::default();
    let mut slow = SlowCalls::default();
    // Losses since the last picture. Only the first of a run gets an info line: a protected
    // video or the lock screen can take the picture away many times a second, and logging each
    // loss once filled a log file with gigabytes in a day.
    let mut losses = 0u32;
    while !stop.load(Ordering::Relaxed) {
        match output.next(gpu, latest, &mut cursor, &mut slow) {
            Ok(()) => {
                if losses > 0 && output.has_picture {
                    tracing::info!(losses, "duplication works again");
                    losses = 0;
                }
            }
            Err(err) => {
                losses = losses.saturating_add(1);
                if losses == 1 {
                    tracing::info!(error = %err, "duplication lost, opening it again");
                } else {
                    tracing::debug!(error = %err, losses, "duplication lost again");
                }
                // The lost duplication has to go before a new one is made: while it was alive,
                // every new duplication of the output was lost at once, about a thousand times
                // a second (a flickering cursor on screen) until the capture was restarted.
                let useless = !output.has_picture;
                drop(output);
                if useless {
                    // Lost before it gave a single picture: whatever the cause, opening it
                    // again at once would only spin.
                    std::thread::sleep(REOPEN_EVERY);
                }
                match reopen(gpu, monitor, stop) {
                    Some(again) => output = again,
                    None => break,
                }
            }
        }
    }
    latest.closed.store(true, Ordering::Relaxed);
}

/// Opens the monitor again until it works, the monitor is gone or a stop is asked.
fn reopen(gpu: &Gpu, monitor: Option<&str>, stop: &AtomicBool) -> Option<Output> {
    while !stop.load(Ordering::Relaxed) {
        // An unplugged monitor ends the session: the video thread then picks another one.
        let handle = monitor_handle(monitor)?;
        match Output::open(gpu, handle) {
            Ok(output) => return Some(output),
            Err(err) => tracing::debug!(error = %err, "duplication not available yet"),
        }
        std::thread::sleep(REOPEN_EVERY);
    }
    None
}

/// Rate-limited warnings about duplication calls that held the device for long.
#[derive(Default)]
struct SlowCalls {
    last_warned: Option<Instant>,
}

impl SlowCalls {
    fn check(&mut self, took: Duration) {
        if took < SLOW_CALL
            || self
                .last_warned
                .is_some_and(|t| t.elapsed() < SLOW_LOG_EVERY)
        {
            return;
        }
        self.last_warned = Some(Instant::now());
        tracing::warn!(
            ms = took.as_millis() as u64,
            "asking the duplication for a picture blocked the GPU device"
        );
    }
}

/// Failures of `DuplicateOutput` that pass by themselves: the secure desktop of a UAC prompt
/// or the lock screen, a display mode change, another program holding the duplication for the
/// moment, a disconnected remote session.
fn is_transient(code: HRESULT) -> bool {
    [
        E_ACCESSDENIED,
        DXGI_ERROR_ACCESS_LOST,
        DXGI_ERROR_MODE_CHANGE_IN_PROGRESS,
        DXGI_ERROR_NOT_CURRENTLY_AVAILABLE,
        DXGI_ERROR_SESSION_DISCONNECTED,
    ]
    .contains(&code)
}

fn open_failed(err: windows_core::Error) -> CaptureError {
    if is_transient(err.code()) {
        CaptureError::NotNow(err)
    } else {
        CaptureError::Windows(err)
    }
}

/// One duplicated output with the textures its pictures go into.
struct Output {
    duplication: IDXGIOutputDuplication,
    /// Top-left corner of the monitor on the virtual desktop, for the cursor position.
    origin: POINT,
    width: u32,
    height: u32,
    /// The desktop without the cursor: the picture to draw a moved cursor on again.
    clean: ID3D11Texture2D,
    /// `clean` is behind: the last pictures went out without a cursor, straight into `shown`,
    /// which then holds the newer desktop.
    clean_stale: bool,
    /// Whether a desktop picture arrived yet; until then the textures are black.
    has_picture: bool,
    /// Where the picture with the cursor is put together, out of the encoder's sight.
    work: ID3D11Texture2D,
    /// The published picture, only ever changed by one whole copy, so the encoder never sees
    /// it half-drawn (without the cursor). Recreated with every new output, so a frame handed
    /// out before a mode change keeps its own size. Not GDI-compatible: the encoder's video
    /// processor refuses such textures.
    shown: ID3D11Texture2D,
    /// Whether `shown` has the cursor drawn in.
    cursor_drawn: bool,
}

impl Output {
    fn open(gpu: &Gpu, monitor: HMONITOR) -> Result<Self, CaptureError> {
        let device: IDXGIDevice = gpu.device.cast()?;
        // SAFETY: plain getter on a valid device.
        let adapter = unsafe { device.GetAdapter() }?;
        let mut index = 0;
        // SAFETY: enumerating outputs stops at the first error (no more outputs).
        while let Ok(output) = unsafe { adapter.EnumOutputs(index) } {
            index += 1;
            // SAFETY: plain getter on a valid output.
            let desc = unsafe { output.GetDesc() }?;
            if desc.Monitor != monitor {
                continue;
            }
            let output: IDXGIOutput1 = output.cast()?;
            // SAFETY: the device belongs to the adapter that owns this output.
            let duplication =
                unsafe { output.DuplicateOutput(&gpu.device) }.map_err(open_failed)?;
            // SAFETY: plain getter on a valid duplication.
            let dupl_desc: DXGI_OUTDUPL_DESC = unsafe { duplication.GetDesc() };
            let rotated = dupl_desc.Rotation != DXGI_MODE_ROTATION_IDENTITY
                && dupl_desc.Rotation != DXGI_MODE_ROTATION_UNSPECIFIED;
            if rotated || dupl_desc.DesktopImageInSystemMemory.as_bool() {
                // Pictures would come sideways or need a CPU copy; WGC handles both.
                return Err(CaptureError::Unsupported);
            }
            let (width, height) = (dupl_desc.ModeDesc.Width, dupl_desc.ModeDesc.Height);
            let RECT { left, top, .. } = desc.DesktopCoordinates;
            return Ok(Self {
                duplication,
                origin: POINT { x: left, y: top },
                width,
                height,
                clean: new_texture(gpu, width, height, false)?,
                clean_stale: false,
                has_picture: false,
                work: new_texture(gpu, width, height, false)?,
                shown: new_texture(gpu, width, height, false)?,
                cursor_drawn: false,
            });
        }
        // The monitor is driven by another GPU than the one the encoder uses.
        Err(CaptureError::Unsupported)
    }

    /// Takes the next picture or cursor move, if there is one, and publishes it. An error
    /// means the duplication is lost and has to be opened again.
    fn next(
        &mut self,
        gpu: &Gpu,
        latest: &Latest,
        cursor: &mut Cursor,
        slow: &mut SlowCalls,
    ) -> Result<(), CaptureError> {
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut resource: Option<IDXGIResource> = None;
        let started = Instant::now();
        // SAFETY: both out-pointers are valid locals.
        let acquired = unsafe {
            self.duplication
                .AcquireNextFrame(0, &mut info, &mut resource)
        };
        slow.check(started.elapsed());
        match acquired {
            Ok(()) => {}
            Err(err) if err.code() == DXGI_ERROR_WAIT_TIMEOUT => {
                std::thread::sleep(POLL);
                return Ok(());
            }
            Err(err) => return Err(err.into()),
        }
        let result = self.take(gpu, latest, cursor, &info, resource);
        // SAFETY: matches the successful AcquireNextFrame above.
        let released = unsafe { self.duplication.ReleaseFrame() };
        result?;
        released.map_err(Into::into)
    }

    fn take(
        &mut self,
        gpu: &Gpu,
        latest: &Latest,
        cursor: &mut Cursor,
        info: &DXGI_OUTDUPL_FRAME_INFO,
        resource: Option<IDXGIResource>,
    ) -> Result<(), CaptureError> {
        let desktop: Option<ID3D11Texture2D> = match resource {
            Some(resource) if info.LastPresentTime != 0 => Some(resource.cast()?),
            _ => None,
        };
        if desktop.is_some() {
            self.has_picture = true;
        }
        let spot = cursor.locate((self.width, self.height), self.origin);
        let step = plan(Changes {
            has_picture: self.has_picture,
            picture: desktop.is_some(),
            pointer: info.LastMouseUpdateTime != 0,
            first: lock(&latest.frame).is_none(),
            cursor_visible: spot.is_some(),
            cursor_drawn: self.cursor_drawn,
        });
        match step {
            Step::Nothing => return Ok(()),
            Step::Desktop => {
                let mut frame = lock(&latest.frame);
                // One copy, straight into the published texture: in a game the cursor is
                // hidden, and this is all a picture costs.
                // SAFETY: same size and format (the duplication's own mode); the context locks
                // itself.
                unsafe {
                    match &desktop {
                        Some(desktop) => {
                            gpu.context.CopyResource(&self.shown, desktop);
                            self.clean_stale = true;
                        }
                        // The cursor went away: `clean` is current, it was drawn on last time.
                        None => gpu.context.CopyResource(&self.shown, &self.clean),
                    }
                }
                self.cursor_drawn = false;
                publish(&mut frame, &self.shown, self.width, self.height);
            }
            Step::WithCursor => {
                // SAFETY: same size and format; the context locks itself.
                unsafe {
                    match &desktop {
                        Some(desktop) => gpu.context.CopyResource(&self.clean, desktop),
                        // `shown` holds the newest desktop, without a cursor.
                        None if self.clean_stale => {
                            gpu.context.CopyResource(&self.clean, &self.shown);
                        }
                        None => {}
                    }
                    gpu.context.CopyResource(&self.work, &self.clean);
                }
                self.clean_stale = false;
                if let Some(spot) = &spot {
                    cursor.draw(gpu, &self.work, spot);
                }
                let mut frame = lock(&latest.frame);
                // One copy is one command on the self-locking context: the encoder gets the old
                // picture or the new one, never the desktop with the cursor not drawn yet.
                // SAFETY: same size and format; the context locks itself.
                unsafe { gpu.context.CopyResource(&self.shown, &self.work) };
                self.cursor_drawn = true;
                publish(&mut frame, &self.shown, self.width, self.height);
            }
        }
        Ok(())
    }
}

fn publish(frame: &mut Option<Frame>, texture: &ID3D11Texture2D, width: u32, height: u32) {
    let seq = frame.as_ref().map_or(1, |f| f.seq + 1);
    *frame = Some(Frame {
        texture: texture.clone(),
        width,
        height,
        seq,
    });
}

/// What one duplication frame brought.
#[derive(Debug, Clone, Copy)]
struct Changes {
    /// A desktop picture arrived since the duplication was opened.
    has_picture: bool,
    /// This frame has a new desktop picture.
    picture: bool,
    /// The pointer moved or changed shape.
    pointer: bool,
    /// Nothing was published yet.
    first: bool,
    /// The cursor shows on this monitor now.
    cursor_visible: bool,
    /// The published picture has the cursor in it.
    cursor_drawn: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Nothing,
    /// The desktop alone goes out.
    Desktop,
    /// The desktop with the cursor drawn on it goes out.
    WithCursor,
}

/// What to publish. Nothing goes out before the first desktop picture: a (re)opened
/// duplication may first report only the cursor, and publishing the still-black texture then
/// recorded a black screen until something on the monitor changed. A hidden pointer that moves
/// (games recenter it all the time) changes nothing that shows, so it costs nothing either.
fn plan(c: Changes) -> Step {
    if !c.has_picture || !(c.picture || c.pointer || c.first) {
        return Step::Nothing;
    }
    if c.cursor_visible {
        Step::WithCursor
    } else if c.picture || c.first || c.cursor_drawn {
        Step::Desktop
    } else {
        Step::Nothing
    }
}

/// Side of the square the cursor is drawn in; Windows cursors at their largest size fit.
const PATCH: u32 = 256;

/// Where the cursor shows on the monitor right now.
struct Spot {
    handle: HCURSOR,
    /// Top-left corner of the cursor image on the monitor picture.
    x: i32,
    y: i32,
    /// The part of the picture the cursor patch covers.
    area: D3D11_BOX,
}

/// Draws the system cursor with GDI, as Windows itself would show it. GDI needs a
/// GDI-compatible texture, so the area under the cursor goes through a small one.
#[derive(Default)]
struct Cursor {
    /// The last cursor seen and its hot spot, so icon details are read once per shape.
    shape: Option<(HCURSOR, POINT)>,
    patch: Option<ID3D11Texture2D>,
}

impl Cursor {
    /// The cursor as it is now, or `None` when it is hidden or not on this monitor.
    fn locate(&mut self, size: (u32, u32), origin: POINT) -> Option<Spot> {
        let mut info = CURSORINFO {
            cbSize: size_of::<CURSORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: `info` is a CURSORINFO with its size set.
        if unsafe { GetCursorInfo(&mut info) }.is_err()
            || info.flags.0 & CURSOR_SHOWING.0 == 0
            || info.hCursor.is_invalid()
        {
            return None;
        }
        let hotspot = self.hotspot(info.hCursor);
        let x = info.ptScreenPos.x - origin.x - hotspot.x;
        let y = info.ptScreenPos.y - origin.y - hotspot.y;
        let area = patch_area(x, y, size)?;
        Some(Spot {
            handle: info.hCursor,
            x,
            y,
            area,
        })
    }

    fn draw(&mut self, gpu: &Gpu, texture: &ID3D11Texture2D, spot: &Spot) {
        if self.patch.is_none() {
            self.patch = new_texture(gpu, PATCH, PATCH, true)
                .map_err(|err| tracing::warn!(error = %err, "cannot draw the cursor"))
                .ok();
        }
        let Some(patch) = &self.patch else { return };
        let Ok(surface) = patch.cast::<IDXGISurface1>() else {
            return;
        };
        let area = spot.area;
        let back = D3D11_BOX {
            right: area.right - area.left,
            bottom: area.bottom - area.top,
            back: 1,
            ..area
        };
        // SAFETY: `area` lies inside the frame and fits in the patch; same format.
        unsafe {
            gpu.context
                .CopySubresourceRegion(patch, 0, 0, 0, 0, texture, 0, Some(&area));
        }
        // SAFETY: the patch is GDI-compatible BGRA; `false` keeps the copied picture.
        let Ok(dc) = (unsafe { surface.GetDC(false) }) else {
            return;
        };
        let (dx, dy) = (spot.x - area.left as i32, spot.y - area.top as i32);
        // SAFETY: a valid DC and cursor handle; size 0 uses the cursor's own size.
        let _ = unsafe { DrawIconEx(dc, dx, dy, HICON(spot.handle.0), 0, 0, 0, None, DI_NORMAL) };
        // SAFETY: matches the GetDC above; no dirty rectangle means the whole surface.
        let _ = unsafe { surface.ReleaseDC(None) };
        let from = D3D11_BOX {
            left: 0,
            top: 0,
            front: 0,
            ..back
        };
        // SAFETY: the box lies inside the patch and lands inside the frame; same format.
        unsafe {
            gpu.context.CopySubresourceRegion(
                texture,
                0,
                area.left,
                area.top,
                0,
                patch,
                0,
                Some(&from),
            );
        }
    }

    fn hotspot(&mut self, handle: HCURSOR) -> POINT {
        if let Some((known, spot)) = self.shape
            && known == handle
        {
            return spot;
        }
        let mut icon = ICONINFO::default();
        // SAFETY: `icon` is a valid out-pointer; the bitmaps it returns are deleted below.
        let spot = match unsafe { GetIconInfo(HICON(handle.0), &mut icon) } {
            Ok(()) => {
                // SAFETY: GetIconInfo created these bitmaps for us; nothing else uses them.
                unsafe {
                    if !icon.hbmMask.is_invalid() {
                        let _ = DeleteObject(icon.hbmMask.into());
                    }
                    if !icon.hbmColor.is_invalid() {
                        let _ = DeleteObject(icon.hbmColor.into());
                    }
                }
                POINT {
                    x: icon.xHotspot as i32,
                    y: icon.yHotspot as i32,
                }
            }
            Err(_) => POINT::default(),
        };
        self.shape = Some((handle, spot));
        spot
    }
}

/// The part of a `size` frame a cursor patch at `(x, y)` covers, or `None` when it is off
/// the frame.
fn patch_area(x: i32, y: i32, size: (u32, u32)) -> Option<D3D11_BOX> {
    let clamp = |v: i32, max: u32| v.clamp(0, max as i32) as u32;
    let left = clamp(x, size.0);
    let top = clamp(y, size.1);
    let right = clamp(x.saturating_add(PATCH as i32), size.0);
    let bottom = clamp(y.saturating_add(PATCH as i32), size.1);
    (left < right && top < bottom).then_some(D3D11_BOX {
        left,
        top,
        front: 0,
        right,
        bottom,
        back: 1,
    })
}

fn new_texture(
    gpu: &Gpu,
    width: u32,
    height: u32,
    gdi: bool,
) -> Result<ID3D11Texture2D, CaptureError> {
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
        MiscFlags: if gdi {
            D3D11_RESOURCE_MISC_GDI_COMPATIBLE.0 as u32
        } else {
            0
        },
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
    use crate::{Session, init_thread, monitors, read_bgra};

    #[test]
    fn duplicates_the_primary_monitor() {
        init_thread();
        let gpu = Arc::new(Gpu::new().unwrap());
        let session = match Session::start_duplication(Arc::clone(&gpu), None) {
            Ok(session) => session,
            // A machine whose monitor hangs on another GPU (or a remote session) cannot test this.
            Err(CaptureError::Unsupported) => return,
            Err(err) => panic!("{err}"),
        };
        let frame = session.wait_frame(Duration::from_secs(3)).unwrap();
        let primary = &monitors()[0];
        assert_eq!((frame.width, frame.height), (primary.width, primary.height));
        assert_eq!(session.size(), (primary.width, primary.height));
        let picture = read_bgra(&gpu, &frame).unwrap();
        assert_eq!(
            picture.data.len(),
            (frame.width * frame.height * 4) as usize
        );
        assert!(!session.is_closed());
    }

    /// The encoder shares the device: while the duplication waits for a picture, the device
    /// must stay free. Waiting inside `AcquireNextFrame` kept it locked, and encoding a frame
    /// took 20–40 ms instead of a fraction of one.
    #[test]
    fn the_device_stays_free_while_waiting_for_a_picture() {
        init_thread();
        let gpu = Arc::new(Gpu::new().unwrap());
        let session = match Session::start_duplication(Arc::clone(&gpu), None) {
            Ok(session) => session,
            Err(CaptureError::Unsupported) => return,
            Err(err) => panic!("{err}"),
        };
        session.wait_frame(Duration::from_secs(3)).unwrap();
        let mut total = Duration::ZERO;
        for _ in 0..100 {
            let started = Instant::now();
            // SAFETY: a plain call on the device's own context.
            unsafe { gpu.context.Flush() };
            total += started.elapsed();
            std::thread::sleep(Duration::from_millis(7));
        }
        let average = total / 100;
        assert!(average < Duration::from_millis(2), "{average:?}");
    }

    #[test]
    fn cursor_patch_stays_inside_the_frame() {
        let size = (1920, 1080);
        let inside = patch_area(100, 200, size).unwrap();
        assert_eq!((inside.left, inside.top), (100, 200));
        assert_eq!((inside.right, inside.bottom), (100 + PATCH, 200 + PATCH));

        let corner = patch_area(1900, 1070, size).unwrap();
        assert_eq!((corner.right, corner.bottom), (1920, 1080));

        let above = patch_area(-10, -20, size).unwrap();
        assert_eq!((above.left, above.top), (0, 0));
        assert_eq!((above.right, above.bottom), (PATCH - 10, PATCH - 20));

        assert!(patch_area(-300, 0, size).is_none());
        assert!(patch_area(1920, 0, size).is_none());
    }

    fn changes() -> Changes {
        Changes {
            has_picture: true,
            picture: false,
            pointer: false,
            first: false,
            cursor_visible: false,
            cursor_drawn: false,
        }
    }

    #[test]
    fn nothing_is_published_before_the_desktop_picture() {
        // A cursor-only first frame used to publish a black texture.
        let before = Changes {
            has_picture: false,
            first: true,
            ..changes()
        };
        assert_eq!(
            plan(Changes {
                pointer: true,
                cursor_visible: true,
                ..before
            }),
            Step::Nothing
        );
        assert_eq!(plan(before), Step::Nothing);
        assert_eq!(
            plan(Changes {
                first: true,
                ..changes()
            }),
            Step::Desktop
        );
        assert_eq!(plan(changes()), Step::Nothing);
    }

    #[test]
    fn a_hidden_pointer_moving_publishes_nothing() {
        // Games hide the cursor and move it all the time.
        let moved = Changes {
            pointer: true,
            ..changes()
        };
        assert_eq!(plan(moved), Step::Nothing);
        // A new game picture goes out alone, without the cursor work.
        assert_eq!(
            plan(Changes {
                picture: true,
                ..moved
            }),
            Step::Desktop
        );
    }

    #[test]
    fn a_visible_cursor_is_drawn_and_removed_once() {
        let visible = Changes {
            pointer: true,
            cursor_visible: true,
            ..changes()
        };
        assert_eq!(plan(visible), Step::WithCursor);
        // The cursor hides: the picture without it goes out once.
        let hidden = Changes {
            cursor_drawn: true,
            ..changes()
        };
        assert_eq!(
            plan(Changes {
                pointer: true,
                ..hidden
            }),
            Step::Desktop
        );
    }

    #[test]
    fn passing_failures_are_told_apart() {
        assert!(is_transient(E_ACCESSDENIED));
        assert!(is_transient(DXGI_ERROR_NOT_CURRENTLY_AVAILABLE));
        assert!(!is_transient(windows::Win32::Foundation::E_FAIL));
        assert!(matches!(
            open_failed(windows_core::Error::from(E_ACCESSDENIED)),
            CaptureError::NotNow(_)
        ));
    }

    #[test]
    fn a_missing_monitor_is_an_error() {
        init_thread();
        let gpu = Arc::new(Gpu::new().unwrap());
        assert!(matches!(
            Session::start_duplication(gpu, Some("no such monitor")),
            Err(CaptureError::NoMonitor)
        ));
    }
}
