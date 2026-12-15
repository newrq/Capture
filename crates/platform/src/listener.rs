//! Global hotkeys that work while a game has focus: a thread with its own message loop.

use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;

use kuroclip_core::hotkey::Combo;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_APP, WM_HOTKEY, WM_QUIT,
};

use crate::hotkey::{modifiers, vk_of};

/// Asks the thread to register the wanted set again.
const WM_SET: u32 = WM_APP + 1;

/// Called with each hotkey id and whether Windows gave it to us.
pub type OnRegistered = Box<dyn Fn(Vec<(i32, bool)>) + Send>;

/// Callbacks run on the listener thread; keep them short.
pub struct Callbacks {
    /// A hotkey was pressed: its id.
    pub pressed: Box<dyn Fn(i32) + Send>,
    /// After every [`HotkeyListener::set`]: each id and whether Windows gave it to us.
    pub registered: OnRegistered,
}

/// Holds system-wide hotkeys until dropped.
pub struct HotkeyListener {
    thread_id: u32,
    wanted: Arc<Mutex<Vec<(i32, Combo)>>>,
    thread: Option<JoinHandle<()>>,
}

impl HotkeyListener {
    pub fn start(callbacks: Callbacks) -> std::io::Result<Self> {
        let wanted: Arc<Mutex<Vec<(i32, Combo)>>> = Arc::default();
        let shared = Arc::clone(&wanted);
        let (ready, thread_id) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name("hotkeys".into())
            .spawn(move || listen(&shared, &callbacks, &ready))?;
        let thread_id = thread_id
            .recv()
            .map_err(|_| std::io::Error::other("the hotkey thread did not start"))?;
        Ok(Self {
            thread_id,
            wanted,
            thread: Some(thread),
        })
    }

    /// Replaces the registered hotkeys with `keys` (id, combo).
    pub fn set(&self, keys: Vec<(i32, Combo)>) {
        *self.wanted.lock().unwrap_or_else(PoisonError::into_inner) = keys;
        self.post(WM_SET);
    }

    fn post(&self, msg: u32) {
        // SAFETY: posting to our own thread's queue; it exists before `start` returns.
        if let Err(err) = unsafe { PostThreadMessageW(self.thread_id, msg, WPARAM(0), LPARAM(0)) } {
            tracing::warn!(error = %err, "cannot reach the hotkey thread");
        }
    }
}

impl Drop for HotkeyListener {
    fn drop(&mut self) {
        self.post(WM_QUIT);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn listen(wanted: &Mutex<Vec<(i32, Combo)>>, callbacks: &Callbacks, ready: &mpsc::Sender<u32>) {
    let mut msg = MSG::default();
    // SAFETY: creates this thread's message queue so posts from other threads are kept.
    let _ = unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE) };
    // SAFETY: plain query.
    let _ = ready.send(unsafe { GetCurrentThreadId() });
    let mut held: Vec<i32> = Vec::new();
    // SAFETY: `msg` is a valid out-pointer; 0 means WM_QUIT, -1 an error: both end the loop.
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
        match msg.message {
            WM_HOTKEY => (callbacks.pressed)(msg.wParam.0 as i32),
            WM_SET => {
                for id in held.drain(..) {
                    // SAFETY: ids this thread registered earlier.
                    let _ = unsafe { UnregisterHotKey(None, id) };
                }
                let keys = wanted
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone();
                let results = keys
                    .iter()
                    .map(|(id, combo)| {
                        let ok = vk_of(&combo.key).is_some_and(|vk| {
                            // SAFETY: thread-level registration, undone on the next set or exit.
                            unsafe { RegisterHotKey(None, *id, modifiers(combo), vk) }.is_ok()
                        });
                        if ok {
                            held.push(*id);
                        }
                        (*id, ok)
                    })
                    .collect();
                (callbacks.registered)(results);
            }
            _ => {}
        }
    }
    for id in held {
        // SAFETY: ids this thread registered.
        let _ = unsafe { UnregisterHotKey(None, id) };
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::hotkey_taken;

    #[test]
    fn registers_and_frees_hotkeys() {
        let (tx, rx) = mpsc::channel();
        let listener = HotkeyListener::start(Callbacks {
            pressed: Box::new(|_| {}),
            registered: Box::new(move |r| {
                let _ = tx.send(r);
            }),
        })
        .unwrap();
        let combo = Combo::parse("Ctrl+Alt+Shift+F14").unwrap();
        listener.set(vec![(7, combo.clone())]);
        let results = rx.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(results, vec![(7, true)]);
        assert_eq!(hotkey_taken(&combo), Some(true));
        listener.set(vec![]);
        assert_eq!(rx.recv_timeout(Duration::from_secs(2)).unwrap(), vec![]);
        assert_eq!(hotkey_taken(&combo), Some(false));
        drop(listener);
    }
}
