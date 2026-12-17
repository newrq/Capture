//! The notification area icon: menu, recording state, Windows notifications.
//!
//! A hidden window on its own thread receives the icon's clicks. Its title is the instance key,
//! so a second launch of the app finds it and asks it to show the window ([`wake_running`]).

use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_NONE, NIIF_NOSOUND, NIM_ADD,
    NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NIN_BALLOONUSERCLICK, NIN_SELECT, NOTIFYICON_VERSION_4,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconFromResourceEx, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
    DestroyIcon, DestroyMenu, DestroyWindow, DispatchMessageW, FindWindowW, GWLP_USERDATA,
    GetCursorPos, GetMessageW, GetWindowLongPtrW, HICON, HMENU, KillTimer, LR_DEFAULTCOLOR,
    MF_SEPARATOR, MF_STRING, MSG, PostMessageW, PostQuitMessage, RegisterClassW,
    RegisterWindowMessageW, SetForegroundWindow, SetMenuDefaultItem, SetTimer, SetWindowLongPtrW,
    TPM_BOTTOMALIGN, TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu,
    TranslateMessage, WINDOW_EX_STYLE, WM_APP, WM_CLOSE, WM_COMMAND, WM_CONTEXTMENU, WM_DESTROY,
    WM_NULL, WM_TIMER, WNDCLASSW, WS_OVERLAPPED,
};
use windows_core::{PCWSTR, w};

const CLASS: PCWSTR = w!("KuroclipAppTrayWindow");
/// The icon's clicks arrive as this message.
const WM_TRAY: u32 = WM_APP + 20;
/// The shared state changed: icon, tooltip or a notification to show.
const WM_REFRESH: u32 = WM_APP + 21;
const ICON_ID: u32 = 1;
/// Enter or Space on the focused icon (`NIN_SELECT | NINF_KEY`).
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;
/// Timer that adds the icon again after the shell refused it.
const RETRY_TIMER: usize = 1;
/// At sign-in the shell may be too busy to take the icon (the call times out), and no
/// "TaskbarCreated" follows when Explorer was already running: the icon is offered again
/// this often until it is there.
const RETRY_MS: u32 = 3000;

/// What the user picked in the tray.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayEvent {
    /// Left click, "Open", a click on a notification, or a second launch of the app.
    Open,
    SaveClip,
    ToggleRecording,
    Screenshot,
    Quit,
}

const MENU: [(usize, TrayEvent); 5] = [
    (1, TrayEvent::Open),
    (2, TrayEvent::SaveClip),
    (3, TrayEvent::ToggleRecording),
    (4, TrayEvent::Screenshot),
    (5, TrayEvent::Quit),
];

/// Menu texts, in the interface language.
#[derive(Debug, Clone)]
pub struct TrayTexts {
    pub tooltip: String,
    pub open: String,
    pub save_clip: String,
    pub record_start: String,
    pub record_stop: String,
    pub screenshot: String,
    pub quit: String,
}

/// Icons as icon-resource images (a 32-bit BMP with its mask, as inside `.ico` files).
pub struct TrayIcons {
    pub idle: Vec<u8>,
    pub recording: Vec<u8>,
    /// Width and height of both images.
    pub size: u32,
}

#[derive(Default)]
struct Shared {
    recording: bool,
    tooltip: Option<String>,
    notice: Option<(String, String)>,
    /// New menu texts after the interface language changed.
    texts: Option<TrayTexts>,
}

/// The tray icon; removed when dropped.
pub struct Tray {
    hwnd: isize,
    shared: Arc<Mutex<Shared>>,
    thread: Option<JoinHandle<()>>,
}

impl Tray {
    /// Adds the icon. `key` names this app instance for [`wake_running`].
    /// `on_event` runs on the tray thread: keep it short.
    pub fn start(
        key: &str,
        texts: TrayTexts,
        icons: TrayIcons,
        on_event: Box<dyn Fn(TrayEvent) + Send>,
    ) -> std::io::Result<Self> {
        let shared: Arc<Mutex<Shared>> = Arc::default();
        let (ready, hwnd) = mpsc::channel();
        let state = Arc::clone(&shared);
        let title: Vec<u16> = wide(key);
        let thread = std::thread::Builder::new()
            .name("tray".into())
            .spawn(move || run(&title, texts, &icons, on_event, state, &ready))?;
        let hwnd = hwnd
            .recv()
            .map_err(|_| std::io::Error::other("the tray thread did not start"))?
            .map_err(std::io::Error::other)?;
        Ok(Self {
            hwnd,
            shared,
            thread: Some(thread),
        })
    }

