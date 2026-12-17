//! What can be captured: monitors and top-level windows.

use std::path::Path;

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT, TRUE};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFO,
    MONITORINFOEXW, MonitorFromWindow,
};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GW_OWNER, GWL_EXSTYLE, GetClassNameW, GetForegroundWindow, GetWindow,
    GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
    GetWindowThreadProcessId, IsWindowVisible, MONITORINFOF_PRIMARY, WS_EX_TOOLWINDOW,
};
use windows_core::BOOL;
use windows_core::PWSTR;

use crate::icon::{Icon, window_icon};

/// What to capture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A monitor by its device name (`\\.\DISPLAY1`); `None` is the primary monitor.
    Monitor(Option<String>),
    /// A top-level window handle.
    Window(isize),
}

/// A monitor as the settings list shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorInfo {
    /// Device name, stable while the monitor stays plugged into the same port.
    pub id: String,
    pub width: u32,
    pub height: u32,
    pub primary: bool,
}

/// A window that can be captured.
#[derive(Debug, Clone)]
pub struct WindowInfo {
    pub hwnd: isize,
    pub title: String,
    /// Executable file name, e.g. `game.exe`.
    pub exe: String,
    pub icon: Option<Icon>,
}

/// All monitors, primary first.
pub fn monitors() -> Vec<MonitorInfo> {
    let mut list: Vec<MonitorInfo> = monitor_handles()
        .into_iter()
        .filter_map(|handle| monitor_info(handle).map(|(info, _)| info))
        .collect();
    list.sort_by_key(|m| !m.primary);
    list
}

/// Size of a monitor by device name (`None`: the primary one), or `None` when it is not
/// plugged in.
pub fn monitor_size(id: Option<&str>) -> Option<(u32, u32)> {
    monitor_handle(id)
        .and_then(monitor_info)
        .map(|(info, _)| (info.width, info.height))
}

/// The monitor handle for a device name; `None` asks for the primary monitor.
pub(crate) fn monitor_handle(id: Option<&str>) -> Option<HMONITOR> {
    let handles = monitor_handles();
    handles.into_iter().find(|&handle| {
        monitor_info(handle).is_some_and(|(info, _)| match id {
            Some(id) => info.id == id,
            None => info.primary,
        })
    })
}

fn monitor_handles() -> Vec<HMONITOR> {
    unsafe extern "system" fn collect(
        handle: HMONITOR,
        _dc: HDC,
        _rect: *mut RECT,
        data: LPARAM,
    ) -> BOOL {
        // SAFETY: `data` is the `&mut Vec` passed to EnumDisplayMonitors below, alive for the call.
        let list = unsafe { &mut *(data.0 as *mut Vec<HMONITOR>) };
        list.push(handle);
        TRUE
    }
    let mut list: Vec<HMONITOR> = Vec::new();
    // SAFETY: the callback only touches `list`, which outlives this synchronous call.
    let _ = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM(&mut list as *mut Vec<HMONITOR> as isize),
        )
    };
    list
}

fn monitor_info(handle: HMONITOR) -> Option<(MonitorInfo, RECT)> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: `info` is a MONITORINFOEXW with its size set, as the API requires.
    let ok = unsafe { GetMonitorInfoW(handle, &mut info.monitorInfo as *mut MONITORINFO) };
    if !ok.as_bool() {
        return None;
    }
    let rect = info.monitorInfo.rcMonitor;
    let id = String::from_utf16_lossy(&info.szDevice)
        .trim_end_matches('\0')
        .to_owned();
    Some((
        MonitorInfo {
            id,
            width: (rect.right - rect.left).unsigned_abs(),
            height: (rect.bottom - rect.top).unsigned_abs(),
            primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
        },
        rect,
    ))
}

/// Visible top-level windows of other programs, in Z order (topmost first), with icons.
pub fn windows() -> Vec<WindowInfo> {
    top_level_windows()
        .into_iter()
        .filter(|&hwnd| is_capturable(hwnd))
        .filter_map(|hwnd| {
            let title = window_title(hwnd)?;
            Some(WindowInfo {
                hwnd: hwnd.0 as isize,
                title,
                exe: window_exe(hwnd).unwrap_or_default(),
                icon: window_icon(hwnd),
            })
        })
        .collect()
}

/// The window of `exe` whose title matches, or else the first window of `exe`.
pub fn find_window(exe: &str, title: &str) -> Option<isize> {
    let candidates: Vec<(HWND, String)> = top_level_windows()
        .into_iter()
        .filter(|&hwnd| is_capturable(hwnd))
        .filter(|&hwnd| window_exe(hwnd).is_some_and(|e| e.eq_ignore_ascii_case(exe)))
        .filter_map(|hwnd| window_title(hwnd).map(|t| (hwnd, t)))
        .collect();
    candidates
        .iter()
        .find(|(_, t)| t == title)
        .or_else(|| candidates.first())
        .map(|(hwnd, _)| hwnd.0 as isize)
}

/// The foreground window when it covers its whole monitor (a fullscreen or borderless game).
pub fn active_game() -> Option<isize> {
    // SAFETY: plain query without arguments.
    let hwnd = unsafe { GetForegroundWindow() };
    game_window(hwnd.0 as isize)
}

