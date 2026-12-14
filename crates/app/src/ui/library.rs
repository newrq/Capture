//! Library screen: header with search and capture buttons, filters and the clip grid.

use std::f32::consts::PI;

use super::icons::{self, icon};
use super::theme::{self, DIM, INK, LINE, MUTED, SOFT, mix, white};
use super::widgets::caption;
use super::{AnimKey, App, Filter, Message, SortOrder, feed, strings};
use iced::font::Weight;
use iced::gradient::Linear;
use iced::widget::text::Wrapping;
use iced::widget::{
    Space, button, column, container, image, mouse_area, pick_list, responsive, row, scrollable,
    space, stack, text, text_input,
};
use iced::{
    Alignment, Background, Color, ContentFit, Element, Gradient, Length, Padding, Radians, Theme,
};
use library::query::{self, KindFilter, Query, Sort};
use library::{Item, Kind};

const CARD_MIN: f32 = 232.0;
const GAP: f32 = 14.0;

pub fn view(app: &App) -> Element<'_, Message> {
    if let Some(item) = app.viewer.and_then(|id| feed::find(&app.items, id)) {
        return super::viewer::view(app, item);
    }
    let fit = HeaderFit::for_window(app.window_width);
    column![
        window_bar(),
        header(app, fit),
        filter_bar(app, fit),
        grid(app)
    ]
    .spacing(16)
    .width(Length::Fill)
    .into()
}

