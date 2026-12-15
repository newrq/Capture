//! One running copy of the app: a named mutex held for the life of the process.

use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;
use windows_core::PCWSTR;

/// Holds the instance mutex; another launch with the same key sees it until this is dropped.
pub struct InstanceGuard(HANDLE);

// SAFETY: a mutex handle may be held and closed from any thread.
unsafe impl Send for InstanceGuard {}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        // SAFETY: the handle came from CreateMutexW and is closed once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Claims the instance `key` for this process. `None` when another process holds it.
/// If Windows cannot create the mutex at all, the app runs anyway (`Some` without a lock).
pub fn claim_instance(key: &str) -> Option<Option<InstanceGuard>> {
    let name: Vec<u16> = format!("Local\\{key}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: a NUL-terminated name; the last error is read right after the call.
    let (handle, existed) = unsafe {
        let handle = CreateMutexW(None, false, PCWSTR(name.as_ptr()));
        (handle, GetLastError() == ERROR_ALREADY_EXISTS)
    };
    match handle {
        Ok(handle) if existed => {
            // SAFETY: our own handle to the other process's mutex, not needed.
            let _ = unsafe { CloseHandle(handle) };
            None
        }
        Ok(handle) => Some(Some(InstanceGuard(handle))),
        Err(err) => {
            tracing::warn!(error = %err, "cannot check for another running copy");
            Some(None)
        }
    }
}

/// The key for an app whose data lives in `data_dir`: copies with other data folders
/// (manual tests with `--data-dir`) run side by side.
pub fn instance_key(app: &str, data_dir: &std::path::Path) -> String {
    // FNV-1a over the lowercased path: stable between runs, unlike `DefaultHasher`.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in data_dir.to_string_lossy().to_lowercase().bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{app}.{hash:016x}")
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn the_second_claim_is_refused_until_the_first_ends() {
        let key = format!("Kuroclip.test.instance.{}", std::process::id());
        let first = claim_instance(&key).unwrap().unwrap();
        assert!(claim_instance(&key).is_none());
        drop(first);
        assert!(claim_instance(&key).unwrap().is_some());
    }

    #[test]
    fn keys_follow_the_data_folder() {
        let a = instance_key("Kuroclip", Path::new(r"C:\Data\Kuroclip"));
        assert_eq!(a, instance_key("Kuroclip", Path::new(r"c:\data\kuroclip")));
        assert_ne!(a, instance_key("Kuroclip", Path::new(r"D:\Test")));
        assert!(a.starts_with("Kuroclip."));
    }
}
