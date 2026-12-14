//! Smooth mouse-wheel scrolling for every scrollable in the window.
//!
//! iced's `scrollable` jumps a whole wheel notch (60 px) at once. This root widget catches
//! wheel "lines", then feeds the same distance to the content as small pixel steps, one per
//! frame, with an ease-out: every scrollable, nested ones included, scrolls smoothly without
//! knowing about it. Touchpads already send pixels and pass through untouched.

use std::time::Duration;

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, tree};
use iced::advanced::{Clipboard, Shell, Widget, overlay, renderer};
use iced::time::Instant;
use iced::{
    Element, Event, Length, Point, Rectangle, Size, Theme, Vector, keyboard, mouse, window,
};

use super::Message;
use super::anim::{self, ease_out_cubic};

/// iced scrolls this many pixels per wheel line.
const LINE: f32 = 60.0;
/// How long one wheel notch glides, in milliseconds.
const GLIDE_MS: u64 = 220;

pub fn lines_to_pixels(x: f32, y: f32) -> Vector {
    Vector::new(x * LINE, y * LINE)
}

/// The distance still to scroll and how far into it the eased glide is.
#[derive(Debug, Clone)]
pub struct Glide {
    total: Vector,
    applied: Vector,
    start: Instant,
    duration: Duration,
    done: bool,
}

impl Glide {
    pub fn new(duration: Duration) -> Self {
        Self {
            total: Vector::ZERO,
            applied: Vector::ZERO,
            start: Instant::now(),
            duration,
            done: true,
        }
    }

    /// Adds a wheel notch: the rest of the old glide plus `pixels`, eased again from now.
    pub fn push(&mut self, pixels: Vector, now: Instant) {
        let rest = if self.done {
            Vector::ZERO
        } else {
            self.total - self.applied
        };
        self.total = rest + pixels;
        self.applied = Vector::ZERO;
        self.start = now;
        self.done = false;
    }

    /// The pixels to scroll since the previous step.
    pub fn step(&mut self, now: Instant) -> Vector {
        if self.done {
            return Vector::ZERO;
        }
        let elapsed = now.saturating_duration_since(self.start);
        let p = if self.duration.is_zero() {
            1.0
        } else {
            elapsed.as_secs_f32() / self.duration.as_secs_f32()
        };
        let want = self.total * ease_out_cubic(p);
        let delta = want - self.applied;
        self.applied = want;
        if p >= 1.0 {
            self.done = true;
        }
        delta
    }

    pub fn is_done(&self) -> bool {
        self.done
    }
}

/// Wraps the whole window content.
pub fn wrap<'a>(content: Element<'a, Message>) -> Element<'a, Message> {
    Element::new(SmoothScroll { content })
}

struct SmoothScroll<'a> {
    content: Element<'a, Message>,
}

struct State {
    glide: Glide,
    /// Where the wheel turned: the steps go to the scrollable that was under the mouse.
    at: Point,
    shift: bool,
}

impl Widget<Message, Theme, iced::Renderer> for SmoothScroll<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<State>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(State {
            glide: Glide::new(Duration::from_millis(GLIDE_MS)),
            at: Point::ORIGIN,
            shift: false,
        })
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(&self.content)]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[&self.content]);
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &iced::Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let state = tree.state.downcast_mut::<State>();
        match event {
            Event::Keyboard(keyboard::Event::ModifiersChanged(modifiers)) => {
                state.shift = modifiers.shift();
            }
            Event::Mouse(mouse::Event::WheelScrolled {
                delta: mouse::ScrollDelta::Lines { x, y },
            }) if !shell.is_event_captured() && !state.shift && !anim::reduced_motion() => {
                if let Some(at) = cursor.position() {
                    let now = Instant::now();
                    state.glide.push(lines_to_pixels(*x, *y), now);
                    state.at = at;
                    shell.capture_event();
                    shell.request_redraw();
                    return;
                }
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => state.at = *position,
            _ => {}
        }
        // The real event first: a captured synthetic wheel must not hide the redraw from others.
        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        let state = tree.state.downcast_mut::<State>();
        if let Event::Window(window::Event::RedrawRequested(now)) = event
            && !state.glide.is_done()
        {
            let step = state.glide.step(*now);
            if !state.glide.is_done() {
                shell.request_redraw();
            }
            if step != Vector::ZERO {
                // Scroll where the mouse is now, so hover states do not flip between two places.
                let at = mouse::Cursor::Available(cursor.position().unwrap_or(state.at));
                let wheel = Event::Mouse(mouse::Event::WheelScrolled {
                    delta: mouse::ScrollDelta::Pixels {
                        x: step.x,
                        y: step.y,
                    },
                });
                // Its own shell: whatever captures it stays local to this step.
                let mut messages = Vec::new();
                let mut local = Shell::new(&mut messages);
                self.content.as_widget_mut().update(
                    &mut tree.children[0],
                    &wheel,
                    layout,
                    at,
                    renderer,
                    clipboard,
                    &mut local,
                    viewport,
                );
                shell.merge(local, std::convert::identity);
            }
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, iced::Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn ms(base: Instant, ms: u64) -> Instant {
        base + Duration::from_millis(ms)
    }

    fn run_out(glide: &mut Glide, base: Instant, from: u64) -> Vector {
        let mut total = Vector::ZERO;
        let mut at = from;
        while !glide.is_done() {
            total += glide.step(ms(base, at));
            at += 16;
            assert!(at < 5_000, "the glide never ends");
        }
        total
    }

    #[test]
    fn glide_accumulates() {
        let base = Instant::now();
        let mut glide = Glide::new(Duration::from_millis(220));
        glide.push(Vector::new(0.0, 60.0), base);
        let first = glide.step(ms(base, 50));
        glide.push(Vector::new(0.0, 60.0), ms(base, 50));
        let rest = run_out(&mut glide, base, 66);
        assert!(
            (first.y + rest.y - 120.0).abs() < 0.5,
            "{}",
            first.y + rest.y
        );
    }

    #[test]
    fn glide_finishes() {
        let base = Instant::now();
        let mut glide = Glide::new(Duration::from_millis(220));
        assert!(glide.is_done());
        glide.push(Vector::new(0.0, -60.0), base);
        assert!(!glide.is_done());
        glide.step(ms(base, 221));
        assert!(glide.is_done());
        assert_eq!(glide.step(ms(base, 300)), Vector::ZERO);
    }

    #[test]
    fn glide_sign() {
        let base = Instant::now();
        let mut glide = Glide::new(Duration::from_millis(220));
        glide.push(lines_to_pixels(0.0, 1.0), base);
        assert!(glide.step(ms(base, 100)).y > 0.0);
        assert_eq!(lines_to_pixels(1.0, -2.0), Vector::new(60.0, -120.0));
    }
}
