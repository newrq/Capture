//! Library screen: header with search and capture buttons, filters and the clip grid.

use std::f32::consts::PI;

use super::dropdown::MenuId;
use super::fade::{Fade, fade_status, fade_style};
use super::icons::{self, icon};
use super::theme::{self, DIM, INK, LINE, MUTED, SOFT, mix, white};
use super::widgets::caption;
use super::{AnimKey, App, Filter, Message, SortOrder, feed, strings};
use iced::font::Weight;
use iced::gradient::Linear;
use std::collections::HashMap;

use iced::time::Instant;
use iced::widget::text::Wrapping;
use iced::widget::{
    Space, button, column, container, image, mouse_area, responsive, row, scrollable, space, stack,
    text, text_input,
};
use iced::{
    Alignment, Background, Color, ContentFit, Element, Gradient, Length, Padding, Radians, Theme,
};
use library::query::{self, KindFilter, Query, Sort};
use library::{Item, ItemId, Kind};

const CARD_MIN: f32 = 232.0;
const GAP: f32 = 14.0;

pub fn view(app: &App) -> Element<'_, Message> {
    if let Some(item) = app.shown_viewer().and_then(|id| feed::find(&app.items, id)) {
        return super::viewer::view(app, item);
    }
    let fit = HeaderFit::for_window(app.window_width);
    column![
        window_bar(),
        header(app, fit),
        filter_bar(app, fit),
        grid_layer(app)
    ]
    .spacing(16)
    .width(Length::Fill)
    .into()
}

/// Height of the window button strip at the top of every screen.
pub const WINDOW_BAR_HEIGHT: f32 = 32.0;

/// Drag area with the window buttons; shared by every screen.
pub fn window_bar<'a>() -> Element<'a, Message> {
    let control = |glyph, msg, close| {
        button(container(icon(glyph, 12.0, SOFT)).center(Length::Fill))
            .width(44)
            .height(WINDOW_BAR_HEIGHT)
            .padding(0)
            .style(theme::window_control(close))
            .on_press(msg)
    };
    row![
        mouse_area(space().width(Length::Fill).height(WINDOW_BAR_HEIGHT))
            .on_press(Message::DragWindow)
            .on_double_click(Message::ToggleMaximize),
        control(icons::MINIMIZE, Message::Minimize, false),
        control(icons::MAXIMIZE, Message::ToggleMaximize, false),
        control(icons::CLOSE, Message::Close, true),
    ]
    .spacing(2)
    .into()
}

fn key_badge<'a>(label: &'a str, bg: Color, fg: Color) -> Element<'a, Message> {
    container(text(label).size(12).color(fg))
        .padding([3, 9])
        .style(theme::fill(bg, theme::PILL))
        .into()
}

/// Centers button content vertically inside a fixed-height button.
fn centered<'a>(content: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    container(content).center_y(Length::Fill).into()
}

/// How much of the header fits next to the title at the current window width.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HeaderFit {
    /// Everything as in the mockup.
    Full,
    /// "Превью со звуком" shows only its icon.
    Compact,
    /// Also no hotkey badges; the search field moves to the filter row.
    Narrow,
}

impl HeaderFit {
    pub fn for_window(width: f32) -> Self {
        if width >= 1400.0 {
            Self::Full
        } else if width >= 1300.0 {
            Self::Compact
        } else {
            Self::Narrow
        }
    }
}

