//! Fading whole widget styles: every color's alpha times `t`.
//!
//! iced has no opacity for a widget tree, so small pop-ups fade through their styles.

use iced::gradient::Gradient;
use iced::widget::{button, checkbox, container, progress_bar, scrollable, slider, text_input};
use iced::{Background, Border, Color, Shadow, Theme};

pub trait Fade {
    /// The same thing with every color's alpha multiplied by `t` (0..1).
    #[must_use]
    fn fade(self, t: f32) -> Self;
}

impl Fade for Color {
    fn fade(self, t: f32) -> Self {
        Color {
            a: self.a * t.clamp(0.0, 1.0),
            ..self
        }
    }
}

impl<T: Fade> Fade for Option<T> {
    fn fade(self, t: f32) -> Self {
        self.map(|v| v.fade(t))
    }
}

impl Fade for Background {
    fn fade(self, t: f32) -> Self {
        match self {
            Background::Color(c) => Background::Color(c.fade(t)),
            Background::Gradient(Gradient::Linear(mut linear)) => {
                for stop in linear.stops.iter_mut().flatten() {
                    stop.color = stop.color.fade(t);
                }
                Background::Gradient(Gradient::Linear(linear))
            }
        }
    }
}

impl Fade for Border {
    fn fade(self, t: f32) -> Self {
        Border {
            color: self.color.fade(t),
            ..self
        }
    }
}

impl Fade for Shadow {
    fn fade(self, t: f32) -> Self {
        Shadow {
            color: self.color.fade(t),
            ..self
        }
    }
}

impl Fade for container::Style {
    fn fade(self, t: f32) -> Self {
        container::Style {
            text_color: self.text_color.fade(t),
            background: self.background.fade(t),
            border: self.border.fade(t),
            shadow: self.shadow.fade(t),
            snap: self.snap,
        }
    }
}

impl Fade for button::Style {
    fn fade(self, t: f32) -> Self {
        button::Style {
            background: self.background.fade(t),
            text_color: self.text_color.fade(t),
            border: self.border.fade(t),
            shadow: self.shadow.fade(t),
            snap: self.snap,
        }
    }
}

impl Fade for text_input::Style {
    fn fade(self, t: f32) -> Self {
        text_input::Style {
            background: self.background.fade(t),
            border: self.border.fade(t),
            icon: self.icon.fade(t),
            placeholder: self.placeholder.fade(t),
            value: self.value.fade(t),
            selection: self.selection.fade(t),
        }
    }
}

impl Fade for scrollable::Rail {
    fn fade(self, t: f32) -> Self {
        scrollable::Rail {
            background: self.background.fade(t),
            border: self.border.fade(t),
            scroller: scrollable::Scroller {
                background: self.scroller.background.fade(t),
                border: self.scroller.border.fade(t),
            },
        }
    }
}

impl Fade for scrollable::Style {
    fn fade(self, t: f32) -> Self {
        scrollable::Style {
            container: self.container.fade(t),
            vertical_rail: self.vertical_rail.fade(t),
            horizontal_rail: self.horizontal_rail.fade(t),
            gap: self.gap.fade(t),
            auto_scroll: scrollable::AutoScroll {
                background: self.auto_scroll.background.fade(t),
                border: self.auto_scroll.border.fade(t),
                shadow: self.auto_scroll.shadow.fade(t),
                icon: self.auto_scroll.icon.fade(t),
            },
        }
    }
}

impl Fade for checkbox::Style {
    fn fade(self, t: f32) -> Self {
        checkbox::Style {
            background: self.background.fade(t),
            icon_color: self.icon_color.fade(t),
            border: self.border.fade(t),
            text_color: self.text_color.fade(t),
        }
    }
}

impl Fade for progress_bar::Style {
    fn fade(self, t: f32) -> Self {
        progress_bar::Style {
            background: self.background.fade(t),
            bar: self.bar.fade(t),
            border: self.border.fade(t),
        }
    }
}

impl Fade for slider::Style {
    fn fade(self, t: f32) -> Self {
        let (a, b) = self.rail.backgrounds;
        slider::Style {
            rail: slider::Rail {
                backgrounds: (a.fade(t), b.fade(t)),
                width: self.rail.width,
                border: self.rail.border.fade(t),
            },
            handle: slider::Handle {
                background: self.handle.background.fade(t),
                border_color: self.handle.border_color.fade(t),
                ..self.handle
            },
        }
    }
}

/// Fades a style function without a status (containers).
pub fn fade_style<S: Fade>(f: impl Fn(&Theme) -> S, t: f32) -> impl Fn(&Theme) -> S {
    move |theme| f(theme).fade(t)
}

/// Fades a style function with a status (buttons, inputs, sliders, ...).
pub fn fade_status<St, S: Fade>(f: impl Fn(&Theme, St) -> S, t: f32) -> impl Fn(&Theme, St) -> S {
    move |theme, status| f(theme, status).fade(t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::widget::button;
    use iced::{Background, Color, Theme};

    #[test]
    fn fade_color_multiplies_alpha() {
        let c = Color::from_rgba(0.2, 0.4, 0.6, 0.8).fade(0.5);
        assert_eq!((c.r, c.g, c.b), (0.2, 0.4, 0.6));
        assert!((c.a - 0.4).abs() < 1e-6);
    }

    #[test]
    fn fade_button_style_fades_all() {
        let style = button::Style {
            background: Some(Background::Color(Color::WHITE)),
            text_color: Color::WHITE,
            border: iced::Border {
                color: Color::WHITE,
                width: 1.0,
                radius: 4.0.into(),
            },
            shadow: iced::Shadow {
                color: Color::BLACK,
                ..iced::Shadow::default()
            },
            snap: false,
        }
        .fade(0.5);
        assert_eq!(
            style.background,
            Some(Background::Color(Color::from_rgba(1.0, 1.0, 1.0, 0.5)))
        );
        assert_eq!(style.text_color.a, 0.5);
        assert_eq!(style.border.color.a, 0.5);
        assert_eq!(style.shadow.color.a, 0.5);
    }

    #[test]
    fn fade_status_wraps() {
        let faded = fade_status(crate::ui::theme::primary, 0.0);
        let style = faded(&Theme::Dark, button::Status::Active);
        assert_eq!(style.text_color.a, 0.0);
        if let Some(Background::Color(c)) = style.background {
            assert_eq!(c.a, 0.0);
        }
    }
}
