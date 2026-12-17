//! The D3D11 device shared by capture, colour conversion and the hardware encoder.

use std::sync::OnceLock;
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_CREATE_DEVICE_FLAG, D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
    D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Multithread,
};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;

use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoIncrementMTAUsage, CoInitializeEx};
use windows::Win32::System::WinRT::Direct3D11::CreateDirect3D11DeviceFromDXGIDevice;
use windows_core::Interface;

use crate::CaptureError;

/// A hardware D3D11 device with its immediate context.
///
/// The device is created multithread-protected, so the capture callback thread and the encoder
/// thread may both use the immediate context.
pub struct Gpu {
    pub device: ID3D11Device,
    pub context: ID3D11DeviceContext,
    pub(crate) winrt: IDirect3DDevice,
    /// PCI vendor id of the adapter (0x10DE NVIDIA, 0x1002 AMD, 0x8086 Intel); 0 if unknown.
    vendor: u32,
}

/// PCI vendor ids of the GPU makers whose encoders FFmpeg drives.
pub mod vendor {
    pub const NVIDIA: u32 = 0x10DE;
    pub const AMD: u32 = 0x1002;
    pub const INTEL: u32 = 0x8086;
}

// SAFETY: ID3D11Device is free-threaded, and the immediate context is guarded by D3D11's own lock
// (`SetMultithreadProtected(true)` in `Gpu::new`). The WinRT device wraps the same device.
unsafe impl Send for Gpu {}
// SAFETY: see `Send` above; every method used on these objects takes the D3D11 lock internally.
unsafe impl Sync for Gpu {}

/// Prepares the calling thread for COM and WinRT calls (multithreaded apartment).
/// Safe to call more than once; a thread already in another apartment keeps it.
pub fn init_thread() {
    // WGC finishes closing a session on system threads after `Close`. If the last thread of the
    // multithreaded apartment ends meanwhile, Windows tears the apartment down under those
    // callbacks and the process crashes. Holding the apartment for the whole run prevents it.
    static MTA: OnceLock<()> = OnceLock::new();
    MTA.get_or_init(|| {
        // SAFETY: plain COM call; the cookie is never released, so the apartment stays.
        if let Err(err) = unsafe { CoIncrementMTAUsage() } {
            tracing::warn!(error = %err, "cannot keep the COM apartment alive");
        }
    });
    // SAFETY: plain COM init for the current thread. It is never undone: capture threads live as
    // long as the engine, and an extra init on an initialized thread only returns S_FALSE.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
}

impl Gpu {
    /// Creates the device on the default adapter (the one Windows uses for the desktop).
    pub fn new() -> Result<Self, CaptureError> {
        let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
        // Some drivers refuse the video flag; the encoder then falls back to the CPU path.
        let (device, context) = match create(flags) {
            Ok(pair) => pair,
            Err(err) => {
                tracing::warn!(error = %err, "D3D11 video support is not available");
                create(D3D11_CREATE_DEVICE_BGRA_SUPPORT)?
            }
        };
        let multithread: ID3D11Multithread = device.cast()?;
        // SAFETY: a plain flag on a valid device; it makes the immediate context lock itself.
        let _ = unsafe { multithread.SetMultithreadProtected(true) };

        let dxgi: IDXGIDevice = device.cast()?;
        // SAFETY: `dxgi` is a valid DXGI device of the device created above.
        let winrt = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }?.cast()?;
        // SAFETY: plain getters on a valid device and its adapter.
        let vendor = unsafe { dxgi.GetAdapter().and_then(|adapter| adapter.GetDesc()) }
            .map(|desc| desc.VendorId)
            .unwrap_or(0);
        Ok(Self {
            device,
            context,
            winrt,
            vendor,
        })
    }

    /// PCI vendor id of the adapter (see [`vendor`]); 0 if Windows did not say.
    pub fn vendor(&self) -> u32 {
        self.vendor
    }
}

fn create(
    flags: D3D11_CREATE_DEVICE_FLAG,
) -> Result<(ID3D11Device, ID3D11DeviceContext), CaptureError> {
    let mut device = None;
    let mut context = None;
    // SAFETY: all out-pointers are valid locals; no adapter means the default one.
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            flags,
            Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0]),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
    }?;
    match (device, context) {
        (Some(device), Some(context)) => Ok((device, context)),
        _ => Err(CaptureError::Unsupported),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_a_device() {
        init_thread();
        assert!(Gpu::new().is_ok());
    }
}
