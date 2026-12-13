//! Soft background glow behind the glass panels. It takes the colors of the active clip.

use iced::mouse;
use iced::widget::canvas::{self, Cache, Fill, Frame, Geometry, Path, fill};
use iced::{Color, Point, Rectangle, Renderer, Theme};

use super::theme::alpha;

/// Rings per blob. Each ring is a separate annulus, so rounding errors do not pile up.
const RINGS: usize = 64;

pub struct Ambient<'a> {
    pub cache: &'a Cache,
    pub colors: [Color; 2],
}

impl<Message> canvas::Program<Message> for Ambient<'_> {
    type State = ();

    fn draw(
        &self,
        _state: &(),
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let geometry = self.cache.draw(renderer, bounds.size(), |frame| {
            let (w, h) = (frame.width(), frame.height());
            let span = w.max(h);
            let [a, b] = self.colors;
            blob(frame, Point::new(w * 0.24, h * 0.16), span * 0.42, a, 0.40);
            blob(frame, Point::new(w * 0.82, h * 0.84), span * 0.44, b, 0.45);
            blob(frame, Point::new(w * 0.66, h * 0.18), span * 0.24, a, 0.18);
        });
        vec![geometry]
    }
}

/// Radial glow made of concentric rings; opacity falls off linearly to the edge.
fn blob(frame: &mut Frame, center: Point, radius: f32, color: Color, peak: f32) {
    let step = radius / RINGS as f32;
    for i in 0..RINGS {
        let inner = step * i as f32;
        let outer = inner + step;
        let ring = Path::new(|p| {
            p.circle(center, outer);
            if i > 0 {
                p.circle(center, inner);
            }
        });
        let opacity = peak * (1.0 - (inner + step * 0.5) / radius);
        frame.fill(
            &ring,
            Fill {
                style: alpha(color, opacity).into(),
                rule: fill::Rule::EvenOdd,
            },
        );
    }
}
