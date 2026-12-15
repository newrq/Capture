//! Lists for "what to record": monitors and windows with their icons.

use std::fmt;

use capture::{MonitorInfo, WindowInfo};
use iced::widget::image;
use kuroclip_core::Settings;
use kuroclip_core::settings::{CaptureSource, WindowChoice};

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
        label: strings::primary_monitor().to_owned(),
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
                label: strings::primary_monitor().to_owned(),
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

/// One line of "what to record" in the overlay panel: a monitor or a window, in one list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Monitor(MonitorChoice),
    Window { choice: WindowChoice, label: String },
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Monitor(m) => m.fmt(f),
            Self::Window { label, .. } => f.write_str(label),
        }
    }
}

/// Open windows the overlay list offers besides monitors and the active game.
const OVERLAY_WINDOWS: usize = 8;

/// The overlay's source list and the current pick: monitors, the active game, open windows.
pub fn source_options(
    monitors: &[MonitorInfo],
    windows: &[WindowRow],
    settings: &Settings,
) -> (Vec<Target>, Target) {
    let capture = &settings.capture;
    let (monitor_list, monitor_selected) = monitor_options(monitors, capture.monitor.as_deref());
    let game = Target::Window {
        choice: WindowChoice::ActiveGame,
        label: strings::active_game().to_owned(),
    };
    let mut list: Vec<Target> = vec![game.clone()];
    list.extend(monitor_list.into_iter().map(Target::Monitor));
    list.extend(
        windows
            .iter()
            .take(OVERLAY_WINDOWS)
            .map(|row| Target::Window {
                choice: row.choice(),
                label: strings::overlay_window(&row.title),
            }),
    );
    let selected = match (capture.source, &capture.window) {
        (CaptureSource::Monitor, _) => Target::Monitor(monitor_selected),
        (CaptureSource::Window, WindowChoice::ActiveGame) => game,
        (CaptureSource::Window, choice @ WindowChoice::Specific { title, .. }) => list
            .iter()
            .find(|t| matches!(t, Target::Window { choice: c, .. } if c == choice))
            .cloned()
            .unwrap_or_else(|| Target::Window {
                choice: choice.clone(),
                label: strings::window_not_running(title),
            }),
    };
    if !list.contains(&selected) {
        list.push(selected.clone());
    }
    (list, selected)
}

/// Puts `target` into the settings: source kind and monitor or window together.
pub fn apply(settings: &mut Settings, target: Target) {
    let capture = &mut settings.capture;
    match target {
        Target::Monitor(m) => {
            capture.source = CaptureSource::Monitor;
            capture.monitor = m.id;
        }
        Target::Window { choice, .. } => {
            capture.source = CaptureSource::Window;
            capture.window = choice;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_source_list_has_game_monitors_and_windows() {
        let monitors = vec![MonitorInfo {
            id: "D1".into(),
            width: 1920,
            height: 1080,
            primary: true,
        }];
        let windows = vec![WindowRow {
            title: "Discord".into(),
            exe: "discord.exe".into(),
            icon: None,
        }];
        let mut settings = Settings::default();
        settings.capture.source = CaptureSource::Window;
        settings.capture.window = WindowChoice::ActiveGame;
        let (list, selected) = source_options(&monitors, &windows, &settings);
        assert_eq!(selected.to_string(), "Active game");
        assert!(list.iter().any(|t| t.to_string() == "Window: Discord"));
        assert!(
            list.iter()
                .any(|t| matches!(t, Target::Monitor(m) if m.id.as_deref() == Some("D1")))
        );
    }

    #[test]
    fn source_change_sets_kind_and_target_together() {
        let mut settings = Settings::default();
        let (list, _) = source_options(&[], &[], &settings);
        let monitor = list
            .iter()
            .find(|t| matches!(t, Target::Monitor(_)))
            .cloned()
            .unwrap();
        settings.capture.source = CaptureSource::Window;
        apply(&mut settings, monitor);
        assert_eq!(settings.capture.source, CaptureSource::Monitor);
        apply(
            &mut settings,
            Target::Window {
                choice: WindowChoice::ActiveGame,
                label: String::new(),
            },
        );
        assert_eq!(settings.capture.source, CaptureSource::Window);
        assert_eq!(settings.capture.window, WindowChoice::ActiveGame);
    }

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
        assert_eq!(list[2].to_string(), "Monitor 2, 1920×1080");
        assert_eq!(list[1].to_string(), "Monitor 1, 1920×1080, primary");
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
            Some("Game (not running)")
        );
        assert!(rows[0].is(&rows[0].choice()));
        assert_eq!(missing_saved(&rows, &WindowChoice::ActiveGame), None);
    }
}
