//! Background thread that reports device lists when endpoints change.

use std::sync::mpsc::{self, Sender};
use std::thread;
use std::time::Duration;

use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    DEVICE_STATE, EDataFlow, ERole, IMMNotificationClient, IMMNotificationClient_Impl,
};
use windows_core::{PCWSTR, implement};

use crate::com::Com;
use crate::devices::list_with;
use crate::{AudioError, Devices};

/// Several notifications arrive for one plug-in; wait this long before reading the list.
const SETTLE: Duration = Duration::from_millis(300);

/// Starts a thread that calls `sink` with the device list now and after every change.
/// The thread stops after `sink` returns `false` (checked on the next change).
pub fn watch(sink: impl FnMut(Devices) -> bool + Send + 'static) -> Result<(), AudioError> {
    thread::Builder::new()
        .name("audio-devices".into())
        .spawn(move || {
            if let Err(err) = run(sink) {
                tracing::error!(error = %err, "audio device watcher stopped");
            }
        })?;
    Ok(())
}

fn run(mut sink: impl FnMut(Devices) -> bool) -> Result<(), AudioError> {
    let com = Com::init();
    let enumerator = com.enumerator()?;
    let (tx, rx) = mpsc::channel();
    let client: IMMNotificationClient = Notifier { tx }.into();
    // SAFETY: valid enumerator and client; unregistered below before both are dropped.
    unsafe { enumerator.RegisterEndpointNotificationCallback(&client) }?;

    let mut last = list_with(&enumerator)?;
    let mut alive = sink(last.clone());
    while alive && rx.recv().is_ok() {
        thread::sleep(SETTLE);
        while rx.try_recv().is_ok() {}
        match list_with(&enumerator) {
            Ok(now) if now != last => {
                last = now;
                alive = sink(last.clone());
            }
            Ok(_) => {}
            Err(err) => tracing::warn!(error = %err, "cannot read audio devices"),
        }
    }
    // SAFETY: the same client that was registered above.
    unsafe { enumerator.UnregisterEndpointNotificationCallback(&client) }?;
    Ok(())
}

/// Receives endpoint notifications on a Windows thread and only pokes our thread:
/// the callbacks must not call back into the enumerator.
#[implement(IMMNotificationClient)]
struct Notifier {
    tx: Sender<()>,
}

impl Notifier {
    fn poke(&self) -> windows_core::Result<()> {
        // The watcher may be gone; there is nothing to do then.
        let _ = self.tx.send(());
        Ok(())
    }
}

impl IMMNotificationClient_Impl for Notifier_Impl {
    fn OnDeviceStateChanged(&self, _: &PCWSTR, _: DEVICE_STATE) -> windows_core::Result<()> {
        self.poke()
    }

    fn OnDeviceAdded(&self, _: &PCWSTR) -> windows_core::Result<()> {
        self.poke()
    }

    fn OnDeviceRemoved(&self, _: &PCWSTR) -> windows_core::Result<()> {
        self.poke()
    }

    fn OnDefaultDeviceChanged(
        &self,
        _: EDataFlow,
        _: ERole,
        _: &PCWSTR,
    ) -> windows_core::Result<()> {
        self.poke()
    }

    fn OnPropertyValueChanged(&self, _: &PCWSTR, key: &PROPERTYKEY) -> windows_core::Result<()> {
        // Volume and format changes also land here; only a rename changes the list.
        if *key == PKEY_Device_FriendlyName {
            self.poke()
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watch_sends_the_first_list() {
        let (tx, rx) = mpsc::channel();
        watch(move |devices| {
            let _ = tx.send(devices);
            false
        })
        .unwrap();
        let first = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(first, crate::list().unwrap());
    }
}