fn search_field(app: &App) -> iced::widget::Container<'_, Message> {
    container(
        row![
            icon(icons::SEARCH, 16.0, DIM),
            text_input(strings::search_placeholder(), &app.search)
                .on_input(Message::Search)
                .padding(0)
                .size(14)
                .style(theme::bare_input),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .padding([0, 16])
    .center_y(44)
    .style(theme::glass(theme::PILL))
}

fn header(app: &App, fit: HeaderFit) -> Element<'_, Message> {
    let videos = app.items.iter().filter(|c| c.kind == Kind::Video).count();
    let shots = app.items.len() - videos;
    let title = column![
        text(strings::library_title())
            .size(44)
            .font(theme::font(Weight::Light))
            .line_height(1.05),
        text(strings::library_count(videos, shots)).color(DIM),
    ]
    .spacing(6);

    // Right-aligned in the free space; in a narrow window it lives in the filter row.
    let search: Element<'_, Message> = if fit == HeaderFit::Narrow {
        space().width(Length::Fill).into()
    } else {
        container(search_field(app).width(Length::Fill).max_width(240))
            .width(Length::Fill)
            .align_x(iced::alignment::Horizontal::Right)
            .into()
    };

    let sound_on = app.settings.general.preview_sound;
    let sound_icon = icon(
        if sound_on {
            icons::SOUND_ON
        } else {
            icons::SOUND_OFF
        },
        18.0,
        theme::WHITE,
    );
    let sound_label = if sound_on {
        strings::preview_sound_on()
    } else {
        strings::preview_sound_off()
    };
    let sound_content: Element<'_, Message> = if fit == HeaderFit::Full {
        row![sound_icon, text(sound_label)]
            .spacing(10)
            .align_y(Alignment::Center)
            .into()
    } else {
        sound_icon.into()
    };
    let sound = button(sound_content)
        .height(44)
        .padding([12, 18])
        .style(theme::glass_button)
        .on_press(Message::Toggle(super::Toggle::PreviewSound));

    // Without a hotkey badge the text needs the same room on both sides.
    let end_pad = if fit == HeaderFit::Narrow { 16.0 } else { 8.0 };
    let recording = app.recording.as_ref();
    let rec_t = app
        .anims
        .t(AnimKey::Recording, recording.is_some(), app.now);
    // While recording: the time so far; on a narrow header it stands in for the label.
    let timer = recording.map(|state| {
        let seconds = app.now.saturating_duration_since(state.since).as_secs();
        text(strings::recording_time(seconds))
            .font(theme::font(Weight::Semibold))
            .color(SOFT)
    });
    let label = (recording.is_none() || fit != HeaderFit::Narrow).then(|| {
        text(if recording.is_some() {
            strings::record_stop()
        } else {
            strings::record_start()
        })
        .font(theme::font(Weight::Medium))
    });
    let record = button(centered(
        row![icon(
            if recording.is_some() {
                icons::REC_STOP
            } else {
                icons::REC_IDLE
            },
            14.0,
            theme::WHITE
        )]
        .extend(timer.map(Element::from))
        .extend(label.map(Element::from))
        .extend((fit != HeaderFit::Narrow).then(|| {
            key_badge(
                app.hotkey(super::Hotkey::Record),
                theme::alpha(INK, 0.6),
                SOFT,
            )
        }))
        .spacing(10)
        .align_y(Alignment::Center),
    ))
    .height(44)
    .padding(Padding {
        top: 0.0,
        right: end_pad,
        bottom: 0.0,
        left: 16.0,
    })
    .style(theme::record(rec_t))
    .on_press(Message::ToggleRecording);

    let save = button(centered(
        row![text(strings::save_clip()).font(theme::font(Weight::Semibold)),]
            .extend(
                (fit != HeaderFit::Narrow)
                    .then(|| key_badge(app.hotkey(super::Hotkey::SaveClip), SOFT, LINE)),
            )
            .spacing(10)
            .align_y(Alignment::Center),
    ))
    .height(44)
    .padding(Padding {
        top: 0.0,
        right: end_pad + 2.0,
        bottom: 0.0,
        left: 18.0,
    })
    .style(theme::primary)
    .on_press(Message::SaveClip);

    row![title, search, sound, record, save]
        .spacing(10)
        .align_y(Alignment::End)
        .padding(Padding {
            left: 8.0,
            ..Padding::ZERO
        })
        .into()
}

