//! A select box whose list fades and slides in (iced's `pick_list` menu cannot be animated).

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{Clipboard, Renderer as _, Shell, Widget, overlay, renderer};
use iced::alignment::Vertical;
use iced::widget::text::Wrapping;
use iced::widget::{button, column, container, row, scrollable, text};
use iced::{Element, Event, Length, Padding, Point, Rectangle, Size, Theme, Vector, mouse};

use super::fade::{fade_status, fade_style};
use super::icons::{self, icon};
use super::{Message, theme};

/// Space between the head and its list.
pub const GAP: f32 = 6.0;
/// Opening and closing time, in milliseconds.
pub const MS: u64 = 220;
/// The list keeps this far from the window edges.
const MARGIN: f32 = 8.0;
const MIN_WIDTH: f32 = 180.0;
const MAX_HEIGHT: f32 = 300.0;
/// How far the list slides while it appears.
const SLIDE: f32 = 6.0;

/// Which select box is open; one at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MenuId {
    Sort,
    Microphone,
    SystemAudio,
    Monitor,
    /// "What to record" in the overlay panel.
    OverlaySource,
    /// The microphone in the overlay panel.
    OverlayMic,
}

/// Where the list goes: under the head, or above it when the window has no room below.
pub fn position(head: Rectangle, list: Size, window: Size) -> Point {
    let below = head.y + head.height + GAP;
    let above = head.y - GAP - list.height;
    let fits_below = below + list.height <= window.height - MARGIN;
    let y = if fits_below || above < MARGIN {
        below
    } else {
        above
    };
    let x = head.x.min(window.width - list.width - MARGIN).max(MARGIN);
    Point::new(x, y)
}

/// A select box. `t` is the list's progress (0 hidden, 1 shown); `glass` picks the pill look
/// of the library header, otherwise the full-width field of the settings.
#[allow(clippy::too_many_arguments)]
pub fn view<'a, T>(
    id: MenuId,
    options: Vec<T>,
    selected: T,
    open: bool,
    t: f32,
    on_select: impl Fn(T) -> Message + 'a,
    glass: bool,
) -> Element<'a, Message>
where
    T: ToString + PartialEq + Clone + 'a,
{
    let width = if glass { Length::Shrink } else { Length::Fill };
    let label = container(text(selected.to_string()).wrapping(Wrapping::None))
        .width(width)
        .clip(true);
    let chevron = if open {
        icons::CHEVRON_UP
    } else {
        icons::CHEVRON_DOWN
    };
    let padding = if glass {
        Padding::from([10, 16])
    } else {
        Padding::from([12, 14])
    };
    let head = button(
        row![label, icon(chevron, 14.0, theme::SOFT)]
            .spacing(10)
            .align_y(Vertical::Center),
    )
    .width(width)
    .padding(padding)
    .style(theme::select_head(glass, open))
    .on_press(Message::ToggleMenu(id));

    let menu = (t > 0.01).then(|| {
        let items = options.into_iter().map(|option| {
            let chosen = option == selected;
            let label = text(option.to_string()).wrapping(Wrapping::None);
            // A closing list answers no clicks.
            let pick = open.then(|| Message::MenuPick(Box::new(on_select(option))));
            button(label)
                .width(Length::Fill)
                .padding([9, 14])
                .style(fade_status(theme::menu_item(chosen), t))
                .on_press_maybe(pick)
                .into()
        });
        container(
            scrollable(column(items).spacing(2))
                .spacing(4)
                .style(fade_status(theme::scroll, t)),
        )
        .padding(6)
        .width(Length::Fill)
        .max_height(MAX_HEIGHT)
        .style(fade_style(theme::menu_panel, t))
        .into()
    });

    Element::new(Dropdown {
        head: head.into(),
        menu,
        open,
        t,
    })
}

struct Dropdown<'a> {
    head: Element<'a, Message>,
    menu: Option<Element<'a, Message>>,
    open: bool,
    t: f32,
}