    /// Switches the icon and the record menu item. `tooltip` replaces the default one
    /// (for example with the recording time); `None` goes back to it.
    pub fn set_state(&self, recording: bool, tooltip: Option<String>) {
        {
            let mut shared = self.lock();
            if shared.recording == recording && shared.tooltip == tooltip {
                return;
            }
            shared.recording = recording;
            shared.tooltip = tooltip;
        }
        self.post(WM_REFRESH);
    }

    /// Replaces the menu texts and the default tooltip, after a language change.
    pub fn set_texts(&self, texts: TrayTexts) {
        self.lock().texts = Some(texts);
        self.post(WM_REFRESH);
    }

    /// Shows a Windows notification from the tray icon (no sound: the app plays its own).
    pub fn notify(&self, title: &str, text: &str) {
        self.lock().notice = Some((title.to_owned(), text.to_owned()));
        self.post(WM_REFRESH);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn post(&self, msg: u32) {
        // SAFETY: the window belongs to our tray thread and lives until `drop` joins it.
        let posted =
            unsafe { PostMessageW(Some(HWND(self.hwnd as *mut _)), msg, WPARAM(0), LPARAM(0)) };
        if let Err(err) = posted {
            tracing::warn!(error = %err, "cannot reach the tray thread");
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.post(WM_CLOSE);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Asks a running instance with `key` to show its window. `false` when there is none.
pub fn wake_running(key: &str) -> bool {
    let title = wide(key);
    // SAFETY: both strings are NUL-terminated and live through the call.
    let Ok(hwnd) = (unsafe { FindWindowW(CLASS, PCWSTR(title.as_ptr())) }) else {
        return false;
    };
    // SAFETY: posting a private message to another process's window; it only reads the id.
    unsafe { PostMessageW(Some(hwnd), WM_TRAY, WPARAM(0), LPARAM(NIN_SELECT as isize)) }.is_ok()
}

/// State of the window procedure, kept behind `GWLP_USERDATA`.
struct Context {
    texts: TrayTexts,
    icons: [HICON; 2],
    shared: Arc<Mutex<Shared>>,
    on_event: Box<dyn Fn(TrayEvent) + Send>,
    /// Explorer restarted: the icon must be added again.
    taskbar_created: u32,
    recording: bool,
    /// The shell has the icon. Until then changes wait and the retry timer runs.
    added: bool,
}

fn run(
    title: &[u16],
    texts: TrayTexts,
    icons: &TrayIcons,
    on_event: Box<dyn Fn(TrayEvent) + Send>,
    shared: Arc<Mutex<Shared>>,
    ready: &mpsc::Sender<Result<isize, String>>,
) {
    let hwnd = match create_window(title) {
        Ok(hwnd) => hwnd,
        Err(err) => {
            let _ = ready.send(Err(err));
            return;
        }
    };
    let icons = [
        load_icon(&icons.idle, icons.size),
        load_icon(&icons.recording, icons.size),
    ];
    let context = Box::new(Context {
        texts,
        icons,
        shared,
        on_event,
        // SAFETY: a constant NUL-terminated string.
        taskbar_created: unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) },
        recording: false,
        added: false,
    });
    let context = Box::into_raw(context);
    // SAFETY: the window is ours; the pointer stays valid until it is taken back below,
    // after the message loop (and so every call of the window procedure) has ended.
    unsafe {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, context as isize);
        add_icon(hwnd, &mut *context);
    }
    let _ = ready.send(Ok(hwnd.0 as isize));

    let mut msg = MSG::default();
    // SAFETY: a standard message loop on the thread that owns the window.
    unsafe {
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        let context = Box::from_raw(context);
        for icon in context.icons {
            if !icon.is_invalid() {
                let _ = DestroyIcon(icon);
            }
        }
    }
}

fn create_window(title: &[u16]) -> Result<HWND, String> {
    // SAFETY: registering a class with a static name and our window procedure; a second
    // registration (another tray in the same process) fails harmlessly.
    unsafe {
        let instance = GetModuleHandleW(None).map_err(|e| e.to_string())?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_proc),
            hInstance: instance.into(),
            lpszClassName: CLASS,
            ..WNDCLASSW::default()
        };
        RegisterClassW(&class);
        // A hidden top-level window (not message-only): it must hear "TaskbarCreated" and be
        // found by `FindWindowW`.
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            PCWSTR(title.as_ptr()),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .map_err(|e| e.to_string())
    }
}

