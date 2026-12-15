//! Starting with Windows: a value under `HKCU\…\CurrentVersion\Run`.

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
    REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegQueryValueExW,
    RegSetValueExW,
};
use windows_core::PCWSTR;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// The command Windows runs at sign-in for `name`, if any.
pub fn autostart_command(name: &str) -> std::io::Result<Option<String>> {
    read_value(RUN, name)
}

/// Adds (`Some(command)`) or removes (`None`) the sign-in command for `name`.
pub fn set_autostart(name: &str, command: Option<&str>) -> std::io::Result<()> {
    match command {
        Some(command) => write_value(RUN, name, command),
        None => delete_value(RUN, name),
    }
}

/// The autostart command line for `exe`: quoted path plus arguments.
pub fn autostart_line(exe: &std::path::Path, args: &str) -> String {
    let path = format!("\"{}\"", exe.display());
    if args.is_empty() {
        path
    } else {
        format!("{path} {args}")
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn check(code: WIN32_ERROR) -> std::io::Result<()> {
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(std::io::Error::from_raw_os_error(code.0 as i32))
    }
}

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: an open key from RegCreateKeyExW, closed once.
        let _ = unsafe { RegCloseKey(self.0) };
    }
}

fn open(subkey: &str) -> std::io::Result<Key> {
    let subkey = wide(subkey);
    let mut key = HKEY::default();
    // SAFETY: NUL-terminated name and a valid out-pointer.
    check(unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_QUERY_VALUE | KEY_SET_VALUE,
            None,
            &mut key,
            None,
        )
    })?;
    Ok(Key(key))
}

fn read_value(subkey: &str, name: &str) -> std::io::Result<Option<String>> {
    let key = open(subkey)?;
    let name = wide(name);
    let mut kind = REG_VALUE_TYPE::default();
    let mut bytes = 0u32;
    // SAFETY: size query with valid out-pointers.
    let code = unsafe {
        RegQueryValueExW(
            key.0,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut kind),
            None,
            Some(&mut bytes),
        )
    };
    if code == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    check(code)?;
    if kind != REG_SZ {
        return Ok(None);
    }
    let mut buffer = vec![0u16; (bytes as usize).div_ceil(2)];
    // SAFETY: the buffer holds `bytes` bytes.
    check(unsafe {
        RegQueryValueExW(
            key.0,
            PCWSTR(name.as_ptr()),
            None,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    })?;
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    Ok(Some(String::from_utf16_lossy(&buffer[..end])))
}

fn write_value(subkey: &str, name: &str, value: &str) -> std::io::Result<()> {
    let key = open(subkey)?;
    let name = wide(name);
    let data: Vec<u8> = wide(value).iter().flat_map(|c| c.to_le_bytes()).collect();
    // SAFETY: a REG_SZ value with its terminating NUL.
    check(unsafe { RegSetValueExW(key.0, PCWSTR(name.as_ptr()), None, REG_SZ, Some(&data)) })
}

fn delete_value(subkey: &str, name: &str) -> std::io::Result<()> {
    let key = open(subkey)?;
    let name = wide(name);
    // SAFETY: NUL-terminated name.
    let code = unsafe { RegDeleteValueW(key.0, PCWSTR(name.as_ptr())) };
    if code == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    check(code)
}

/// Removes a key this module created (tests).
#[cfg(test)]
fn delete_key(subkey: &str) {
    let subkey = wide(subkey);
    // SAFETY: NUL-terminated name.
    let _ = unsafe {
        windows::Win32::System::Registry::RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()))
    };
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    /// Uses its own key, never the real Run key.
    #[test]
    fn values_round_trip() {
        let subkey = format!(r"Software\KuroclipTests\autostart-{}", std::process::id());
        assert_eq!(read_value(&subkey, "App").unwrap(), None);
        write_value(&subkey, "App", r#""C:\Программы\kuroclip.exe" --minimized"#).unwrap();
        assert_eq!(
            read_value(&subkey, "App").unwrap().as_deref(),
            Some(r#""C:\Программы\kuroclip.exe" --minimized"#)
        );
        delete_value(&subkey, "App").unwrap();
        delete_value(&subkey, "App").unwrap();
        assert_eq!(read_value(&subkey, "App").unwrap(), None);
        delete_key(&subkey);
        delete_key(r"Software\KuroclipTests");
    }

    #[test]
    fn command_line_quotes_the_path() {
        let exe = Path::new(r"C:\Program Files\Kuroclip\kuroclip.exe");
        assert_eq!(
            autostart_line(exe, "--minimized"),
            r#""C:\Program Files\Kuroclip\kuroclip.exe" --minimized"#
        );
        assert_eq!(
            autostart_line(exe, ""),
            r#""C:\Program Files\Kuroclip\kuroclip.exe""#
        );
    }
}
