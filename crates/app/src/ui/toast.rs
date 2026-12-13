//! Short message at the bottom of the window, with an optional "Вернуть" button.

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

#[derive(Debug, Clone)]
pub struct Toast {
    pub text: String,
    /// The trashed item that "Вернуть" brings back.
    pub undo: Option<ItemId>,
    pub shown: Instant,
}

impl Toast {
    pub fn new(text: String, undo: Option<ItemId>, now: Instant) -> Self {
        Self {
            text,
            undo,
            shown: now,
        }
    }

    pub fn expired(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.shown) >= SHOW_FOR
    }
}

/// The toast pinned to the bottom center; `t` slides it up from the edge.
pub fn view(toast: &Toast, t: f32) -> Element<'_, Message> {
    let mut content = row![text(toast.text.as_str())]
        .spacing(14)
        .align_y(Alignment::Center);
    match toast.undo {
        Some(_) => {
            content = content.push(
                button(text(strings::UNDO).font(theme::font(Weight::Semibold)))
                    .height(36)
                    .padding([8, 16])
                    .style(theme::primary)
                    .on_press(Message::Undo),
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
}
