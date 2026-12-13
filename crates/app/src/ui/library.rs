//! Library screen: header with search and capture buttons, filters and the clip grid.

use std::f32::consts::PI;

use iced::font::Weight;
use iced::gradient::Linear;
use iced::widget::text::Wrapping;
use iced::widget::{
    Space, button, column, container, mouse_area, pick_list, responsive, row, scrollable, space,
    stack, text, text_input,
};
use iced::{Alignment, Background, Color, Element, Gradient, Length, Padding, Radians, Theme};

use super::demo::{Clip, Kind};
use super::icons::{self, icon};
use super::theme::{self, DIM, INK, LINE, MUTED, SOFT, mix, white};
use super::widgets::caption;
use super::{AnimKey, App, Filter, Message, SortOrder, strings};

const CARD_MIN: f32 = 232.0;
const GAP: f32 = 14.0;

pub fn view(app: &App) -> Element<'_, Message> {
    column![window_bar(), header(app), filter_bar(app), grid(app)]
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

fn header(app: &App) -> Element<'_, Message> {
    let videos = app.clips.iter().filter(|c| c.kind == Kind::Video).count();
    let shots = app.clips.len() - videos;
    let title = column![
        text(strings::LIBRARY_TITLE)
            .size(44)
            .font(theme::font(Weight::Light))
            .line_height(1.05),
        text(strings::library_count(videos, shots)).color(DIM),
    ]
    .spacing(6);

    let search = container(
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
    .width(Length::Fill)
    .max_width(240)
    .style(theme::glass(theme::PILL));
    // The search field gives up width first when the window is narrow.
    let search = container(search)
        .width(Length::Fill)
        .align_x(iced::alignment::Horizontal::Right);

    let sound_on = app.settings.general.preview_sound;
    let sound = button(
        row![
            icon(
                if sound_on {
                    icons::SOUND_ON
                } else {
                    icons::SOUND_OFF
                },
                18.0,
                theme::WHITE
            ),
            text(if sound_on {
                strings::PREVIEW_SOUND_ON
            } else {
                strings::PREVIEW_SOUND_OFF
            }),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .height(44)
    .padding([12, 18])
    .style(theme::glass_button)
    .on_press(Message::Toggle(super::Toggle::PreviewSound));

    let rec_t = app.anims.t(AnimKey::Recording, app.recording, app.now);
    let record = button(centered(
        row![
            icon(
                if app.recording {
                    icons::REC_STOP
                } else {
                    icons::REC_IDLE
                },
                14.0,
                theme::WHITE
            ),
            text(if app.recording {
                strings::RECORD_STOP
            } else {
                strings::RECORD_START
            })
            .font(theme::font(Weight::Medium)),
            key_badge(
                app.hotkey(super::Hotkey::Record),
                theme::alpha(INK, 0.6),
                SOFT
            ),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    ))
    .height(44)
    .padding(Padding {
        top: 0.0,
        right: 8.0,
        bottom: 0.0,
        left: 16.0,
    })
    .style(theme::record(rec_t))
    .on_press(Message::ToggleRecording);

    let save = button(centered(
        row![
            text(strings::SAVE_CLIP).font(theme::font(Weight::Semibold)),
            key_badge(app.hotkey(super::Hotkey::SaveClip), SOFT, LINE),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    ))
    .height(44)
    .padding(Padding {
        top: 0.0,
        right: 8.0,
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

fn filter_bar(app: &App) -> Element<'_, Message> {
    let count = |f: Filter| app.clips.iter().filter(|c| matches_kind(c, f)).count();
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
    if let Some(tag) = app.tag {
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
    bar.push(space().width(Length::Fill))
        .push(
            pick_list(SortOrder::ALL, Some(app.sort), Message::Sort)
                .padding([10, 16])
                .style(theme::select_glass)
                .menu_style(theme::menu),
        )
        .into()
}

fn matches_kind(clip: &Clip, filter: Filter) -> bool {
    match filter {
        Filter::All => true,
        Filter::Video => clip.kind == Kind::Video,
        Filter::Screenshots => clip.kind == Kind::Screenshot,
        Filter::Favorites => clip.favorite,
    }
}

/// Clips that pass the filter, tag and search, in the chosen order.
pub fn visible<'a>(
    clips: &'a [Clip],
    filter: Filter,
    tag: Option<&str>,
    query: &str,
    sort: SortOrder,
) -> Vec<&'a Clip> {
    let query = query.trim().to_lowercase();
    let mut list: Vec<&Clip> = clips
        .iter()
        .filter(|c| matches_kind(c, filter))
        .filter(|c| tag.is_none_or(|t| c.tags.contains(&t)))
        .filter(|c| query.is_empty() || c.title.to_lowercase().contains(&query))
        .collect();
    match sort {
        SortOrder::Newest => list.sort_by_key(|c| c.id),
        SortOrder::Oldest => list.sort_by_key(|c| std::cmp::Reverse(c.id)),
        SortOrder::Size => list.sort_by(|a, b| b.mb.total_cmp(&a.mb)),
        SortOrder::Duration => list.sort_by_key(|c| std::cmp::Reverse(c.seconds)),
    }
    list
}

fn grid(app: &App) -> Element<'_, Message> {
    let clips = visible(&app.clips, app.filter, app.tag, &app.search, app.sort);
    if clips.is_empty() {
        return container(
            column![
                text(strings::NOTHING_FOUND).size(18),
                button(text(strings::RESET_FILTERS))
                    .padding([10, 16])
                    .style(theme::outline)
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

fn card<'a>(app: &'a App, clip: &'a Clip, width: f32) -> Element<'a, Message> {
    let hovered = app.hover == Some(clip.id);
    let t = app.anims.t(AnimKey::Card(clip.id), hovered, app.now);
    let thumb_h = (width - 14.0) * 9.0 / 16.0;

    let scene_bg = thumb_background(&clip.thumb);
    let scene = container(Space::new())
        .width(Length::Fill)
        .height(thumb_h)
        .style(move |_: &Theme| container::Style {
            background: Some(scene_bg),
            border: iced::border::rounded(theme::RADIUS_THUMB),
            ..container::Style::default()
        });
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
    let badge_text = if clip.kind == Kind::Video {
        clip.duration
    } else {
        strings::SCREENSHOT_BADGE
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
    if t > 0.01 {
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
                    action(icons::TRASH, Message::Delete(clip.id)),
                ]
                .spacing(6),
            )
            .align_right(Length::Fill)
            .padding(7),
        );
    }

    let mut title_row = row![].spacing(6).align_y(Alignment::Center);
    if clip.favorite {
        title_row = title_row.push(icon(icons::STAR_FILLED, 13.0, theme::WHITE));
    }
    title_row = title_row.push(
        text(clip.title)
            .size(15)
            .font(theme::font(Weight::Medium))
            .wrapping(Wrapping::None),
    );
    let info = column![
        container(title_row).clip(true),
        row![
            caption(clip.when),
            space().width(Length::Fill),
            caption(strings::size(clip.mb))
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
        .on_enter(Message::Hover(Some(clip.id)))
        .on_exit(Message::Hover(None))
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::demo;

    #[test]
    fn filters_combine() {
        let clips = demo::clips();
        let favs = visible(&clips, Filter::Favorites, None, "", SortOrder::Newest);
        assert!(favs.iter().all(|c| c.favorite));
        let tagged = visible(&clips, Filter::All, Some("клатч"), "", SortOrder::Newest);
        assert!(tagged.iter().all(|c| c.tags.contains(&"клатч")));
        let found = visible(&clips, Filter::All, None, "  ЭЙС ", SortOrder::Newest);
        assert_eq!(found.len(), 1);
    }

    #[test]
    fn sort_by_size_puts_largest_first() {
        let clips = demo::clips();
        let list = visible(&clips, Filter::All, None, "", SortOrder::Size);
        assert!(list.windows(2).all(|w| w[0].mb >= w[1].mb));
    }

    #[test]
    fn screenshot_filter_excludes_videos() {
        let clips = demo::clips();
        let list = visible(&clips, Filter::Screenshots, None, "", SortOrder::Newest);
        assert!(list.iter().all(|c| c.kind == Kind::Screenshot));
    }
}