fn filter_bar(app: &App, fit: HeaderFit) -> Element<'_, Message> {
    let count = |f: Filter| {
        let q = Query {
            kind: kind_filter(f),
            tag: None,
            search: "",
            sort: Sort::Newest,
        };
        query::select(&app.items, &q).len()
    };
    let segments = [
        (Filter::All, strings::filter_all()),
        (Filter::Video, strings::filter_video()),
        (Filter::Screenshots, strings::filter_shots()),
        (Filter::Favorites, strings::filter_fav()),
    ]
    .into_iter()
    .map(|(filter, label)| {
        let t = app
            .anims
            .t(AnimKey::Filter(filter), app.filter == filter, app.now);
        button(
            row![
                text(label).font(theme::font(Weight::Medium)),
                text(count(filter).to_string())
                    .size(12)
                    .color(mix(DIM, MUTED, t)),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .height(36)
        .padding([8, 16])
        .style(theme::segment(t))
        .on_press(Message::Filter(filter))
        .into()
    });
    let group = container(row(segments).spacing(2))
        .padding(4)
        .style(theme::glass(theme::PILL));

    let mut bar = row![group].spacing(10).align_y(Alignment::Center);
    if let Some(tag) = &app.tag {
        bar = bar.push(
            button(
                row![
                    text(format!("{} {tag}", strings::tag_chip())),
                    icon(icons::X_SMALL, 10.0, theme::WHITE)
                ]
                .spacing(10)
                .align_y(Alignment::Center),
            )
            .height(36)
            .padding([8, 14])
            .style(|_: &Theme, _| button::Style {
                background: Some(white(0.1).into()),
                text_color: theme::WHITE,
                border: iced::Border {
                    color: white(0.4),
                    width: 1.0,
                    radius: theme::PILL.into(),
                },
                ..button::Style::default()
            })
            .on_press(Message::ClearTag),
        );
    }
    let mut bar = bar.push(space().width(Length::Fill));
    if fit == HeaderFit::Narrow {
        bar = bar.push(search_field(app).width(220));
    }
    bar.push(app.dropdown(
        MenuId::Sort,
        SortOrder::ALL.to_vec(),
        app.sort,
        Message::Sort,
        true,
    ))
    .into()
}

fn kind_filter(filter: Filter) -> KindFilter {
    match filter {
        Filter::All => KindFilter::All,
        Filter::Video => KindFilter::Video,
        Filter::Screenshots => KindFilter::Screenshots,
        Filter::Favorites => KindFilter::Favorites,
    }
}

fn sort(order: SortOrder) -> Sort {
    match order {
        SortOrder::Newest => Sort::Newest,
        SortOrder::Oldest => Sort::Oldest,
        SortOrder::Size => Sort::Size,
        SortOrder::Duration => Sort::Duration,
    }
}

/// What the grid is filtered and sorted by; a change dips the grid through the background.
#[derive(Debug, Clone, PartialEq)]
pub struct GridKey {
    pub filter: Filter,
    pub sort: SortOrder,
    pub tag: Option<String>,
}

/// Items that pass the filter, tag and search, in the chosen order (as currently shown).
fn visible(app: &App) -> Vec<&Item> {
    let key = app.grid_fx.shown();
    let q = Query {
        kind: kind_filter(key.filter),
        tag: key.tag.as_deref(),
        search: &app.search,
        sort: sort(key.sort),
    };
    query::select(&app.items, &q)
}

pub fn visible_ids(app: &App) -> Vec<ItemId> {
    visible(app).iter().map(|i| i.id).collect()
}

/// Ids in `after` that were not in `before`: cards that should fade in.
pub fn newly_visible(before: &[ItemId], after: &[ItemId]) -> Vec<ItemId> {
    after
        .iter()
        .copied()
        .filter(|id| !before.contains(id))
        .collect()
}

/// Cards deleted from the grid. The file goes to the recycle bin at once; the card stays
/// in the list, fading out, until both its fade has ended and the bin has answered.
#[derive(Debug, Default)]
pub struct Leaving {
    /// When the fade ends, and whether the file is already in the bin.
    cards: HashMap<ItemId, (Instant, bool)>,
}

impl Leaving {
    pub fn start(&mut self, id: ItemId, fade_ends: Instant) {
        self.cards.insert(id, (fade_ends, false));
    }

    pub fn contains(&self, id: ItemId) -> bool {
        self.cards.contains_key(&id)
    }

    pub fn is_empty(&self) -> bool {
        self.cards.is_empty()
    }

    /// The bin took the file. `true`: keep the card in the list until `due` returns it;
    /// `false`: the fade is over (or it was not ours), remove it now.
    pub fn trashed(&mut self, id: ItemId, now: Instant) -> bool {
        match self.cards.get_mut(&id) {
            Some((ends, done)) if now < *ends => {
                *done = true;
                true
            }
            Some(_) => {
                self.cards.remove(&id);
                false
            }
            None => false,
        }
    }

    /// The bin refused the file: the card comes back. `false` when it was not ours.
    pub fn failed(&mut self, id: ItemId) -> bool {
        self.cards.remove(&id).is_some()
    }

    /// Cards whose fade ended after their file went to the bin: remove them from the list.
    pub fn due(&mut self, now: Instant) -> Vec<ItemId> {
        let ids: Vec<ItemId> = self
            .cards
            .iter()
            .filter(|(_, (ends, done))| *done && now >= *ends)
            .map(|(id, _)| *id)
            .collect();
        for id in &ids {
            self.cards.remove(id);
        }
        ids
    }
}

/// The grid, under a veil while the filter, sort or tag changes.
fn grid_layer(app: &App) -> Element<'_, Message> {
    let veil = app.grid_fx.veil(app.now);
    if veil > 0.001 {
        stack![
            grid(app),
            super::veil::view(app.glow_colors(), app.window_size(), app.backdrop(), veil)
        ]
        .into()
    } else {
        grid(app)
    }
}

