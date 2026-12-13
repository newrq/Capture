//! Filtering, search and sorting of the library grid.

use std::cmp::Reverse;
use std::collections::HashMap;

use crate::{Item, Kind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KindFilter {
    All,
    Video,
    Screenshots,
    Favorites,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Newest,
    Oldest,
    Size,
    Duration,
}

#[derive(Debug, Clone, Copy)]
pub struct Query<'a> {
    pub kind: KindFilter,
    pub tag: Option<&'a str>,
    pub search: &'a str,
    pub sort: Sort,
}

/// Items that pass the filters, in the chosen order. Search looks at titles and tags.
pub fn select<'a>(items: &'a [Item], q: &Query<'_>) -> Vec<&'a Item> {
    let needle = q.search.trim().to_lowercase();
    let mut picked: Vec<&Item> = items
        .iter()
        .filter(|item| match q.kind {
            KindFilter::All => true,
            KindFilter::Video => item.kind == Kind::Video,
            KindFilter::Screenshots => item.kind == Kind::Screenshot,
            KindFilter::Favorites => item.favorite,
        })
        .filter(|item| q.tag.is_none_or(|tag| item.tags.iter().any(|t| t == tag)))
        .filter(|item| {
            needle.is_empty()
                || item.title.to_lowercase().contains(&needle)
                || item.tags.iter().any(|t| t.to_lowercase().contains(&needle))
        })
        .collect();

    let newest = |item: &&Item| Reverse((item.created_ms, item.id));
    match q.sort {
        Sort::Newest => picked.sort_by_key(newest),
        Sort::Oldest => picked.sort_by_key(|item| (item.created_ms, item.id)),
        Sort::Size => picked.sort_by_key(|item| (Reverse(item.size), newest(item))),
        // Items without a length (screenshots) go last.
        Sort::Duration => picked.sort_by_key(|item| {
            (
                item.duration_ms.is_none(),
                Reverse(item.duration_ms),
                newest(item),
            )
        }),
    }
    picked
}

/// Every tag with the number of items that carry it: most used first, then by name.
pub fn tag_counts(items: &[Item]) -> Vec<(String, usize)> {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for tag in items.iter().flat_map(|item| &item.tags) {
        *counts.entry(tag).or_default() += 1;
    }
    let mut list: Vec<(String, usize)> = counts
        .into_iter()
        .map(|(tag, n)| (tag.to_owned(), n))
        .collect();
    list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    list
}

/// Bytes taken by the items on disk.
pub fn total_size(items: &[Item]) -> u64 {
    items.iter().map(|item| item.size).sum()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::{Item, Kind};

    fn item(id: i64, title: &str, kind: Kind, tags: &[&str]) -> Item {
        Item {
            id,
            path: PathBuf::from(format!("C:/c/{id}.mp4")),
            kind,
            title: title.to_owned(),
            description: String::new(),
            tags: tags.iter().map(|t| (*t).to_owned()).collect(),
            favorite: false,
            duration_ms: (kind == Kind::Video).then_some(id as u64 * 1000),
            width: 0,
            height: 0,
            size: id as u64 * 10,
            modified_ms: id * 100,
            created_ms: id * 100,
            thumb: None,
            glow: None,
        }
    }

    fn sample() -> Vec<Item> {
        let mut fav = item(3, "Финальный круг", Kind::Video, &["рейтинг"]);
        fav.favorite = true;
        vec![
            item(1, "Эйс на точке B", Kind::Video, &["клатч", "рейтинг"]),
            item(2, "Закат над картой", Kind::Screenshot, &["клатч"]),
            fav,
            item(4, "Баг с физикой", Kind::Video, &["смешное", "клатч"]),
            item(5, "Новый скин", Kind::Screenshot, &["смешное"]),
        ]
    }

    fn query(kind: KindFilter, tag: Option<&str>, search: &str, sort: Sort) -> Vec<i64> {
        let items = sample();
        let q = Query {
            kind,
            tag,
            search,
            sort,
        };
        select(&items, &q).iter().map(|i| i.id).collect()
    }

    #[test]
    fn search_matches_title_and_tags_case_insensitive() {
        assert_eq!(query(KindFilter::All, None, "эйс", Sort::Oldest), [1]);
        assert_eq!(
            query(KindFilter::All, None, "КЛАТЧ", Sort::Oldest),
            [1, 2, 4]
        );
        assert_eq!(query(KindFilter::All, None, "  ", Sort::Oldest).len(), 5);
    }

    #[test]
    fn favorites_filter() {
        assert_eq!(query(KindFilter::Favorites, None, "", Sort::Oldest), [3]);
    }

    #[test]
    fn video_filter() {
        assert_eq!(query(KindFilter::Video, None, "", Sort::Oldest), [1, 3, 4]);
        assert_eq!(
            query(KindFilter::Screenshots, None, "", Sort::Oldest),
            [2, 5]
        );
    }

    #[test]
    fn tag_filter() {
        assert_eq!(
            query(KindFilter::All, Some("смешное"), "", Sort::Oldest),
            [4, 5]
        );
        assert_eq!(
            query(KindFilter::Video, Some("смешное"), "", Sort::Oldest),
            [4]
        );
    }

    #[test]
    fn sorts_by_date_and_size() {
        assert_eq!(
            query(KindFilter::All, None, "", Sort::Newest),
            [5, 4, 3, 2, 1]
        );
        assert_eq!(
            query(KindFilter::All, None, "", Sort::Size),
            [5, 4, 3, 2, 1]
        );
    }

    #[test]
    fn sort_by_duration_puts_screenshots_last() {
        assert_eq!(
            query(KindFilter::All, None, "", Sort::Duration),
            [4, 3, 1, 5, 2]
        );
    }

    #[test]
    fn newest_uses_created_then_id() {
        let mut items = sample();
        for i in &mut items {
            i.created_ms = 0;
        }
        let q = Query {
            kind: KindFilter::All,
            tag: None,
            search: "",
            sort: Sort::Newest,
        };
        let ids: Vec<i64> = select(&items, &q).iter().map(|i| i.id).collect();
        assert_eq!(ids, [5, 4, 3, 2, 1]);
    }

    #[test]
    fn tag_counts_order() {
        assert_eq!(
            tag_counts(&sample()),
            [
                ("клатч".to_owned(), 3),
                ("рейтинг".to_owned(), 2),
                ("смешное".to_owned(), 2),
            ]
        );
    }

    #[test]
    fn total_size_sums_items() {
        assert_eq!(total_size(&sample()), 150);
    }
}
