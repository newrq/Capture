//! Global hotkeys: whether a combo is free system-wide.

use kuroclip_core::hotkey::Combo;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, RegisterHotKey,
    UnregisterHotKey, VK_APPS, VK_BACK, VK_CAPITAL, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_F1,
    VK_HOME, VK_INSERT, VK_LEFT, VK_NEXT, VK_NUMLOCK, VK_PAUSE, VK_PRIOR, VK_RETURN, VK_RIGHT,
    VK_SCROLL, VK_SNAPSHOT, VK_SPACE, VK_TAB, VK_UP, VkKeyScanW,
};

/// Virtual-key code for a key name from a combo ("S", "1", "F10", "Space", "-").
pub fn vk_of(key: &str) -> Option<u32> {
    let mut chars = key.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return match c {
            'A'..='Z' | '0'..='9' => Some(c as u32),
            'a'..='z' => Some(c.to_ascii_uppercase() as u32),
            _ => layout_vk(c),
        };
    }
    if let Some(n) = key.strip_prefix('F').and_then(|n| n.parse::<u32>().ok())
        && (1..=24).contains(&n)
    {
        return Some(u32::from(VK_F1.0) + n - 1);
    }
    let vk = match key {
        "Space" => VK_SPACE,
        "Enter" => VK_RETURN,
        "Tab" => VK_TAB,
        "Backspace" => VK_BACK,
        "Escape" => VK_ESCAPE,
        "Insert" => VK_INSERT,
        "Delete" => VK_DELETE,
        "Home" => VK_HOME,
        "End" => VK_END,
        "PageUp" => VK_PRIOR,
        "PageDown" => VK_NEXT,
        "ArrowLeft" => VK_LEFT,
        "ArrowUp" => VK_UP,
        "ArrowRight" => VK_RIGHT,
        "ArrowDown" => VK_DOWN,
        "PrintScreen" => VK_SNAPSHOT,
        "Pause" => VK_PAUSE,
        "ScrollLock" => VK_SCROLL,
        "NumLock" => VK_NUMLOCK,
        "CapsLock" => VK_CAPITAL,
        "ContextMenu" => VK_APPS,
        _ => return None,
    };
    Some(u32::from(vk.0))
}

/// Key code of a punctuation character on the current keyboard layout.
fn layout_vk(c: char) -> Option<u32> {
    let unit = u16::try_from(u32::from(c)).ok()?;
    // SAFETY: a pure lookup in the current keyboard layout.
    let scan = unsafe { VkKeyScanW(unit) };
    // The low byte is the key code; -1 means no key types this character.
    (scan != -1).then_some(u32::from(scan as u16 & 0xFF))
}

/// `RegisterHotKey` modifier flags of a combo; holding the keys does not repeat the hotkey.
pub(crate) fn modifiers(combo: &Combo) -> HOT_KEY_MODIFIERS {
    let mut mods = MOD_NOREPEAT;
    for (on, flag) in [
        (combo.ctrl, MOD_CONTROL),
        (combo.alt, MOD_ALT),
        (combo.shift, MOD_SHIFT),
        (combo.win, MOD_WIN),
    ] {
        if on {
            mods |= flag;
        }
    }
    mods
}

/// `Some(true)` when another program holds `combo`; `None` when the key has no code.
/// Registers the combo for a moment and frees it again.
pub fn hotkey_taken(combo: &Combo) -> Option<bool> {
    const PROBE_ID: i32 = 0x7EF0;
    let vk = vk_of(&combo.key)?;
    let mods = modifiers(combo);
    // SAFETY: thread-level registration (no window) that is undone right away.
    match unsafe { RegisterHotKey(None, PROBE_ID, mods, vk) } {
        Ok(()) => {
            // SAFETY: the id registered just above on this thread.
            if let Err(err) = unsafe { UnregisterHotKey(None, PROBE_ID) } {
                tracing::warn!(error = %err, "cannot free the probe hotkey");
            }
            Some(false)
        }
        Err(_) => Some(true),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        MOD_ALT, MOD_CONTROL, MOD_SHIFT, RegisterHotKey, UnregisterHotKey,
    };

    #[test]
    fn vk_of_letters_digits_and_f_keys() {
        assert_eq!(vk_of("S"), Some(0x53));
        assert_eq!(vk_of("7"), Some(0x37));
        assert_eq!(vk_of("F10"), Some(0x79));
        assert_eq!(vk_of("F24"), Some(0x87));
        assert_eq!(vk_of("Space"), Some(0x20));
        assert_eq!(vk_of("PrintScreen"), Some(0x2C));
        assert_eq!(vk_of("NoSuchKey"), None);
    }

    #[test]
    fn registered_combo_is_taken() {
        let combo = Combo::parse("Ctrl+Alt+Shift+F13").unwrap();
        assert_eq!(hotkey_taken(&combo), Some(false));
        // SAFETY: test-only registration on this thread, undone below.
        unsafe { RegisterHotKey(None, 0x7001, MOD_CONTROL | MOD_ALT | MOD_SHIFT, 0x7C) }.unwrap();
        assert_eq!(hotkey_taken(&combo), Some(true));
        // SAFETY: the id registered above on this thread.
        unsafe { UnregisterHotKey(None, 0x7001) }.unwrap();
        assert_eq!(hotkey_taken(&combo), Some(false));
    }
}
