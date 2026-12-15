//! Left glass panel: logo, navigation, tags tree and disk usage.

use iced::font::Weight;
use iced::widget::{Space, button, column, container, mouse_area, row, space, text};
use iced::{Alignment, Element, Length, Padding};

use super::icons::{self, icon};
use super::theme::{self, DIM, INK, MUTED, SOFT, mix};
use super::widgets::{bar, caption, divider, warning};
use super::{AnimKey, App, Message, Page, strings};

const WIDTH: f32 = 248.0;
const TAG_ROW: f32 = 36.0;
const TAG_GAP: f32 = 2.0;

pub fn view(app: &App) -> Element<'_, Message> {
    let logo = mouse_area(
        row![
            icon(icons::LOGO, 26.0, theme::WHITE),
            text(strings::APP_NAME)
                .size(19)
                .font(theme::font(Weight::Medium))
        ]
        .spacing(10)
        .align_y(Alignment::Center)
        .padding(Padding {
            top: 0.0,
            right: 10.0,
            bottom: 18.0,
            left: 10.0,
        })
        .width(Length::Fill),
    )
    .on_press(Message::DragWindow);

    let count = app.items.len().to_string();
    let mut items: Vec<Element<'_, Message>> = vec![
        row![logo].extend(app.updates.indicator(app.now)).into(),
        nav_item(
            app,
            Page::Library,
            icons::LIBRARY,
            strings::nav_library(),
            Some(count),
        ),
        nav_item(
            app,
            Page::Settings,
            icons::SETTINGS,
            strings::nav_settings(),
            None,
        ),
    ];

    match app.page {
        Page::Library => {
            items.push(container(divider()).padding([12, 10]).into());
            items.push(tags_header(app));
            items.push(tags_tree(app));
            items.push(space().height(Length::Fill).into());
            items.push(disk_card(app));
        }
        Page::Settings => {
            items.push(space().height(Length::Fill).into());
            items.push(
                container(caption(strings::saved_instantly()))
                    .padding([0, 14])
                    .into(),
            );
        }
    }

    container(column(items).spacing(4).height(Length::Fill))
        .padding(Padding {
            top: 20.0,
            right: 12.0,
            bottom: 12.0,
            left: 12.0,
        })
        .width(WIDTH)
        .height(Length::Fill)
        .style(theme::glass(theme::RADIUS_PANEL))
        .into()
}

fn nav_item<'a>(
    app: &'a App,
    page: Page,
    glyph: &'static str,
    label: &'a str,
    badge: Option<String>,
) -> Element<'a, Message> {
    let t = app.anims.t(AnimKey::Nav(page), app.page == page, app.now);
    let fg = mix(SOFT, INK, t);
    let mut content = row![
        icon(glyph, 18.0, fg),
        text(label).font(theme::font(Weight::Medium)).color(fg)
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    if let Some(badge) = badge {
        content = content
            .push(space().width(Length::Fill))
            .push(text(badge).size(12).color(MUTED));
    }
    button(container(content).center_y(Length::Fill))
        .width(Length::Fill)
        .height(44)
        .padding([0, 14])
        .style(theme::nav(t))
        .on_press(Message::Navigate(page))
        .into()
}

fn tags_header(app: &App) -> Element<'_, Message> {
    let chevron = if app.tags_open {
        icons::CHEVRON_UP
    } else {
        icons::CHEVRON_DOWN
    };
    let content = row![
        icon(icons::TAG, 18.0, SOFT),
        text(strings::nav_tags())
            .font(theme::font(Weight::Medium))
            .color(SOFT),
        space().width(Length::Fill),
        icon(chevron, 14.0, SOFT),
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    button(container(content).center_y(Length::Fill))
        .width(Length::Fill)
        .height(44)
        .padding([0, 14])
        .style(theme::nav(0.0))
        .on_press(Message::ToggleTags)
        .into()
}

fn tags_tree(app: &App) -> Element<'_, Message> {
    let t = app.anims.t(AnimKey::Tags, app.tags_open, app.now);
    let tags = library::query::tag_counts(&app.items);
    let count = tags.len() as f32;
    let rows = tags.into_iter().map(|(tag, n)| {
        let active = app.tag.as_deref() == Some(tag.as_str());
        let dot = container(Space::new())
            .width(7)
            .height(7)
            .style(move |_: &iced::Theme| container::Style {
                background: active.then(|| theme::WHITE.into()),
                border: iced::Border {
                    color: if active { theme::WHITE } else { SOFT },
                    width: 1.5,
                    radius: theme::PILL.into(),
                },
                ..container::Style::default()
            });
        let line = row![
            dot,
            text(tag.clone()),
            space().width(Length::Fill),
            text(n.to_string()).size(12).color(DIM)
        ]
        .spacing(10)
        .align_y(Alignment::Center);
        button(container(line).center_y(Length::Fill))
            .width(Length::Fill)
            .height(TAG_ROW)
            .padding([0, 10])
            .style(theme::tag_item(active))
            .on_press(Message::PickTag(tag))
            .into()
    });
    let list = column(rows).spacing(TAG_GAP);
    let rail = container(Space::new())
        .width(1)
        .height(Length::Fill)
        .style(theme::fill(theme::white(0.1), 0.0));
    let tree = row![
        space().width(22),
        rail,
        container(list).padding(iced::padding::left(12))
    ];

    let full = (count * TAG_ROW + (count - 1.0).max(0.0) * TAG_GAP + 6.0).max(0.0);
    container(container(tree).padding([2, 0]))
        .height(full * t)
        .clip(true)
        .into()
}

fn disk_card(app: &App) -> Element<'_, Message> {
    let used = library::query::total_size(&app.items);
    let limit = app.settings.storage.limit_gb;
    let ratio = used as f32 / (limit as f32 * 1024.0 * 1024.0 * 1024.0);
    let open = button(
        container(text(strings::open_clips_folder()))
            .center_x(Length::Fill)
            .center_y(Length::Fill),
    )
    .width(Length::Fill)
    .height(40)
    .style(theme::outline)
    .on_press(Message::OpenClipsFolder);
    let level = library::query::usage_level(used, super::cleanup::limit_bytes(limit));
    let note = match level {
        _ if !app.settings.storage.limit_enabled => None,
        library::query::Usage::Near => Some(strings::limit_near()),
        library::query::Usage::Over => Some(strings::limit_over()),
        library::query::Usage::Ok => None,
    };
    container(
        column![
            text(strings::disk_title()).font(theme::font(Weight::Medium)),
            caption(strings::disk_usage(used, limit)),
            bar(ratio.max(0.02), 4.0, SOFT),
        ]
        .push(note.map(warning))
        .push(open)
        .spacing(10),
    )
    .padding(16)
    .width(Length::Fill)
    .style(theme::well(20.0))
    .into()
}
