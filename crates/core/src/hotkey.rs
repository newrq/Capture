//! Hotkey combos like "Ctrl+Shift+F10": parsing and the rules for what may be assigned.

use std::fmt;

/// A parsed key combination. `key` is the main key name, e.g. "F10", "S" or "Space".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Combo {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub win: bool,
    pub key: String,
}

/// Why a combo cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    /// A letter, digit or similar key alone would fire while typing.
    NeedsModifier,
    /// Windows keeps this combo for itself.
    Reserved,
}

/// Keys that may be used without Ctrl, Alt or Win: they never type text.
fn is_standalone(key: &str) -> bool {
    f_key(key).is_some() || matches!(key, "PrintScreen" | "Pause" | "ScrollLock")
}

/// The number of a function key ("F10" → 10).
fn f_key(key: &str) -> Option<u8> {
    let n: u8 = key.strip_prefix(['F', 'f'])?.parse().ok()?;
    (1..=24).contains(&n).then_some(n)
}

/// Combos Windows keeps for itself. Every combo with Win is reserved too
/// (Microsoft documents those as reserved for the system).
const RESERVED: [&str; 9] = [
    "Alt+Tab",
    "Alt+Shift+Tab",
    "Ctrl+Alt+Tab",
    "Alt+F4",
    "Alt+Escape",
    "Alt+Space",
    "Ctrl+Escape",
    "Ctrl+Shift+Escape",
    "Ctrl+Alt+Delete",
];

impl Combo {
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        // "Ctrl++" means Ctrl and the plus key.
        let (mods, key) = match text.strip_suffix("++") {
            Some(rest) => (rest, "+"),
            None => match text.rsplit_once('+') {
                Some((rest, key)) => (rest, key),
                None => ("", text),
            },
        };
        if key.is_empty() {
            return None;
        }
        let mut combo = Self {
            ctrl: false,
            alt: false,
            shift: false,
            win: false,
            key: normalize_key(key),
        };
        for part in mods.split('+').filter(|p| !p.is_empty()) {
            let flag = match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => &mut combo.ctrl,
                "alt" => &mut combo.alt,
                "shift" => &mut combo.shift,
                "win" | "super" | "meta" => &mut combo.win,
                _ => return None,
            };
            *flag = true;
        }
        Some(combo)
    }

    /// Ctrl, Alt or Win; Shift alone still types text.
    pub fn has_modifier(&self) -> bool {
        self.ctrl || self.alt || self.win
    }
}

fn normalize_key(key: &str) -> String {
    let mut chars = key.chars();
    match (chars.next(), chars.next()) {
        (Some(c), None) => c.to_uppercase().collect(),
        _ => match f_key(key) {
            Some(n) => format!("F{n}"),
            None => key.to_owned(),
        },
    }
}

impl fmt::Display for Combo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (on, name) in [
            (self.ctrl, "Ctrl+"),
            (self.alt, "Alt+"),
            (self.shift, "Shift+"),
            (self.win, "Win+"),
        ] {
            if on {
                f.write_str(name)?;
            }
        }
        f.write_str(&self.key)
    }
}

/// Why `combo` cannot be assigned, or `None` when it can.
pub fn rule(combo: &Combo) -> Option<Rule> {
    if combo.win || RESERVED.contains(&combo.to_string().as_str()) {
        Some(Rule::Reserved)
    } else if !combo.has_modifier() && !is_standalone(&combo.key) {
        Some(Rule::NeedsModifier)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn combo(text: &str) -> Combo {
        Combo::parse(text).unwrap()
    }

    #[test]
    fn parse_reads_modifiers_and_key() {
        let c = combo("Ctrl+Shift+F10");
        assert!(c.ctrl && c.shift && !c.alt && !c.win);
        assert_eq!(c.key, "F10");
    }

    #[test]
    fn parse_keeps_a_plus_key() {
        let c = combo("Ctrl++");
        assert!(c.ctrl);
        assert_eq!(c.key, "+");
    }

    #[test]
    fn parse_rejects_junk() {
        assert_eq!(Combo::parse(""), None);
        assert_eq!(Combo::parse("Ctrl+"), None);
        assert_eq!(Combo::parse("Hyper+F1"), None);
    }

    #[test]
    fn display_is_canonical() {
        assert_eq!(combo("shift+alt+f").to_string(), "Alt+Shift+F");
        assert_eq!(combo("Win+Ctrl+1").to_string(), "Ctrl+Win+1");
    }

    #[test]
    fn plain_letter_needs_modifier() {
        assert_eq!(rule(&combo("S")), Some(Rule::NeedsModifier));
        assert_eq!(rule(&combo("Shift+S")), Some(Rule::NeedsModifier));
        assert_eq!(rule(&combo("Space")), Some(Rule::NeedsModifier));
    }

    #[test]
    fn f_key_alone_is_fine() {
        assert_eq!(rule(&combo("F9")), None);
        assert_eq!(rule(&combo("PrintScreen")), None);
        assert_eq!(rule(&combo("Alt+F10")), None);
    }

    #[test]
    fn windows_combos_are_reserved() {
        assert_eq!(rule(&combo("Alt+Tab")), Some(Rule::Reserved));
        assert_eq!(rule(&combo("Alt+F4")), Some(Rule::Reserved));
        assert_eq!(rule(&combo("Ctrl+Shift+Escape")), Some(Rule::Reserved));
        assert_eq!(rule(&combo("Win+G")), Some(Rule::Reserved));
        assert_eq!(rule(&combo("Ctrl+Alt+Delete")), Some(Rule::Reserved));
    }
}
