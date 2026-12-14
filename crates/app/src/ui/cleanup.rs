//! "Очистить место" window: the oldest files are pre-selected so the library fits the limit.

use std::collections::HashSet;

use iced::font::Weight;
use iced::widget::{
    Space, button, column, container, image, mouse_area, opaque, row, scrollable, space, text,
};
use iced::{Alignment, ContentFit, Element, Length};
use library::query::{cleanup_plan, total_size};
use library::{Item, ItemId};

use super::icons::{self, icon};
use super::library::local_time;
use super::theme::{self, DIM, SOFT};
use super::widgets::caption;
use super::{App, Message, strings};

const GIB: u64 = 1024 * 1024 * 1024;

/// The storage limit in bytes.
pub fn limit_bytes(limit_gb: u32) -> u64 {
    u64::from(limit_gb) * GIB
}

/// Which files the user has ticked in the window.
#[derive(Debug, Clone, Default)]
pub struct Cleanup {
    pub selected: HashSet<ItemId>,
}

impl Cleanup {
    pub fn new(items: &[Item], limit: u64) -> Self {
        Self {
            selected: cleanup_plan(items, limit).into_iter().collect(),
        }
    }

    pub fn toggle(&mut self, id: ItemId) {
        if !self.selected.remove(&id) {
            self.selected.insert(id);
        }
    }

    /// Ticked files that are still in the library, oldest first.
    pub fn chosen<'a>(&self, items: &'a [Item]) -> Vec<&'a Item> {
        oldest_first(items)
            .into_iter()
            .filter(|i| self.selected.contains(&i.id))
            .collect()
    }

    pub fn freed(&self, items: &[Item]) -> u64 {
        self.chosen(items).iter().map(|i| i.size).sum()
    }
}

fn oldest_first(items: &[Item]) -> Vec<&Item> {
    let mut sorted: Vec<&Item> = items.iter().collect();
    sorted.sort_by_key(|i| (i.created_ms, i.id));
    sorted
}

/// Files sent to the recycle bin together; one toast when all of them answered.
#[derive(Debug, Clone, Default)]
pub struct Batch {
    pending: HashSet<ItemId>,
    pub done: Vec<ItemId>,
    pub freed: u64,
}

impl Batch {
    pub fn new(ids: impl IntoIterator<Item = ItemId>) -> Self {
        Self {
            pending: ids.into_iter().collect(),
            ..Self::default()
        }
    }

    /// Records a trashed file; `false` when it was not part of this batch.
    pub fn trashed(&mut self, item: &Item) -> bool {
        let ours = self.pending.remove(&item.id);
        if ours {
            self.done.push(item.id);
            self.freed += item.size;
        }
        ours
    }

    /// Records a file that could not be trashed; `false` when it was not ours.
    pub fn failed(&mut self, id: ItemId) -> bool {
        self.pending.remove(&id)
    }

    pub fn finished(&self) -> bool {
        self.pending.is_empty()
    }
}

/// The modal window over the whole app.
pub fn view<'a>(app: &'a App, cleanup: &'a Cleanup) -> Element<'a, Message> {
    let items = &app.items;
    let chosen = cleanup.chosen(items);
    let freed = cleanup.freed(items);
    let count = chosen.len();

    let body: Element<'a, Message> = if items.is_empty() {
        caption(strings::CLEAN_EMPTY)
    } else {
        let rows = oldest_first(items)
            .into_iter()
            .map(|item| file_row(item, cleanup.selected.contains(&item.id)));
        scrollable(column(rows).spacing(2))
            .spacing(6)
            .style(theme::scroll)
            .height(Length::Fill)
            .into()
    };

    let buttons = row![
        space().width(Length::Fill),
        button(text(strings::CANCEL).font(theme::font(Weight::Medium)))
            .height(40)
            .padding([10, 18])
            .style(theme::outline)
            .on_press(Message::CleanupCancel),
        button(text(strings::clean_confirm(count)).font(theme::font(Weight::Semibold)))
            .height(40)
            .padding([10, 18])
            .style(theme::primary)
            .on_press_maybe((count > 0).then_some(Message::CleanupConfirm)),
    ]
    .spacing(10);

    let panel = container(
        column![
            text(strings::CLEAN_TITLE).size(22),
            text(strings::clean_summary(
                total_size(items),
                app.settings.storage.limit_gb,
                freed
            ))
            .color(SOFT),
            caption(strings::CLEAN_HINT),
            body,
            buttons,
        ]
        .spacing(14),
    )
    .padding(24)
    .width(Length::Fill)
    .max_width(640)
    .height(Length::Fill)
    .max_height(720)
    .style(theme::drawer);

    let scrim = mouse_area(
        container(Space::new())
            .width(Length::Fill)
            .height(Length::Fill)
            .style(theme::fill(theme::alpha(theme::INK, 0.55), 0.0)),
    )
    .on_press(Message::CleanupCancel);
    let centered = container(opaque(panel))
        .padding(40)
        .center_x(Length::Fill)
        .center_y(Length::Fill);
    iced::widget::stack![scrim, centered].into()
}

