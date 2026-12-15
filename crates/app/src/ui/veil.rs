//! A copy of the window background drawn over a region: fading it in hides the region's
//! content exactly as if the content itself faded out (under it there is only the background).

use iced::widget::canvas::{self, Geometry};
use iced::widget::{Canvas, container, opaque};
use iced::{Color, Element, Length, Rectangle, Renderer, Size, Theme, Vector, mouse};

use super::ambient;
use super::backdrop::Shown;

/// The veil over its whole parent area; it also swallows clicks while it is there.
pub fn view<'a, Message: 'a>(
    colors: [Color; 2],
    window: Size,
    backdrop: Option<Shown<'a>>,
    opacity: f32,
) -> Element<'a, Message> {
    let canvas = Canvas::new(Veil {
        colors,
        window,
        backdrop,
        opacity,
    })
    .width(Length::Fill)
    .height(Length::Fill);
    // The picture is drawn at its window position, which reaches past the region.
    opaque(
        container(canvas)
            .width(Length::Fill)
            .height(Length::Fill)
            .clip(true),
    )
}

struct Veil<'a> {
    colors: [Color; 2],
    window: Size,
    backdrop: Option<Shown<'a>>,
    opacity: f32,
}

impl<Message> canvas::Program<Message> for Veil<'_> {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let origin = Vector::new(bounds.x, bounds.y);
        ambient::paint(
            &mut frame,
            self.window,
            origin,
            self.colors,
            self.backdrop,
            self.opacity,
        );
        vec![frame.into_geometry()]
    }
}