fn grid(app: &App) -> Element<'_, Message> {
    let clips = visible(app);
    if !app.items_loaded {
        // The worker reads the folders in the background; the window stays responsive.
        return container(
            column![
                text(strings::library_loading()).size(18),
                caption(strings::library_loading_hint()),
            ]
            .spacing(8)
            .align_x(Alignment::Center),
        )
        .center(Length::Fill)
        .into();
    }
    if app.items.is_empty() {
        return container(
            column![
                text(strings::empty_title()).size(18),
                caption(strings::empty_hint(app.hotkey(super::Hotkey::SaveClip))),
            ]
            .spacing(8)
            .align_x(Alignment::Center),
        )
        .center(Length::Fill)
        .into();
    }
    if clips.is_empty() {
        return container(
            column![
                text(strings::nothing_found())
                    .size(20)
                    .font(theme::font(Weight::Light)),
                text(strings::nothing_found_hint()).color(SOFT),
                button(text(strings::reset_filters()).font(theme::font(Weight::Semibold)))
                    .height(44)
                    .padding([12, 20])
                    .style(theme::primary)
                    .on_press(Message::ResetFilters),
            ]
            .spacing(14)
            .align_x(Alignment::Center),
        )
        .center(Length::Fill)
        .into();
    }
    responsive(move |size| {
        let columns = (((size.width + GAP) / (CARD_MIN + GAP)).floor() as usize).max(1);
        let width = (size.width - GAP * (columns - 1) as f32) / columns as f32;
        let row_h = card_height(width) + GAP;
        let total = clips.len().div_ceil(columns);
        // Only the rows in sight (and a few around them) are built: a library of hundreds
        // of clips used to lay out and draw every card on every animation frame.
        let shown = rows_in_sight(app.grid_scroll, size.height, row_h, total);
        let spacer = |rows: usize| space().height(rows as f32 * row_h);
        let mut lines = column![spacer(shown.start)];
        for chunk in clips.chunks(columns).take(shown.end).skip(shown.start) {
            let mut line = row![].spacing(GAP);
            for clip in chunk {
                line = line.push(card(app, clip, width));
            }
            lines = lines.push(container(line).height(row_h));
        }
        lines = lines.push(spacer(total - shown.end));
        scrollable(lines.padding(Padding {
            bottom: 8.0,
            ..Padding::ZERO
        }))
        .spacing(6)
        .on_scroll(|viewport| Message::GridScrolled(viewport.absolute_offset().y))
        .style(theme::scroll)
        .height(Length::Fill)
        .into()
    })
    .into()
}