fn file_row(item: &Item, on: bool) -> Element<'_, Message> {
    let check = container(if on {
        Element::from(icon(icons::CHECK, 14.0, theme::INK))
    } else {
        Space::new().into()
    })
    .center_x(22)
    .center_y(22)
    .style(theme::check_box(on));

    let thumb: Element<'_, Message> = match &item.thumb {
        Some(path) => image(image::Handle::from_path(path))
            .content_fit(ContentFit::Cover)
            .width(64)
            .height(36)
            .border_radius(8.0)
            .into(),
        None => container(Space::new())
            .width(64)
            .height(36)
            .style(theme::fill(theme::LINE, 8.0))
            .into(),
    };

    let mut title = row![text(&item.title).wrapping(text::Wrapping::None)]
        .spacing(6)
        .align_y(Alignment::Center);
    if item.favorite {
        title = title.push(icon(icons::STAR_FILLED, 12.0, SOFT));
    }
    let info = column![
        container(title).clip(true),
        text(format!(
            "{} · {}",
            strings::when(chrono::Local::now(), local_time(item.created_ms)),
            strings::size(item.size)
        ))
        .size(12)
        .color(DIM),
    ]
    .spacing(2)
    .width(Length::Fill);

    button(
        row![check, thumb, info]
            .spacing(14)
            .align_y(Alignment::Center),
    )
    .width(Length::Fill)
    .padding([8, 10])
    .style(theme::tag_item(on))
    .on_press(Message::CleanupToggle(item.id))
    .into()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use library::Kind;

    fn item(id: i64, size: u64, favorite: bool) -> Item {
        Item {
            id,
            path: PathBuf::from(format!("C:/c/{id}.mp4")),
            kind: Kind::Video,
            title: format!("Clip {id}"),
            description: String::new(),
            tags: Vec::new(),
            favorite,
            duration_ms: None,
            width: 0,
            height: 0,
            size,
            modified_ms: id,
            created_ms: id,
            thumb: None,
            glow: None,
        }
    }

    #[test]
    fn toggling_changes_what_is_freed() {
        let items = [item(1, 10, false), item(2, 20, true), item(3, 30, false)];
        let mut cleanup = Cleanup::new(&items, 45);
        assert_eq!(cleanup.freed(&items), 10 + 30);
        cleanup.toggle(3);
        cleanup.toggle(2);
        assert_eq!(cleanup.freed(&items), 10 + 20);
    }

    #[test]
    fn files_gone_meanwhile_are_not_counted() {
        let items = [item(1, 10, false), item(2, 20, false)];
        let cleanup = Cleanup::new(&items, 0);
        assert_eq!(cleanup.freed(&items[1..]), 20);
    }

    #[test]
    fn batch_finishes_when_every_file_answered() {
        let a = item(1, 10, false);
        let mut batch = Batch::new([1, 2]);
        assert!(batch.trashed(&a));
        assert!(!batch.trashed(&item(9, 5, false)));
        assert!(!batch.finished());
        assert!(batch.failed(2));
        assert!(batch.finished());
        assert_eq!((batch.done.as_slice(), batch.freed), (&[1][..], 10));
    }

    #[test]
    fn limit_in_bytes() {
        assert_eq!(limit_bytes(1), 1_073_741_824);
    }
}