/// `hwnd` itself, if it still is a game window: open, capturable and covering its monitor.
/// Checks a game remembered earlier (before the overlay panel took focus).
pub fn game_window(hwnd: isize) -> Option<isize> {
    let hwnd = HWND(hwnd as *mut _);
    if hwnd.is_invalid() || !is_capturable(hwnd) {
        return None;
    }
    let mut rect = RECT::default();
    // SAFETY: `hwnd` came from the system just now; `rect` is a valid out-pointer.
    unsafe { GetWindowRect(hwnd, &mut rect) }.ok()?;
    // SAFETY: any window handle is accepted; the nearest monitor is always returned.
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
    let (_, screen) = monitor_info(monitor)?;
    covers(&rect, &screen).then_some(hwnd.0 as isize)
}

/// Device name of the monitor a window is on (the nearest one when it is off screen).
pub fn window_monitor(hwnd: isize) -> Option<String> {
    // SAFETY: any window handle is accepted; the nearest monitor is always returned.
    let monitor = unsafe { MonitorFromWindow(HWND(hwnd as *mut _), MONITOR_DEFAULTTONEAREST) };
    monitor_info(monitor).map(|(info, _)| info.id)
}

/// Whether `window` covers all of `screen`.
fn covers(window: &RECT, screen: &RECT) -> bool {
    window.left <= screen.left
        && window.top <= screen.top
        && window.right >= screen.right
        && window.bottom >= screen.bottom
}

fn top_level_windows() -> Vec<HWND> {
    unsafe extern "system" fn collect(hwnd: HWND, data: LPARAM) -> BOOL {
        // SAFETY: `data` is the `&mut Vec` passed to EnumWindows below, alive for the call.
        let list = unsafe { &mut *(data.0 as *mut Vec<HWND>) };
        list.push(hwnd);
        TRUE
    }
    let mut list: Vec<HWND> = Vec::new();
    // SAFETY: the callback only touches `list`, which outlives this synchronous call.
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&mut list as *mut Vec<HWND> as isize)) };
    list
}

/// A visible, uncloaked, unowned app window of another process with a title.
fn is_capturable(hwnd: HWND) -> bool {
    // SAFETY: these calls only read window state; a stale handle just makes them fail.
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return false;
        }
        if GetWindow(hwnd, GW_OWNER).is_ok_and(|owner| !owner.is_invalid()) {
            return false;
        }
        if GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0 {
            return false;
        }
        let mut cloaked = 0u32;
        let cloaked_ok = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            &mut cloaked as *mut u32 as *mut _,
            size_of::<u32>() as u32,
        );
        if cloaked_ok.is_ok() && cloaked != 0 {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == GetCurrentProcessId() {
            return false;
        }
        if GetWindowTextLengthW(hwnd) == 0 {
            return false;
        }
    }
    !matches!(
        class_name(hwnd).as_deref(),
        Some("Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd")
    )
}

fn window_title(hwnd: HWND) -> Option<String> {
    let mut buf = [0u16; 512];
    // SAFETY: the buffer is valid for its full length.
    let len = unsafe { GetWindowTextW(hwnd, &mut buf) };
    let title = String::from_utf16_lossy(&buf[..usize::try_from(len).ok()?]);
    (!title.trim().is_empty()).then_some(title)
}

fn class_name(hwnd: HWND) -> Option<String> {
    let mut buf = [0u16; 256];
    // SAFETY: the buffer is valid for its full length.
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    Some(String::from_utf16_lossy(&buf[..usize::try_from(len).ok()?]))
}

fn window_exe(hwnd: HWND) -> Option<String> {
    let mut pid = 0u32;
    // SAFETY: reads the owning process id into a valid local.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    // SAFETY: limited query access; the handle is closed below.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    // SAFETY: `buf` and `len` describe a valid buffer; `process` is open.
    let result = unsafe {
        QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    };
    // SAFETY: the handle was opened above and is not used after this.
    let _ = unsafe { CloseHandle(process) };
    result.ok()?;
    let path = String::from_utf16_lossy(&buf[..len as usize]);
    Path::new(&path)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn has_one_primary_monitor_first() {
        let list = monitors();
        assert!(!list.is_empty());
        assert!(list[0].primary);
        assert_eq!(list.iter().filter(|m| m.primary).count(), 1);
        assert!(list[0].width > 0 && list[0].height > 0);
        assert!(monitor_handle(None).is_some());
        assert!(monitor_handle(Some(&list[0].id)).is_some());
        assert!(monitor_handle(Some("no such monitor")).is_none());
    }

    #[test]
    fn windows_have_titles() {
        assert!(windows().iter().all(|w| !w.title.trim().is_empty()));
    }

    #[test]
    fn covers_needs_the_whole_screen() {
        let screen = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        assert!(covers(&screen, &screen));
        let bigger = RECT {
            left: -8,
            top: -8,
            right: 1928,
            bottom: 1088,
        };
        assert!(covers(&bigger, &screen));
        let smaller = RECT {
            right: 1900,
            ..screen
        };
        assert!(!covers(&smaller, &screen));
    }
}
