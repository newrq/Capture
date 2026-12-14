//! COM setup for the threads that talk to WASAPI.

use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};

use crate::AudioError;

/// Keeps COM initialized on this thread while alive.
pub struct Com {
    owned: bool,
}

impl Com {
    pub fn init() -> Self {
        // SAFETY: plain COM init for the current thread; balanced by `Drop` when it succeeded.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        // A thread already set up for a different apartment can still make these calls.
        Self { owned: hr.is_ok() }
    }

    pub fn enumerator(&self) -> Result<IMMDeviceEnumerator, AudioError> {
        // SAFETY: COM is initialized on this thread (`self` is alive); the CLSID is a constant.
        let enumerator = unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }?;
        Ok(enumerator)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.owned {
            // SAFETY: matches the successful `CoInitializeEx` in `init` on the same thread.
            unsafe { CoUninitialize() };
        }
    }
}