/// Rows built beyond each edge of the view, so a fast scroll does not show empty space.
const OVERSCAN_ROWS: usize = 2;
/// Height of the title and date lines under a thumbnail.
const INFO_HEIGHT: f32 = 40.0;

/// Height of a card `width` wide: fixed, so rows out of sight can be replaced by space.
fn card_height(width: f32) -> f32 {
    7.0 + thumb_height(width) + 10.0 + INFO_HEIGHT + 12.0
}

fn thumb_height(width: f32) -> f32 {
    (width - 14.0) * 9.0 / 16.0
}

/// The rows of `row_h` pixels (out of `total`) to build when the grid is scrolled `offset`
/// pixels down and shows `view` pixels of it.
fn rows_in_sight(offset: f32, view: f32, row_h: f32, total: usize) -> std::ops::Range<usize> {
    if row_h <= 0.0 || total == 0 {
        return 0..total;
    }
    let first = (offset.max(0.0) / row_h).floor() as usize;
    let last = ((offset.max(0.0) + view.max(0.0)) / row_h).ceil() as usize;
    let start = first.saturating_sub(OVERSCAN_ROWS).min(total);
    let end = (last + OVERSCAN_ROWS).min(total).max(start);
    start..end
}

fn thumb_background(stops: &[(f32, Color)]) -> Background {
    let gradient = stops
        .iter()
        .fold(Linear::new(Radians(PI)), |g, &(at, color)| {
            g.add_stop(at, color)
        });
    Background::Gradient(Gradient::Linear(gradient))
}

