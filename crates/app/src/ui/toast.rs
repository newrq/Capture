//! Short message at the bottom of the window, with an optional action button.

use std::time::Duration;

use iced::font::Weight;
use iced::time::Instant;
use iced::widget::{button, container, row, space, text};
use iced::{Alignment, Element, Length};
use library::ItemId;

use super::theme;
use super::{Message, strings};

/// How long a toast stays on screen.
pub const SHOW_FOR: Duration = Duration::from_millis(4500);
/// Toasts with a button wait longer, so there is time to press it.
pub const ACTION_SHOW_FOR: Duration = Duration::from_secs(10);

/// The button next to the message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// "Вернуть": brings these trashed items back.
    Undo(Vec<ItemId>),
    /// "Очистить": opens the cleanup window.
    Cleanup,
}

#[derive(Debug, Clone)]
pub struct Toast {
    pub text: String,
    pub action: Option<Action>,
    pub shown: Instant,
}

impl Toast {
    pub fn new(text: String, action: Option<Action>, now: Instant) -> Self {
        Self {
            text,
            action,
            shown: now,
        }
    }

    pub fn expired(&self, now: Instant) -> bool {
        let show_for = if self.action.is_some() {
            ACTION_SHOW_FOR
        } else {
            SHOW_FOR
        };
        now.saturating_duration_since(self.shown) >= show_for
    }
}

/// The toast pinned to the bottom center; `t` slides it up from the edge.
pub fn view(toast: &Toast, t: f32) -> Element<'_, Message> {
    let mut content = row![text(toast.text.as_str())]
        .spacing(14)
        .align_y(Alignment::Center);
    let label = match &toast.action {
        Some(Action::Undo(_)) => Some(strings::undo()),
        Some(Action::Cleanup) => Some(strings::clean()),
        None => None,
    };
    match label {
        Some(label) => {
            content = content.push(
                button(text(label).font(theme::font(Weight::Semibold)))
                    .height(36)
                    .padding([8, 16])
                    .style(theme::primary)
                    .on_press(Message::ToastAction),
            );
        }
        None => content = content.push(space().width(12)),
    }
    let pill = container(content)
        .padding(iced::Padding {
            top: 8.0,
            right: 8.0,
            bottom: 8.0,
            left: 20.0,
        })
        .style(theme::toast);
    container(pill)
        .center_x(Length::Fill)
        .align_bottom(Length::Fill)
        .padding(iced::padding::bottom(28.0 * t))
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toast_expires_after_show_time() {
        let start = Instant::now();
        let toast = Toast::new("x".into(), None, start);
        assert!(!toast.expired(start + Duration::from_millis(4000)));
        assert!(toast.expired(start + SHOW_FOR));
    }

    #[test]
    fn toast_with_a_button_stays_longer() {
        let start = Instant::now();
        let toast = Toast::new("x".into(), Some(Action::Cleanup), start);
        assert!(!toast.expired(start + Duration::from_secs(8)));
        assert!(toast.expired(start + ACTION_SHOW_FOR));
    }
}
