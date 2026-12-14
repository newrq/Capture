//! Window plumbing for the in-game overlay: where to put it, how it stacks, who keeps focus,
//! and keeping it out of screen captures.

use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, GWL_EXSTYLE, GetForegroundWindow, GetWindowLongPtrW,
    GetWindowThreadProcessId, HWND_TOPMOST, IsWindow, SW_SHOW, SW_SHOWNOACTIVATE, SWP_FRAMECHANGED,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetForegroundWindow,
    SetWindowDisplayAffinity, SetWindowLongPtrW, SetWindowPos, ShowWindow, WDA_EXCLUDEFROMCAPTURE,
    WDA_NONE, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
};

/// The usable part of a monitor (without the taskbar), in physical pixels, and its scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WorkArea {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    /// 1.0 at 96 DPI, 1.5 at 144 DPI.
    pub scale: f32,
}

impl WorkArea {
    /// The height in logical pixels, as the overlay layout counts it.
    pub fn logical_height(&self) -> f32 {
        self.height as f32 / self.scale
    }
}

/// Where the top-left corner of a window `logical_width` wide goes so that it sits in the
/// top-right corner of `area`, `margin` away from both edges. Physical pixels.
/// A window wider than the area is pinned to its left edge, so its controls stay on screen.
pub fn place_top_right(area: &WorkArea, logical_width: f32, margin: f32) -> (i32, i32) {
    let width = (logical_width * area.scale).round() as i32;
    let margin = (margin * area.scale).round() as i32;
    let right = area.x.saturating_add_unsigned(area.width);
    let x = (right - width - margin).max(area.x);
    (x, area.y + margin)
}

/// The work area of the monitor that holds the foreground window (the game, as a rule).
/// Falls back to the primary monitor when nothing is in front.
pub fn foreground_work_area() -> Option<WorkArea> {
    // SAFETY: plain query without arguments.
    let front = unsafe { GetForegroundWindow() };
    // SAFETY: a null or stale handle is allowed; the flag then picks the primary monitor.
    let monitor = unsafe { MonitorFromWindow(front, MONITOR_DEFAULTTOPRIMARY) };
    if monitor.is_invalid() {
        return None;
    }
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: `info` is a MONITORINFO with cbSize set and lives for the call.
    if !unsafe { GetMonitorInfoW(monitor, &mut info) }.as_bool() {
        return None;
    }
    let (mut dpi_x, mut dpi_y) = (96, 96);
    // SAFETY: both out-pointers point to locals that outlive the call.
    if let Err(err) =
        unsafe { GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) }
    {
        tracing::debug!(error = %err, "monitor DPI unknown, assuming 100%");
        dpi_x = 96;
    }
    let RECT {
        left,
        top,
        right,
        bottom,
    } = info.rcWork;
    Some(WorkArea {
        x: left,
        y: top,
        width: right.saturating_sub(left).max(0) as u32,
        height: bottom.saturating_sub(top).max(0) as u32,
        scale: dpi_x as f32 / 96.0,
    })
}

/// Which overlay window is being set up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayKind {
    /// Takes clicks and keys while it is open.
    Panel,
    /// Never takes focus; clicks go through to the game below.
    Hud,
}

/// Turns a fresh window into an overlay window: kept above other windows, absent from the
/// taskbar and Alt+Tab, and (when Windows allows it) left out of screen captures.
/// Returns whether captures leave the window out. Call it before the window is first shown.
pub fn style_overlay(hwnd: isize, kind: OverlayKind) -> std::io::Result<bool> {
    let hwnd = handle(hwnd);
    let mut add = WS_EX_TOOLWINDOW.0;
    if kind == OverlayKind::Hud {
        add |= WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0 | WS_EX_LAYERED.0;
    }
    // SAFETY: reading and writing the extended style of a window this process created.
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | add as isize);
    }
    // SAFETY: only z-order and frame flags change; position and size stay.
    unsafe {
        SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        )
    }
    .map_err(std::io::Error::other)?;
    // SAFETY: a top-level window of this process; WDA_EXCLUDEFROMCAPTURE needs Windows 10 2004.
    let hidden = match unsafe { SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) } {
        Ok(()) => true,
        Err(err) => {
            tracing::warn!(error = %err, ?kind, "cannot keep the overlay out of captures");
            false
        }
    };
    Ok(hidden)
}

