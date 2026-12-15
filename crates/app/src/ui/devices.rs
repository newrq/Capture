//! Audio device pick lists: the Windows default, every connected device and a missing one.

use std::fmt;

use audio::{Devices, Selection};

use super::strings;

/// One entry of a device pick list. `id: None` follows the Windows default device.
#[derive(Debug, Clone)]
pub struct Choice {
    pub id: Option<String>,
    label: String,
}

impl PartialEq for Choice {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl fmt::Display for Choice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}

/// What a device pick list shows.
#[derive(Debug, Clone)]
pub struct Options {
    pub list: Vec<Choice>,
    pub selected: Choice,
    /// The saved device is not connected now.
    pub missing: bool,
}

/// Pick list entries for microphones (`input`) or outputs. `devices` is `None` until
/// the first list arrives from the device watcher.
pub fn options(devices: Option<&Devices>, input: bool, saved: Option<&str>) -> Options {
    let (list, default_id) = match devices {
        Some(d) if input => (d.inputs.as_slice(), d.default_input.as_deref()),
        Some(d) => (d.outputs.as_slice(), d.default_output.as_deref()),
        None => (&[][..], None),
    };
    let default_name = default_id
        .and_then(|id| list.iter().find(|d| d.id == id))
        .map(|d| d.name.as_str());
    let default = Choice {
        id: None,
        label: strings::default_device(default_name),
    };
    let mut choices = vec![default.clone()];
    choices.extend(list.iter().map(|d| Choice {
        id: Some(d.id.clone()),
        label: d.name.clone(),
    }));
    let (selected, missing) = match audio::select(saved, list) {
        Selection::Default => (default, false),
        Selection::Device(i) => (choices.get(i + 1).cloned().unwrap_or(default), false),
        Selection::Missing => {
            let label = if devices.is_some() {
                strings::device_missing()
            } else {
                strings::device_loading()
            };
            let choice = Choice {
                id: saved.map(str::to_owned),
                label: label.to_owned(),
            };
            choices.push(choice.clone());
            (choice, devices.is_some())
        }
    };
    Options {
        list: choices,
        selected,
        missing,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio::Device;

    fn devices() -> Devices {
        let mic = |id: &str, name: &str| Device {
            id: id.into(),
            name: name.into(),
        };
        Devices {
            inputs: vec![mic("a", "Mic A"), mic("b", "Mic B")],
            outputs: vec![],
            default_input: Some("b".into()),
            default_output: None,
        }
    }

    #[test]
    fn default_entry_names_the_windows_device() {
        let o = options(Some(&devices()), true, None);
        assert_eq!(o.selected.to_string(), "Default — Mic B");
        assert_eq!(o.list.len(), 3);
        assert!(!o.missing);
    }

    #[test]
    fn saved_device_is_selected() {
        let o = options(Some(&devices()), true, Some("a"));
        assert_eq!(o.selected.to_string(), "Mic A");
    }

    #[test]
    fn unplugged_device_is_missing() {
        let o = options(Some(&devices()), true, Some("gone"));
        assert!(o.missing);
        assert_eq!(o.selected.to_string(), strings::device_missing());
        assert!(o.list.contains(&o.selected));
    }

    #[test]
    fn nothing_is_missing_before_the_first_list() {
        let o = options(None, true, Some("a"));
        assert!(!o.missing);
    }
}