impl Widget<Message, Theme, iced::Renderer> for Dropdown<'_> {
    fn children(&self) -> Vec<Tree> {
        let mut trees = vec![Tree::new(&self.head)];
        if let Some(menu) = &self.menu {
            trees.push(Tree::new(menu));
        }
        trees
    }

    fn diff(&self, tree: &mut Tree) {
        match &self.menu {
            Some(menu) => tree.diff_children(&[&self.head, menu]),
            None => tree.diff_children(&[&self.head]),
        }
    }

    fn size(&self) -> Size<Length> {
        self.head.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.head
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
        self.head.as_widget().draw(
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
        self.head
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
        self.head.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        self.head.as_widget().mouse_interaction(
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
        _renderer: &iced::Renderer,
        _viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, Theme, iced::Renderer>> {
        let menu = self.menu.as_mut()?;
        let tree = tree.children.get_mut(1)?;
        Some(overlay::Element::new(Box::new(List {
            content: menu,
            tree,
            head: layout.bounds() + translation,
            open: self.open,
            t: self.t,
            above: false,
        })))
    }
}

struct List<'a, 'b> {
    content: &'b mut Element<'a, Message>,
    tree: &'b mut Tree,
    head: Rectangle,
    open: bool,
    t: f32,
    above: bool,
}

impl overlay::Overlay<Message, Theme, iced::Renderer> for List<'_, '_> {
    fn layout(&mut self, renderer: &iced::Renderer, bounds: Size) -> layout::Node {
        let width = self.head.width.max(MIN_WIDTH);
        let limits = layout::Limits::new(
            Size::new(width, 0.0),
            Size::new(width, MAX_HEIGHT.min(bounds.height)),
        );
        let node = self
            .content
            .as_widget_mut()
            .layout(self.tree, renderer, &limits);
        let at = position(self.head, node.size(), bounds);
        self.above = at.y < self.head.y;
        node.move_to(at)
    }

    fn draw(
        &self,
        renderer: &mut iced::Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
    ) {
        // The list slides away from the head as it appears.
        let slide = SLIDE * (1.0 - self.t) * if self.above { 1.0 } else { -1.0 };
        let bounds = layout.bounds();
        renderer.with_translation(Vector::new(0.0, slide), |renderer| {
            self.content
                .as_widget()
                .draw(self.tree, renderer, theme, style, layout, cursor, &bounds);
        });
    }

    fn update(
        &mut self,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
    ) {
        let bounds = layout.bounds();
        self.content.as_widget_mut().update(
            self.tree, event, layout, cursor, renderer, clipboard, shell, &bounds,
        );
        let over_list = cursor.is_over(bounds);
        match event {
            Event::Mouse(mouse::Event::ButtonPressed(_)) => {
                if over_list {
                    shell.capture_event();
                } else if self.open && !cursor.is_over(self.head) {
                    // A click elsewhere closes the list and still reaches what is under it;
                    // the head itself toggles the list on its own.
                    shell.publish(Message::CloseMenu);
                }
            }
            Event::Mouse(mouse::Event::WheelScrolled { .. }) if over_list => {
                shell.capture_event();
            }
            _ => {}
        }
    }

    fn mouse_interaction(
        &self,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
    ) -> mouse::Interaction {
        let bounds = layout.bounds();
        self.content
            .as_widget()
            .mouse_interaction(self.tree, layout, cursor, &bounds, renderer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::{Point, Rectangle, Size};

    #[test]
    fn list_opens_below_the_head() {
        let head = Rectangle::new(Point::new(100.0, 50.0), Size::new(200.0, 40.0));
        let at = position(head, Size::new(200.0, 150.0), Size::new(1000.0, 800.0));
        assert_eq!(at, Point::new(100.0, 96.0));
    }

    #[test]
    fn list_flips_above_without_room_below() {
        let head = Rectangle::new(Point::new(100.0, 700.0), Size::new(200.0, 40.0));
        let at = position(head, Size::new(200.0, 150.0), Size::new(1000.0, 800.0));
        assert_eq!(at, Point::new(100.0, 700.0 - 6.0 - 150.0));
    }

    #[test]
    fn list_stays_inside_the_window_horizontally() {
        let head = Rectangle::new(Point::new(900.0, 50.0), Size::new(80.0, 40.0));
        let at = position(head, Size::new(180.0, 100.0), Size::new(1000.0, 800.0));
        assert_eq!(at.x, 1000.0 - 180.0 - 8.0);
    }
}