/// Drag area with the window buttons; shared by every screen.
pub fn window_bar<'a>() -> Element<'a, Message> {
    let control = |glyph, msg, close| {
        button(container(icon(glyph, 12.0, SOFT)).center(Length::Fill))
            .width(44)
            .height(32)
            .padding(0)
            .style(theme::window_control(close))
            .on_press(msg)
    };
    row![
        mouse_area(space().width(Length::Fill).height(32))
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
            text_input(strings::SEARCH_PLACEHOLDER, &app.search)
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
        text(strings::LIBRARY_TITLE)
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
        strings::PREVIEW_SOUND_ON
    } else {
        strings::PREVIEW_SOUND_OFF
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
            strings::RECORD_STOP
        } else {
            strings::RECORD_START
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
        row![text(strings::SAVE_CLIP).font(theme::font(Weight::Semibold)),]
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
        (Filter::All, strings::FILTER_ALL),
        (Filter::Video, strings::FILTER_VIDEO),
        (Filter::Screenshots, strings::FILTER_SHOTS),
        (Filter::Favorites, strings::FILTER_FAV),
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
                    text(format!("{} {tag}", strings::TAG_CHIP)),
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
    bar.push(
        pick_list(SortOrder::ALL, Some(app.sort), Message::Sort)
            .padding([10, 16])
            .style(theme::select_glass)
            .menu_style(theme::menu),
    )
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

/// Items that pass the filter, tag and search, in the chosen order.
fn visible(app: &App) -> Vec<&Item> {
    let q = Query {
        kind: kind_filter(app.filter),
        tag: app.tag.as_deref(),
        search: &app.search,
        sort: sort(app.sort),
    };
    query::select(&app.items, &q)
}

fn grid(app: &App) -> Element<'_, Message> {
    let clips = visible(app);
    if app.items.is_empty() {
        return container(
            column![
                text(strings::EMPTY_TITLE).size(18),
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
                text(strings::NOTHING_FOUND)
                    .size(20)
                    .font(theme::font(Weight::Light)),
                text(strings::NOTHING_FOUND_HINT).color(SOFT),
                button(text(strings::RESET_FILTERS).font(theme::font(Weight::Semibold)))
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
        let rows = clips.chunks(columns).map(|chunk| {
            let mut line = row![].spacing(GAP);
            for clip in chunk {
                line = line.push(card(app, clip, width));
            }
            line.into()
        });
        scrollable(column(rows).spacing(GAP).padding(Padding {
            bottom: 8.0,
            ..Padding::ZERO
        }))
        .spacing(6)
        .style(theme::scroll)
        .height(Length::Fill)
        .into()
    })
    .into()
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
    let thumb_h = (width - 14.0) * 9.0 / 16.0;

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
            .into(),
        None => {
            let [top, bottom] = feed::glow(clip).unwrap_or([theme::LINE, theme::PANEL]);
            let scene_bg =
                thumb_background(&[(0.0, mix(top, INK, 0.4)), (1.0, mix(bottom, INK, 0.7))]);
            container(Space::new())
                .width(Length::Fill)
                .height(thumb_h)
                .style(move |_: &Theme| container::Style {
                    background: Some(scene_bg),
                    border: iced::border::rounded(theme::RADIUS_THUMB),
                    ..container::Style::default()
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
        .style(move |_: &Theme| container::Style {
            background: Some(shade_bg),
            border: iced::border::rounded(theme::RADIUS_THUMB),
            ..container::Style::default()
        });
    let badge_text = match (clip.kind, clip.duration_ms) {
        (Kind::Screenshot, _) => strings::SCREENSHOT_BADGE.to_owned(),
        (Kind::Video, Some(ms)) => strings::duration(ms),
        (Kind::Video, None) => String::new(),
    };
    let badge = container(
        container(text(badge_text).size(12).font(theme::font(Weight::Medium)))
            .padding([2, 8])
            .style(theme::badge),
    )
    .align_right(Length::Fill)
    .align_bottom(thumb_h)
    .padding(8);

    let mut layers = stack![scene, shade, badge];
    let confirming = app.confirm == Some(clip.id);
    if t > 0.01 && !confirming {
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

    if confirming {
        let to_trash = button(text(strings::TO_TRASH).font(theme::font(Weight::Semibold)))
            .height(36)
            .padding([8, 12])
            .style(theme::primary)
            .on_press(Message::ConfirmDelete(clip.id));
        let cancel = button(text(strings::CANCEL))
            .height(36)
            .padding([8, 12])
            .style(theme::outline)
            .on_press(Message::CancelDelete);
        layers = layers.push(
            container(
                column![
                    text(strings::ASK_TRASH).font(theme::font(Weight::Medium)),
                    row![to_trash, cancel].spacing(6),
                ]
                .spacing(10)
                .align_x(Alignment::Center),
            )
            .center_x(Length::Fill)
            .center_y(thumb_h)
            .padding(8)
            .style(theme::confirm_scrim),
        );
    }

    let mut title_row = row![].spacing(6).align_y(Alignment::Center);
    if clip.favorite {
        title_row = title_row.push(icon(icons::STAR_FILLED, 13.0, theme::WHITE));
    }
    title_row = title_row.push(
        text(&clip.title)
            .size(15)
            .font(theme::font(Weight::Medium))
            .wrapping(Wrapping::None),
    );
    let info = column![
        container(title_row).clip(true),
        row![
            caption(strings::when(
                chrono::Local::now(),
                local_time(clip.created_ms)
            )),
            space().width(Length::Fill),
            caption(strings::size(clip.size))
        ],
    ]
    .spacing(3)
    .padding([0, 6]);

    let body = container(column![layers, info].spacing(10))
        .padding(Padding {
            top: 7.0,
            right: 7.0,
            bottom: 12.0,
            left: 7.0,
        })
        .width(width)
        .style(theme::card(t));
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
    fn header_fit_by_window_width() {
        assert_eq!(HeaderFit::for_window(1440.0), HeaderFit::Full);
        assert_eq!(HeaderFit::for_window(1400.0), HeaderFit::Full);
        assert_eq!(HeaderFit::for_window(1350.0), HeaderFit::Compact);
        assert_eq!(HeaderFit::for_window(1276.0), HeaderFit::Narrow);
        assert_eq!(HeaderFit::for_window(1040.0), HeaderFit::Narrow);
    }
}
