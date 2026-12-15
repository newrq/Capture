//! Hotkey checks: the same combo twice, Windows combos and keys other programs hold.

use std::collections::HashMap;

use kuroclip_core::hotkey::{Combo, Rule, rule};
use kuroclip_core::settings::{Hotkey, HotkeySettings};

/// Why a combo cannot be used. Each holds the combo as shown to the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Issue {
    Duplicate { other: Hotkey, combo: String },
    NeedsModifier(String),
    Reserved(String),
    Taken(String),
}

/// Why `text` cannot go to `target`, or `None` when it can.
/// `taken` asks Windows whether another program holds the combo.
pub fn check(
    keys: &HotkeySettings,
    target: Hotkey,
    text: &str,
    taken: impl Fn(&Combo) -> bool,
) -> Option<Issue> {
    let combo = Combo::parse(text)?;
    let shown = combo.to_string();
    if let Some(other) = keys.find(text, target) {
        return Some(Issue::Duplicate {
            other,
            combo: shown,
        });
    }
    match rule(&combo) {
        Some(Rule::Reserved) => Some(Issue::Reserved(shown)),
        Some(Rule::NeedsModifier) => Some(Issue::NeedsModifier(shown)),
        None => taken(&combo).then_some(Issue::Taken(shown)),
    }
}

/// Problems with the combos already assigned (a hand-edited config, or a key another
/// program took since). Once the app registers its own hotkeys (phase 4), they must be
/// left out of the `taken` probe.
pub fn audit(keys: &HotkeySettings, taken: impl Fn(&Combo) -> bool) -> HashMap<Hotkey, Issue> {
    Hotkey::ALL
        .into_iter()
        .filter_map(|key| check(keys, key, keys.get(key), &taken).map(|issue| (key, issue)))
        .collect()
}

/// Whether another program holds `combo` right now.
pub fn taken_by_others(combo: &Combo) -> bool {
    platform::hotkey_taken(combo).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn free(_: &Combo) -> bool {
        false
    }

    #[test]
    fn same_combo_as_another_action() {
        let keys = HotkeySettings::default();
        assert_eq!(
            check(&keys, Hotkey::SaveClip, "Alt+F9", free),
            Some(Issue::Duplicate {
                other: Hotkey::Record,
                combo: "Alt+F9".into()
            })
        );
    }

    #[test]
    fn own_combo_again_is_fine() {
        let keys = HotkeySettings::default();
        assert_eq!(check(&keys, Hotkey::SaveClip, "Alt+F10", free), None);
    }

    #[test]
    fn windows_and_typing_keys_are_refused() {
        let keys = HotkeySettings::default();
        assert_eq!(
            check(&keys, Hotkey::Record, "Alt+Tab", free),
            Some(Issue::Reserved("Alt+Tab".into()))
        );
        assert_eq!(
            check(&keys, Hotkey::Record, "R", free),
            Some(Issue::NeedsModifier("R".into()))
        );
    }

    #[test]
    fn combo_held_by_another_program() {
        let keys = HotkeySettings::default();
        assert_eq!(
            check(&keys, Hotkey::Record, "Ctrl+F12", |_| true),
            Some(Issue::Taken("Ctrl+F12".into()))
        );
    }

    #[test]
    fn audit_reports_hand_edited_duplicates() {
        let keys = HotkeySettings {
            screenshot: "Alt+F10".into(),
            ..Default::default()
        };
        let issues = audit(&keys, free);
        assert!(matches!(
            issues.get(&Hotkey::Screenshot),
            Some(Issue::Duplicate { .. })
        ));
        assert!(matches!(
            issues.get(&Hotkey::SaveClip),
            Some(Issue::Duplicate { .. })
        ));
        assert!(!issues.contains_key(&Hotkey::Record));
    }
}