/// An icon from its resource image; the default application icon when that fails.
fn load_icon(image: &[u8], size: u32) -> HICON {
    // SAFETY: `image` is a complete icon resource image (see `TrayIcons`).
    let icon = unsafe {
        CreateIconFromResourceEx(
            image,
            true,
            0x0003_0000,
            size as i32,
            size as i32,
            LR_DEFAULTCOLOR,
        )
    };
    icon.unwrap_or_else(|err| {
        tracing::warn!(error = %err, "the tray icon image was not accepted");
        HICON::default()
    })
}

fn icon_data(hwnd: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: ICON_ID,
        ..NOTIFYICONDATAW::default()
    }
}

/// Copies `text` into a fixed UTF-16 field, cut to fit, NUL-terminated.
fn fill(field: &mut [u16], text: &str) {
    let mut units: Vec<u16> = text.encode_utf16().take(field.len() - 1).collect();
    units.push(0);
    field[..units.len()].copy_from_slice(&units);
}

/// Icon, tooltip and click message as the shared state says.
fn look(hwnd: HWND, context: &mut Context) -> NOTIFYICONDATAW {
    let mut shared = context
        .shared
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(texts) = shared.texts.take() {
        context.texts = texts;
    }
    context.recording = shared.recording;
    let mut data = icon_data(hwnd);
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
    data.uCallbackMessage = WM_TRAY;
    data.hIcon = context.icons[usize::from(shared.recording)];
    let tip = shared.tooltip.as_deref().unwrap_or(&context.texts.tooltip);
    fill(&mut data.szTip, tip);
    data
}

/// # Safety
/// `hwnd` is the tray window and `context` its state.
unsafe fn add_icon(hwnd: HWND, context: &mut Context) {
    let mut data = look(hwnd, context);
    // SAFETY: `data` describes our own window's icon; the timer belongs to our window.
    unsafe {
        // An icon the shell already has (a "TaskbarCreated" that came late) refuses NIM_ADD
        // but takes NIM_MODIFY.
        let added = Shell_NotifyIconW(NIM_ADD, &data).as_bool()
            || Shell_NotifyIconW(NIM_MODIFY, &data).as_bool();
        context.added = added;
        if !added {
            if SetTimer(Some(hwnd), RETRY_TIMER, RETRY_MS, None) == 0 {
                tracing::warn!("the tray icon was not added and cannot be retried");
            } else {
                tracing::info!("the tray icon was not added yet, trying again");
            }
            return;
        }
        let _ = KillTimer(Some(hwnd), RETRY_TIMER);
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        let _ = Shell_NotifyIconW(NIM_SETVERSION, &data);
    }
}

/// # Safety
/// `hwnd` is the tray window and `context` its state.
unsafe fn refresh(hwnd: HWND, context: &mut Context) {
    if !context.added {
        // The retry timer brings the icon, with whatever state is current then.
        return;
    }
    let data = look(hwnd, context);
    // SAFETY: our own icon.
    if !unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) }.as_bool() {
        // The shell lost the icon: offer it again.
        // SAFETY: our window and context.
        unsafe { add_icon(hwnd, context) };
        if !context.added {
            return;
        }
    }
    let notice = context
        .shared
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .notice
        .take();
    if let Some((title, text)) = notice {
        let mut data = icon_data(hwnd);
        data.uFlags = NIF_INFO;
        fill(&mut data.szInfoTitle, &title);
        fill(&mut data.szInfo, &text);
        data.dwInfoFlags = NIIF_NONE | NIIF_NOSOUND;
        // SAFETY: our own icon.
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
        }
    }
}

