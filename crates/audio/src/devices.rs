//! Active audio endpoints (microphones and outputs) and the Windows defaults.

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::{
    DEVICE_STATE_ACTIVE, EDataFlow, IMMDevice, IMMDeviceEnumerator, eCapture, eConsole, eRender,
};
use windows::Win32::System::Com::{CoTaskMemFree, STGM_READ};

use crate::AudioError;
use crate::com::Com;
/// One audio endpoint as Windows names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    /// Stable endpoint ID; this is what settings store.
    pub id: String,
    /// Friendly name, like "Microphone (USB Audio)".
    pub name: String,
}

/// Every active endpoint plus the current Windows defaults.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Devices {
    pub inputs: Vec<Device>,
    pub outputs: Vec<Device>,
    pub default_input: Option<String>,
    pub default_output: Option<String>,
}

/// What a saved device ID points to in the current list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selection {
    /// Nothing saved: follow the Windows default device.
    Default,
    /// Index into the list.
    Device(usize),
    /// A device was saved, but it is not connected now.
    Missing,
}

pub fn select(saved: Option<&str>, list: &[Device]) -> Selection {
    match saved {
        None => Selection::Default,
        Some(id) => list
            .iter()
            .position(|d| d.id == id)
            .map_or(Selection::Missing, Selection::Device),
    }
}

/// Reads the active endpoints right now. Call from a background thread: it talks to COM.
pub fn list() -> Result<Devices, AudioError> {
    let com = Com::init();
    list_with(&com.enumerator()?)
}

pub(crate) fn list_with(enumerator: &IMMDeviceEnumerator) -> Result<Devices, AudioError> {
    Ok(Devices {
        inputs: endpoints(enumerator, eCapture)?,
        outputs: endpoints(enumerator, eRender)?,
        default_input: default_id(enumerator, eCapture),
        default_output: default_id(enumerator, eRender),
    })
}

fn endpoints(enumerator: &IMMDeviceEnumerator, flow: EDataFlow) -> Result<Vec<Device>, AudioError> {
    // SAFETY: valid enumerator; the flow and state mask are plain constants.
    let collection = unsafe { enumerator.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) }?;
    // SAFETY: valid collection returned above.
    let count = unsafe { collection.GetCount() }?;
    let mut out = Vec::with_capacity(count as usize);
    for i in 0..count {
        // SAFETY: `i` is below the count the collection reported.
        let device = unsafe { collection.Item(i) }?;
        let id = device_id(&device)?;
        let name = device_name(&device).unwrap_or_else(|err| {
            tracing::debug!(error = %err, "audio device has no friendly name");
            id.clone()
        });
        out.push(Device { id, name });
    }
    Ok(out)
}

fn default_id(enumerator: &IMMDeviceEnumerator, flow: EDataFlow) -> Option<String> {
    // SAFETY: valid enumerator; fails cleanly when there is no device of this kind.
    let device = unsafe { enumerator.GetDefaultAudioEndpoint(flow, eConsole) }.ok()?;
    device_id(&device).ok()
}

fn device_id(device: &IMMDevice) -> Result<String, AudioError> {
    // SAFETY: valid device; the returned string is ours to free with `CoTaskMemFree`.
    let raw = unsafe { device.GetId() }?;
    // SAFETY: `raw` is a valid NUL-terminated string from COM until we free it below.
    let id = String::from_utf16_lossy(unsafe { raw.as_wide() });
    // SAFETY: frees the string allocated by `GetId`, once.
    unsafe { CoTaskMemFree(Some(raw.0 as *const _)) };
    Ok(id)
}

fn device_name(device: &IMMDevice) -> Result<String, AudioError> {
    // SAFETY: valid device; read-only access to its property store.
    let store = unsafe { device.OpenPropertyStore(STGM_READ) }?;
    // SAFETY: valid store and a constant property key; PROPVARIANT frees itself on drop.
    let value = unsafe { store.GetValue(&PKEY_Device_FriendlyName) }?;
    Ok(value.to_string())
}
#[cfg(test)]
mod tests {
    use super::*;

    fn device(id: &str) -> Device {
        Device {
            id: id.into(),
            name: format!("Device {id}"),
        }
    }

    #[test]
    fn select_none_is_default() {
        assert_eq!(select(None, &[device("a")]), Selection::Default);
    }

    #[test]
    fn select_known_id() {
        let list = [device("a"), device("b")];
        assert_eq!(select(Some("b"), &list), Selection::Device(1));
    }

    #[test]
    fn select_unknown_id_is_missing() {
        assert_eq!(select(Some("gone"), &[device("a")]), Selection::Missing);
    }

    #[test]
    fn list_succeeds() {
        let devices = list().unwrap();
        for group in [&devices.inputs, &devices.outputs] {
            let mut ids: Vec<_> = group.iter().map(|d| d.id.as_str()).collect();
            ids.sort_unstable();
            ids.dedup();
            assert_eq!(ids.len(), group.len(), "endpoint ids are unique");
            assert!(group.iter().all(|d| !d.name.is_empty()));
        }
        if let Some(id) = &devices.default_input {
            assert!(devices.inputs.iter().any(|d| &d.id == id));
        }
        if let Some(id) = &devices.default_output {
            assert!(devices.outputs.iter().any(|d| &d.id == id));
        }
    }
}
