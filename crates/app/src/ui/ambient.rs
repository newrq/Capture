//! Soft background glow behind the glass panels. It takes the colors of the active clip.

use iced::mouse;
use iced::widget::canvas::{self, Cache, Fill, Frame, Geometry, Path, fill};
use iced::{Color, Point, Rectangle, Renderer, Size, Theme, Vector};

use super::theme::{INK, alpha};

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
            let window = frame.size();
            // The window background is painted by iced under the canvas.
            for (center, radius, color, peak) in blobs(window) {
                blob(frame, center, radius, self.colors[color], peak);
            }
        });
        vec![geometry]
    }
}

/// The glow layout for a window: center, radius, color index and peak opacity of each blob.
pub fn blobs(window: Size) -> [(Point, f32, usize, f32); 3] {
    let (w, h) = (window.width, window.height);
    let span = w.max(h);
    [
        (Point::new(w * 0.24, h * 0.16), span * 0.42, 0, 0.40),
        (Point::new(w * 0.82, h * 0.84), span * 0.44, 1, 0.45),
        (Point::new(w * 0.66, h * 0.18), span * 0.24, 0, 0.18),
    ]
}

/// Paints the window background and its glow into `frame`, as seen from `origin` (the frame's
/// top-left corner in window coordinates), at the given opacity.
pub fn paint(frame: &mut Frame, window: Size, origin: Vector, colors: [Color; 2], opacity: f32) {
    let size = frame.size();
    frame.fill_rectangle(Point::ORIGIN, size, alpha(INK, opacity));
    for (center, radius, color, peak) in blobs(window) {
        blob(
            frame,
            center - origin,
            radius,
            colors[color],
            peak * opacity,
        );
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
#[cfg(test)]
mod tests {
    use super::*;
    use iced::Size;

    #[test]
    fn blobs_scale_with_window() {
        let [a, b, c] = blobs(Size::new(1000.0, 500.0));
        assert_eq!(a.0, Point::new(240.0, 80.0));
        assert_eq!(a.1, 420.0);
        assert_eq!((a.2, a.3), (0, 0.40));
        assert_eq!(b.0, Point::new(820.0, 420.0));
        assert_eq!(b.1, 440.0);
        assert_eq!((b.2, b.3), (1, 0.45));
        assert_eq!(c.0, Point::new(660.0, 90.0));
        assert_eq!(c.1, 240.0);
        assert_eq!((c.2, c.3), (0, 0.18));
    }
}
