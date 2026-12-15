//! The Windows display language.

use windows::Win32::Globalization::GetUserDefaultUILanguage;

/// `LANG_RUSSIAN`, the primary language part of a language id.
const LANG_RUSSIAN: u16 = 0x19;

/// Whether Windows shows its own interface in Russian for this user.
pub fn windows_is_russian() -> bool {
    // SAFETY: takes no arguments and only returns the user's language id.
    let id = unsafe { GetUserDefaultUILanguage() };
    is_russian(id)
}

/// The low 10 bits of a language id are the primary language.
fn is_russian(lang_id: u16) -> bool {
    lang_id & 0x3ff == LANG_RUSSIAN
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primary_language_is_read_from_the_low_bits() {
        assert!(is_russian(0x0419)); // ru-RU
        assert!(is_russian(0x0819)); // ru-MD
        assert!(!is_russian(0x0409)); // en-US
        assert!(!is_russian(0x0422)); // uk-UA
        let _ = windows_is_russian();
    }
}
