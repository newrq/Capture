//! Free space and drive type (HDD or SSD) for a folder.

use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDiskFreeSpaceExW,
    GetVolumeNameForVolumeMountPointW, GetVolumePathNameW, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    DEVICE_SEEK_PENALTY_DESCRIPTOR, IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery,
    STORAGE_PROPERTY_QUERY, StorageDeviceSeekPenaltyProperty,
};
use windows::core::PCWSTR;

/// What the drive under a folder looks like.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskInfo {
    /// Bytes this user may still write.
    pub free: u64,
    /// A spinning drive (seeks are slow).
    pub hdd: bool,
}

/// Disk facts for `path`, or for its nearest existing parent folder.
/// Slow on a sleeping HDD: call it off the UI thread.
pub fn disk_info(path: &Path) -> Option<DiskInfo> {
    let at = existing_ancestor(path)?;
    let free = match free_space(&at) {
        Ok(free) => free,
        Err(err) => {
            tracing::debug!(error = %err, path = %at.display(), "cannot read free space");
            return None;
        }
    };
    let hdd = is_rotational(&at).unwrap_or(false);
    Some(DiskInfo { free, hdd })
}

fn existing_ancestor(path: &Path) -> Option<PathBuf> {
    path.ancestors().find(|p| p.is_dir()).map(Path::to_path_buf)
}

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain([0]).collect()
}

/// Bytes available to this user on the drive that holds `path`.
pub fn free_space(path: &Path) -> io::Result<u64> {
    let name = wide(path);
    let mut free = 0u64;
    // SAFETY: `name` is NUL-terminated and outlives the call; `free` is a valid out pointer.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(name.as_ptr()), Some(&mut free), None, None) }
        .map_err(io::Error::other)?;
    Ok(free)
}

/// `Some(true)` for a spinning drive, `None` when Windows cannot tell (network, RAID).
pub fn is_rotational(path: &Path) -> Option<bool> {
    let volume = volume_device(path)?;
    let name: Vec<u16> = volume.encode_utf16().chain([0]).collect();
    // SAFETY: `name` is NUL-terminated; zero access rights only query the device, no admin needed.
    let handle = unsafe {
        CreateFileW(
            PCWSTR(name.as_ptr()),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )
    }
    .ok()?;
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceSeekPenaltyProperty,
        QueryType: PropertyStandardQuery,
        AdditionalParameters: [0],
    };
    let mut answer = DEVICE_SEEK_PENALTY_DESCRIPTOR::default();
    let mut returned = 0u32;
    // SAFETY: valid handle; in/out buffers are local structs with their exact sizes.
    let result = unsafe {
        DeviceIoControl(
            handle,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some((&raw const query).cast()),
            size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            Some((&raw mut answer).cast()),
            size_of::<DEVICE_SEEK_PENALTY_DESCRIPTOR>() as u32,
            Some(&mut returned),
            None,
        )
    };
    // SAFETY: the handle came from `CreateFileW` above and is closed once.
    if let Err(err) = unsafe { CloseHandle(handle) } {
        tracing::debug!(error = %err, "cannot close volume handle");
    }
    result.ok()?;
    Some(answer.IncursSeekPenalty)
}

/// `\\?\Volume{…}` for the volume that holds `path`, without the trailing backslash.
fn volume_device(path: &Path) -> Option<String> {
    let name = wide(path);
    let mut mount = [0u16; 260];
    // SAFETY: `name` is NUL-terminated; `mount` is a writable buffer of the given length.
    unsafe { GetVolumePathNameW(PCWSTR(name.as_ptr()), &mut mount) }.ok()?;
    let mut volume = [0u16; 64];
    // SAFETY: `mount` now holds a NUL-terminated mount point; `volume` is writable.
    unsafe { GetVolumeNameForVolumeMountPointW(PCWSTR(mount.as_ptr()), &mut volume) }.ok()?;
    let end = volume.iter().position(|&c| c == 0)?;
    let text = String::from_utf16(&volume[..end]).ok()?;
    Some(text.trim_end_matches('\\').to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn temp_dir_has_free_space() {
        let dir = tempfile::tempdir().unwrap();
        assert!(free_space(dir.path()).unwrap() > 0);
    }

    #[test]
    fn missing_folder_uses_its_parent() {
        let dir = tempfile::tempdir().unwrap();
        let info = disk_info(&dir.path().join("not yet").join("created")).unwrap();
        assert!(info.free > 0);
    }

    #[test]
    fn system_drive_type_is_known() {
        let dir = tempfile::tempdir().unwrap();
        assert!(is_rotational(dir.path()).is_some());
    }
}