/// # Safety
/// `hwnd` is the tray window and `context` its state.
unsafe fn show_menu(hwnd: HWND, context: &Context) -> Option<TrayEvent> {
    // SAFETY: a menu we create, show modally and destroy here.
    unsafe {
        let menu: HMENU = CreatePopupMenu().ok()?;
        let texts = &context.texts;
        let record = if context.recording {
            &texts.record_stop
        } else {
            &texts.record_start
        };
        let items = [
            (1, &texts.open),
            (2, &texts.save_clip),
            (3, record),
            (4, &texts.screenshot),
        ];
        for (id, text) in items {
            let text = wide(text);
            let _ = AppendMenuW(menu, MF_STRING, id, PCWSTR(text.as_ptr()));
        }
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let quit = wide(&texts.quit);
        let _ = AppendMenuW(menu, MF_STRING, 5, PCWSTR(quit.as_ptr()));
        let _ = SetMenuDefaultItem(menu, 1, 0);
        let mut at = POINT::default();
        let _ = GetCursorPos(&mut at);
        // Without this the menu does not close when the user clicks elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let picked = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_RETURNCMD | TPM_NONOTIFY,
            at.x,
            at.y,
            None,
            hwnd,
            None,
        );
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        let picked = usize::try_from(picked.0).ok()?;
        MENU.iter().find(|(id, _)| *id == picked).map(|(_, e)| *e)
    }
}

extern "system" fn window_proc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: the pointer was set by `run` on this thread and is cleared before it is freed.
    let context = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut Context;
    // SAFETY: only this thread touches the context, and only inside this procedure.
    let Some(context) = (unsafe { context.as_mut() }) else {
        // SAFETY: default handling for messages before the context is set.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    };
    match msg {
        WM_TRAY => {
            let event = (lparam.0 & 0xFFFF) as u32;
            match event {
                NIN_SELECT | NIN_KEYSELECT | NIN_BALLOONUSERCLICK => {
                    (context.on_event)(TrayEvent::Open);
                }
                WM_CONTEXTMENU => {
                    // SAFETY: our window and context.
                    if let Some(event) = unsafe { show_menu(hwnd, context) } {
                        (context.on_event)(event);
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_REFRESH => {
            // SAFETY: our window and context.
            unsafe { refresh(hwnd, context) };
            LRESULT(0)
        }
        WM_COMMAND => LRESULT(0),
        WM_TIMER if wparam.0 == RETRY_TIMER => {
            // SAFETY: our window and context.
            unsafe { add_icon(hwnd, context) };
            LRESULT(0)
        }
        WM_CLOSE => {
            // SAFETY: our own window, on its thread.
            let _ = unsafe { DestroyWindow(hwnd) };
            LRESULT(0)
        }
        WM_DESTROY => {
            // SAFETY: removing our own icon and ending this thread's loop.
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, &icon_data(hwnd));
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ if msg == context.taskbar_created => {
            // SAFETY: our window and context.
            unsafe { add_icon(hwnd, context) };
            LRESULT(0)
        }
        // SAFETY: default handling.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn texts() -> TrayTexts {
        TrayTexts {
            tooltip: "Kuroclip test".into(),
            open: "Open".into(),
            save_clip: "Save clip".into(),
            record_start: "Record".into(),
            record_stop: "Stop".into(),
            screenshot: "Screenshot".into(),
            quit: "Quit".into(),
        }
    }

    /// A blank 16 px image in the resource format.
    fn image() -> Vec<u8> {
        let mut out = Vec::new();
        for v in [40u32, 16, 32] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.resize(40 + 16 * 16 * 4 + 16 * 4, 0x80);
        out
    }

    #[test]
    fn fields_are_cut_and_terminated() {
        let mut field = [7u16; 5];
        fill(&mut field, "abcdefgh");
        assert_eq!(field, [97, 98, 99, 100, 0]);
        fill(&mut field, "x");
        assert_eq!(&field[..2], &[120, 0]);
    }

    #[test]
    fn a_second_launch_wakes_the_first() {
        let key = format!("Kuroclip.test.{}", std::process::id());
        assert!(!wake_running(&key));
        let (tx, rx) = mpsc::channel();
        let tray = Tray::start(
            &key,
            texts(),
            TrayIcons {
                idle: image(),
                recording: image(),
                size: 16,
            },
            Box::new(move |event| {
                let _ = tx.send(event);
            }),
        )
        .unwrap();
        // (No `notify` here: it would pop a real notification on the desktop.)
        tray.set_state(true, Some("Recording 0:05".into()));
        assert!(wake_running(&key));
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)).unwrap(),
            TrayEvent::Open
        );
        drop(tray);
        assert!(!wake_running(&key));
    }
}
