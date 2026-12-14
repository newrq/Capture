//! The frame shared by modal windows: a dimmed backdrop and a panel that rises into place.

use iced::widget::{Container, Space, container, mouse_area, opaque, stack};
use iced::{Element, Length, Theme, Vector};

use super::Message;
use super::fade::Fade;
use super::shift::{inert, shift};
use super::theme;

/// Opening and closing times of every modal window, in milliseconds.
pub const OPEN_MS: u64 = 300;
pub const CLOSE_MS: u64 = 200;

/// Puts `panel` (already sized by the caller) over the app; `t` runs 0 (gone) to 1 (open).
/// A closing window (`open` false) is still drawn but answers no clicks.
pub fn frame<'a>(
    panel: Container<'a, Message>,
    t: f32,
    open: bool,
    on_close: Message,
) -> Element<'a, Message> {
    let panel = panel.style(move |theme: &Theme| {
        let mut style = theme::drawer(theme);
        // Text without its own color takes the panel's, so it fades with it.
        style.text_color = Some(theme::WHITE);
        style.fade(t)
    });
    let mut scrim = mouse_area(
        container(Space::new())
            .width(Length::Fill)
            .height(Length::Fill)
            .style(theme::fill(theme::alpha(theme::INK, 0.55 * t), 0.0)),
    );
    if open {
        scrim = scrim.on_press(on_close);
    }
    let rise = Vector::new(0.0, 8.0 * (1.0 - t));
    stack![
        scrim,
        container(opaque(if open {
            shift(panel, rise)
        } else {
            inert(shift(panel, rise))
        }))
        .padding(40)
        .center(Length::Fill)
    ]
    .into()
}