fn card<'a>(app: &'a App, clip: &'a Item, width: f32) -> Element<'a, Message> {
    let hovered = app.hover == Some(clip.id);
    let t = app.anims.t(AnimKey::Card(clip.id), hovered, app.now);
    // New cards fade in and rise; deleted ones fade out before they go.
    let appear = app.anims.t(AnimKey::Appear(clip.id), true, app.now);
    let thumb_h = thumb_height(width);

    let preview = app.preview_frame(clip.id);
    let scene: Element<'a, Message> = match &clip.thumb {
        _ if preview.is_some() => super::video::view(
            clip.id.unsigned_abs(),
            preview,
            super::video::Fit::Cover,
            theme::RADIUS_THUMB,
            Length::Fill,
            thumb_h,
        ),
        Some(path) => image(image::Handle::from_path(path))
            .content_fit(ContentFit::Cover)
            .width(Length::Fill)
            .height(thumb_h)
            .border_radius(theme::RADIUS_THUMB)
            .opacity(appear)
            .into(),
        None => {
            let [top, bottom] = feed::glow(clip).unwrap_or([theme::LINE, theme::PANEL]);
            let scene_bg =
                thumb_background(&[(0.0, mix(top, INK, 0.4)), (1.0, mix(bottom, INK, 0.7))]);
            container(Space::new())
                .width(Length::Fill)
                .height(thumb_h)
                .style(move |_: &Theme| {
                    container::Style {
                        background: Some(scene_bg),
                        border: iced::border::rounded(theme::RADIUS_THUMB),
                        ..container::Style::default()
                    }
                    .fade(appear)
                })
                .into()
        }
    };
    let shade_bg = Background::Gradient(Gradient::Linear(
        Linear::new(Radians(PI))
            .add_stop(0.5, Color::TRANSPARENT)
            .add_stop(1.0, Color::from_rgba(0.0, 0.0, 0.0, 0.6)),
    ));
    let shade = container(Space::new())
        .width(Length::Fill)
        .height(thumb_h)
        .style(move |_: &Theme| {
            container::Style {
                background: Some(shade_bg),
                border: iced::border::rounded(theme::RADIUS_THUMB),
                ..container::Style::default()
            }
            .fade(appear)
        });
    let badge_text = match (clip.kind, clip.duration_ms) {
        (Kind::Screenshot, _) => strings::screenshot_badge().to_owned(),
        (Kind::Video, Some(ms)) => strings::duration(ms),
        (Kind::Video, None) => String::new(),
    };
    let badge = container(
        container(
            text(badge_text)
                .size(12)
                .font(theme::font(Weight::Medium))
                .color(theme::WHITE.fade(appear)),
        )
        .padding([2, 8])
        .style(fade_style(theme::badge, appear)),
    )
    .align_right(Length::Fill)
    .align_bottom(thumb_h)
    .padding(8);

    let mut layers = stack![scene, shade, badge];
    let confirming = app.confirm == Some(clip.id);
    let leaving = app.leaving.contains(clip.id);
    let confirm_t = app.anims.t(AnimKey::Confirm(clip.id), confirming, app.now);
    if t > 0.01 && !confirming && !leaving {
        let action = |glyph, msg| {
            button(container(icon(glyph, 16.0, theme::WHITE)).center(Length::Fill))
                .width(40)
                .height(40)
                .padding(0)
                .style(theme::float_icon)
                .on_press(msg)
        };
        let star = if clip.favorite {
            icons::STAR_FILLED
        } else {
            icons::STAR
        };
        layers = layers.push(
            container(
                row![
                    action(star, Message::ToggleFavorite(clip.id)),
                    action(icons::EDIT, Message::OpenDrawer(clip.id)),
                    action(icons::TRASH, Message::AskDelete(clip.id)),
                ]
                .spacing(6),
            )
            .align_right(Length::Fill)
            .padding(7),
        );
    }

    if confirm_t > 0.01 {
        let ct = confirm_t;
        // A fading-out question no longer answers clicks.
        let to_trash = button(text(strings::to_trash()).font(theme::font(Weight::Semibold)))
            .height(36)
            .padding([8, 12])
            .style(fade_status(theme::primary, ct))
            .on_press_maybe(confirming.then_some(Message::ConfirmDelete(clip.id)));
        let cancel = button(text(strings::cancel()))
            .height(36)
            .padding([8, 12])
            .style(fade_status(theme::outline, ct))
            .on_press_maybe(confirming.then_some(Message::CancelDelete));
        layers = layers.push(
            container(
                column![
                    text(strings::ask_trash())
                        .font(theme::font(Weight::Medium))
                        .color(theme::WHITE.fade(ct)),
                    row![to_trash, cancel].spacing(6),
                ]
                .spacing(10)
                .align_x(Alignment::Center),
            )
            .center_x(Length::Fill)
            .center_y(thumb_h)
            .padding(8)
            .style(fade_style(theme::confirm_scrim, ct)),
        );
    }

    let mut title_row = row![].spacing(6).align_y(Alignment::Center);
    if clip.favorite {
        title_row = title_row.push(icon(icons::STAR_FILLED, 13.0, theme::WHITE.fade(appear)));
    }
    title_row = title_row.push(
        text(&clip.title)
            .size(15)
            .font(theme::font(Weight::Medium))
            .color(theme::WHITE.fade(appear))
            .wrapping(Wrapping::None),
    );
    let info = column![
        container(title_row).clip(true),
        row![
            text(strings::when(
                chrono::Local::now(),
                local_time(clip.created_ms)
            ))
            .size(12)
            .color(DIM.fade(appear)),
            space().width(Length::Fill),
            text(strings::size(clip.size))
                .size(12)
                .color(DIM.fade(appear))
        ],
    ]
    .spacing(3)
    .padding([0, 6])
    .height(INFO_HEIGHT);

    let body = container(column![layers, info].spacing(10))
        .padding(Padding {
            top: 7.0,
            right: 7.0,
            bottom: 12.0,
            left: 7.0,
        })
        .width(width)
        .height(card_height(width))
        .style(fade_style(theme::card(t), appear));
    let body = super::shift::shift(body, iced::Vector::new(0.0, 8.0 * (1.0 - appear)));
    mouse_area(body)
        .on_press(Message::OpenItem(clip.id))
        .on_enter(Message::Hover(Some(clip.id)))
        .on_exit(Message::Hover(None))
        .into()
}

