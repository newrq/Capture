//! Lists for "what to record": monitors and windows with their icons.

use std::fmt;

use capture::{MonitorInfo, WindowInfo};
use capture_core::settings::WindowChoice;
use iced::widget::image;

use super::strings;

/// A monitor in the pick list. `id: None` follows the primary monitor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorChoice {
    pub id: Option<String>,
    label: String,
}

impl fmt::Display for MonitorChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}

/// Pick list entries and the selected one. Before the list loads, only the saved choice shows.
pub fn monitor_options(
    monitors: &[MonitorInfo],
    saved: Option<&str>,
) -> (Vec<MonitorChoice>, MonitorChoice) {
    let primary = MonitorChoice {
        id: None,
        label: strings::PRIMARY_MONITOR.to_owned(),
    };
    let mut list = vec![primary.clone()];
    list.extend(monitors.iter().enumerate().map(|(i, m)| MonitorChoice {
        id: Some(m.id.clone()),
        label: strings::monitor_label(i, m.width, m.height, m.primary),
    }));
    let selected = match saved {
        None => primary,
        Some(id) => list
            .iter()
            .find(|c| c.id.as_deref() == Some(id))
            .cloned()
            .unwrap_or_else(|| MonitorChoice {
                id: Some(id.to_owned()),
                label: strings::PRIMARY_MONITOR.to_owned(),
            }),
    };
    (list, selected)
}

/// A window row: what is shown and what is saved when it is picked.
#[derive(Debug, Clone)]
pub struct WindowRow {
    pub title: String,
    pub exe: String,
    pub icon: Option<image::Handle>,
}

impl WindowRow {
    pub fn choice(&self) -> WindowChoice {
        WindowChoice::Specific {
            exe: self.exe.clone(),
            title: self.title.clone(),
        }
    }

    pub fn is(&self, choice: &WindowChoice) -> bool {
        match choice {
            WindowChoice::Specific { exe, title } => {
                self.exe.eq_ignore_ascii_case(exe) && self.title == *title
            }
            WindowChoice::ActiveGame => false,
        }
    }
}

pub fn rows(windows: Vec<WindowInfo>) -> Vec<WindowRow> {
    windows
        .into_iter()
        .map(|w| WindowRow {
            icon: w
                .icon
                .map(|icon| image::Handle::from_rgba(icon.width, icon.height, icon.rgba)),
            title: w.title,
            exe: w.exe,
        })
        .collect()
}

/// The saved window when it is not open now, so it still shows as selected.
pub fn missing_saved(rows: &[WindowRow], saved: &WindowChoice) -> Option<String> {
    match saved {
        WindowChoice::Specific { title, .. } if !rows.iter().any(|r| r.is(saved)) => {
            Some(strings::window_not_running(title))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monitor(id: &str, primary: bool) -> MonitorInfo {
        MonitorInfo {
            id: id.into(),
            width: 1920,
            height: 1080,
            primary,
        }
    }

    #[test]
    fn primary_is_the_default_choice() {
        let (list, selected) = monitor_options(&[monitor("A", true), monitor("B", false)], None);
        assert_eq!(list.len(), 3);
        assert_eq!(selected.id, None);
        assert_eq!(list[2].to_string(), "Монитор 2, 1920×1080");
        assert_eq!(list[1].to_string(), "Монитор 1, 1920×1080, основной");
    }

    #[test]
    fn saved_monitor_is_selected() {
        let (_, selected) = monitor_options(&[monitor("A", true), monitor("B", false)], Some("B"));
        assert_eq!(selected.id.as_deref(), Some("B"));
    }

    #[test]
    fn closed_saved_window_is_named() {
        let rows = vec![WindowRow {
            title: "Other".into(),
            exe: "other.exe".into(),
            icon: None,
        }];
        let saved = WindowChoice::Specific {
            exe: "game.exe".into(),
            title: "Game".into(),
        };
        assert_eq!(
            missing_saved(&rows, &saved).as_deref(),
            Some("Game (не запущено)")
        );
        assert!(rows[0].is(&rows[0].choice()));
        assert_eq!(missing_saved(&rows, &WindowChoice::ActiveGame), None);
    }
}