/// Lets screen captures see the window again (debug builds use it to screenshot the overlay).
pub fn show_in_captures(hwnd: isize) {
    // SAFETY: a top-level window of this process.
    if let Err(err) = unsafe { SetWindowDisplayAffinity(handle(hwnd), WDA_NONE) } {
        tracing::debug!(error = %err, "cannot reset the capture affinity");
    }
}

/// Moves a window to a physical position without changing its size, focus or stacking.
pub fn move_to(hwnd: isize, x: i32, y: i32) {
    // SAFETY: only the position changes.
    let moved = unsafe {
        SetWindowPos(
            handle(hwnd),
            None,
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        )
    };
    if let Err(err) = moved {
        tracing::debug!(error = %err, "cannot move the overlay window");
    }
}

/// Shows a window without taking focus from the window in front.
pub fn show_without_focus(hwnd: isize) {
    // SAFETY: shows a window of this process; the return value is the previous visibility.
    let _ = unsafe { ShowWindow(handle(hwnd), SW_SHOWNOACTIVATE) };
}

/// Shows a window and brings it to the front with keyboard focus.
pub fn show_with_focus(hwnd: isize) -> bool {
    let hwnd = handle(hwnd);
    // Windows refuses focus to a background process even right after its hotkey. Sharing the
    // input state with the window in front for the moment of the switch is the documented way
    // around that; it is undone at once.
    // SAFETY: only reads thread ids of the foreground window.
    let (front, mine) = unsafe {
        let front = GetForegroundWindow();
        (GetWindowThreadProcessId(front, None), GetCurrentThreadId())
    };
    let attach = front != 0 && front != mine;
    // SAFETY: attaches and detaches our thread and the foreground thread; shows and activates
    // a window of this process. Failures leave the window shown without focus.
    unsafe {
        if attach {
            let _ = AttachThreadInput(mine, front, true);
        }
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = BringWindowToTop(hwnd);
        let focused = SetForegroundWindow(hwnd).as_bool();
        if attach {
            let _ = AttachThreadInput(mine, front, false);
        }
        focused
    }
}

/// The window in front right now, if any.
pub fn foreground_window() -> Option<isize> {
    // SAFETY: plain query without arguments.
    let front = unsafe { GetForegroundWindow() };
    (!front.is_invalid()).then_some(front.0 as isize)
}

/// Gives focus back to `hwnd` (the game) if that window still exists.
pub fn bring_back(hwnd: isize) {
    let hwnd = handle(hwnd);
    // SAFETY: IsWindow accepts any value; SetForegroundWindow only runs on a live window.
    unsafe {
        if IsWindow(Some(hwnd)).as_bool() {
            let _ = SetForegroundWindow(hwnd);
        }
    }
}

fn handle(hwnd: isize) -> HWND {
    HWND(hwnd as *mut _)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn place_top_right_scales_once() {
        let a = WorkArea {
            x: -2560,
            y: 0,
            width: 2560,
            height: 1400,
            scale: 1.5,
        };
        assert_eq!(place_top_right(&a, 380., 24.), (-606, 36));
        assert_eq!(
            place_top_right(
                &WorkArea {
                    x: 0,
                    width: 1920,
                    scale: 1.,
                    ..a
                },
                340.,
                24.
            ),
            (1556, 24)
        );
    }

    #[test]
    fn small_work_area_keeps_controls_reachable() {
        let a = WorkArea {
            x: 0,
            y: 0,
            width: 350,
            height: 560,
            scale: 1.,
        };
        assert_eq!(place_top_right(&a, 380., 24.).0, 0);
    }

    #[test]
    fn work_area_below_the_taskbar_is_respected() {
        let a = WorkArea {
            x: 0,
            y: 48,
            width: 1920,
            height: 1032,
            scale: 1.25,
        };
        assert_eq!(place_top_right(&a, 380., 24.), (1920 - 475 - 30, 48 + 30));
        assert!((a.logical_height() - 825.6).abs() < 0.01);
    }

    #[test]
    fn foreground_work_area_is_sane() {
        if let Some(a) = foreground_work_area() {
            assert!(a.width > 0 && a.height > 0 && a.scale >= 1.0);
        }
    }
}
