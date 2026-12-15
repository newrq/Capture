//! Bridge between the library worker thread and the UI: subscription, item list updates.

use std::hash::{Hash, Hasher};

use iced::Color;
use iced::futures::channel::mpsc;
use iced::futures::{SinkExt, Stream, StreamExt};
use kuroclip_core::{AppPaths, Settings};
use library::{Config, Event, Item, ItemId, ScanRoots};

use super::Message;

/// What the subscription needs to start the worker. Only the data paths identify it,
/// so changing the clip folders does not restart the worker (they go as `SetRoots`).
pub struct Boot(pub Config);

impl Hash for Boot {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.db_path.hash(state);
        self.0.thumbs_dir.hash(state);
    }
}

pub fn boot(paths: &AppPaths, settings: &Settings) -> Boot {
    Boot(Config {
        db_path: paths.config_dir.join("library.db"),
        thumbs_dir: paths.local_dir.join("thumbs"),
        roots: roots(settings),
    })
}

/// Folders the library scans. The buffer and Discord exports never show up in it.
pub fn roots(settings: &Settings) -> ScanRoots {
    let storage = &settings.storage;
    ScanRoots {
        clips: storage.clips_dir.clone(),
        screenshots: storage.screenshots_dir.clone(),
        exclude: vec![storage.buffer_dir.clone(), storage.discord_dir.clone()],
    }
}

/// Starts the worker and forwards its events as messages.
pub fn stream(boot: &Boot) -> impl Stream<Item = Message> + use<> {
    let config = boot.0.clone();
    iced::stream::channel(64, async move |mut output| {
        let (tx, mut rx) = mpsc::unbounded();
        match library::spawn(config, move |event| {
            let _ = tx.unbounded_send(event);
        }) {
            Ok(handle) => {
                let _ = output.send(Message::LibraryReady(handle)).await;
            }
            Err(err) => {
                tracing::error!(error = %err, "the library could not start");
                return;
            }
        }
        while let Some(event) = rx.next().await {
            if output.send(Message::Library(event)).await.is_err() {
                break;
            }
        }
    })
}

/// Applies a worker event to the item list. Returns the item that was trashed, if any.
pub fn apply(items: &mut Vec<Item>, event: &Event) -> Option<Item> {
    match event {
        Event::Snapshot(all) => *items = all.clone(),
        Event::Upserted(item) => match items.iter_mut().find(|i| i.id == item.id) {
            Some(slot) => *slot = item.clone(),
            None => items.push(item.clone()),
        },
        Event::Removed(id) => items.retain(|i| i.id != *id),
        Event::Trashed(item) => {
            items.retain(|i| i.id != item.id);
            return Some(item.clone());
        }
        Event::TrashFailed(..) | Event::RestoreFailed(..) | Event::Error(_) => {}
    }
    None
}

/// The two background glow colors of an item.
pub fn glow(item: &Item) -> Option<[Color; 2]> {
    item.glow.map(|[a, b]| {
        [
            Color::from_rgb8(a[0], a[1], a[2]),
            Color::from_rgb8(b[0], b[1], b[2]),
        ]
    })
}

pub fn find(items: &[Item], id: ItemId) -> Option<&Item> {
    items.iter().find(|i| i.id == id)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use library::Kind;

    use super::*;

    fn item(id: ItemId) -> Item {
        Item {
            id,
            path: PathBuf::from(format!("C:/c/{id}.mp4")),
            kind: Kind::Video,
            title: id.to_string(),
            description: String::new(),
            tags: Vec::new(),
            favorite: false,
            duration_ms: None,
            width: 0,
            height: 0,
            size: 1,
            modified_ms: 0,
            created_ms: 0,
            thumb: None,
            glow: None,
        }
    }

    #[test]
    fn events_update_the_list() {
        let mut items = Vec::new();
        apply(&mut items, &Event::Snapshot(vec![item(1), item(2)]));
        let mut changed = item(2);
        changed.title = "new".into();
        apply(&mut items, &Event::Upserted(changed));
        apply(&mut items, &Event::Upserted(item(3)));
        apply(&mut items, &Event::Removed(1));
        let trashed = apply(&mut items, &Event::Trashed(item(3)));
        assert_eq!(trashed.map(|i| i.id), Some(3));
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].title, "new");
    }
}