pub fn local_time(ms: i64) -> chrono::DateTime<chrono::Local> {
    chrono::DateTime::from_timestamp_millis(ms)
        .unwrap_or_default()
        .with_timezone(&chrono::Local)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_rows_in_sight_are_built() {
        // 100 rows of 200 px, a 600 px view at the top: 3 rows in sight plus 2 below.
        assert_eq!(rows_in_sight(0.0, 600.0, 200.0, 100), 0..5);
        // Scrolled to the middle: 2 rows of margin on each side.
        assert_eq!(rows_in_sight(2000.0, 600.0, 200.0, 100), 8..15);
        // At the end the range stops at the last row.
        assert_eq!(rows_in_sight(19_500.0, 600.0, 200.0, 100), 95..100);
        // A stale offset past the end (the list got shorter) builds nothing, not a panic.
        assert_eq!(rows_in_sight(50_000.0, 600.0, 200.0, 3), 3..3);
        assert_eq!(rows_in_sight(0.0, 600.0, 200.0, 0), 0..0);
    }

    #[test]
    fn newly_visible_only_new() {
        assert_eq!(newly_visible(&[1, 2, 3], &[2, 3, 4, 5]), vec![4, 5]);
        assert!(newly_visible(&[1, 2], &[1]).is_empty());
    }

    fn ms(base: Instant, ms: u64) -> Instant {
        base + std::time::Duration::from_millis(ms)
    }

    #[test]
    fn keeps_card_until_fade_ends() {
        let t = Instant::now();
        let mut leaving = Leaving::default();
        leaving.start(1, ms(t, 200));
        assert!(leaving.contains(1));
        assert!(
            leaving.trashed(1, ms(t, 50)),
            "keep it drawn while it fades"
        );
        assert!(leaving.due(ms(t, 199)).is_empty());
        assert_eq!(leaving.due(ms(t, 200)), vec![1]);
        assert!(!leaving.contains(1));
    }

    #[test]
    fn untrashed_card_waits_for_the_answer() {
        let t = Instant::now();
        let mut leaving = Leaving::default();
        leaving.start(1, ms(t, 200));
        assert!(leaving.due(ms(t, 300)).is_empty());
        assert!(
            leaving.contains(1),
            "still hidden until the recycle bin answers"
        );
        assert!(
            !leaving.trashed(1, ms(t, 350)),
            "late answer: remove at once"
        );
        assert!(!leaving.contains(1));
    }

    #[test]
    fn failed_trash_brings_card_back() {
        let t = Instant::now();
        let mut leaving = Leaving::default();
        leaving.start(1, ms(t, 200));
        assert!(leaving.failed(1));
        assert!(!leaving.contains(1));
        assert!(!leaving.failed(2));
    }

    #[test]
    fn header_fit_by_window_width() {
        assert_eq!(HeaderFit::for_window(1440.0), HeaderFit::Full);
        assert_eq!(HeaderFit::for_window(1400.0), HeaderFit::Full);
        assert_eq!(HeaderFit::for_window(1350.0), HeaderFit::Compact);
        assert_eq!(HeaderFit::for_window(1276.0), HeaderFit::Narrow);
        assert_eq!(HeaderFit::for_window(1040.0), HeaderFit::Narrow);
    }
}
