//! The overlay panel: what is recording, and the controls a player needs mid-game.
//! Layout and sizes follow the "Overlay: panel" mockup (docs/design/Capture-Panel.png).

use iced::font::Weight;
use iced::widget::text::Wrapping;
use iced::widget::{Space, button, column, container, row, text};
use iced::{Alignment, Border, Color, Element, Length, Padding, Shadow, Vector};

use super::super::dropdown::MenuId;
use super::super::icons::{self, icon};
use super::super::targets;
use super::super::theme::{self, DIM, INK, SOFT, WHITE, alpha, white};
use super::super::widgets::{bar, meter, switch};
use super::super::{AnimKey, App, Hotkey, Message, Toggle, devices, strings};
use super::{Flash, MARGIN, Msg};

/// The panel slid in by `t` (0 hidden, 1 in place).
pub fn view(app: &App, t: f32) -> Element<'_, Message> {
    let eased = super::super::anim::ease_out_cubic(t);
    let content = column![
        header(app),
        status_card(app),
        buffer(app),
        divider(),
        source(app),
        microphone(app),
        divider(),
        storage(app),
        Space::new().height(Length::Fill),
        open_app(),
    ]
    .spacing(16);
    let panel = container(content)
        .padding(20)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| container::Style {
            background: Some(alpha(Color::from_rgb8(14, 14, 14), 0.9).into()),
            border: Border {
                color: white(0.08),
                width: 1.0,
                radius: 28.0.into(),
            },
            shadow: Shadow::default(),
            ..container::Style::default()
        });
    let offset = Vector::new((1.0 - eased) * (super::PANEL_WIDTH + MARGIN), 0.0);
    let panel = super::super::shift::shift(panel, offset);
    if t < 1.0 {
        // Sliding: drawn, but not clickable halfway.
        super::super::shift::inert(panel)
    } else {
        panel
    }
}

fn header(app: &App) -> Element<'_, Message> {
    let close = button(icon(icons::CLOSE, 12.0, SOFT))
        .padding(12)
        .style(theme::window_control(false))
        .on_press(Message::Overlay(Msg::Close));
    row![
        icon(icons::LOGO, 24.0, WHITE),
        text(strings::APP_NAME)
            .size(20)
            .font(theme::font(Weight::Medium)),
        Space::new().width(Length::Fill),
        chip(app.hotkey(Hotkey::Overlay)),
        close,
    ]
    .spacing(10)
    .align_y(Alignment::Center)
    .into()
}

/// "Alt+Z": a small outlined key label.
fn chip(label: &str) -> Element<'_, Message> {
    container(text(label).size(12).color(DIM))
        .padding([3, 8])
        .style(|_| container::Style {
            border: Border {
                color: white(0.14),
                width: 1.0,
                radius: 8.0.into(),
            },
            ..container::Style::default()
        })
        .into()
}

fn key_badge(label: &str, bg: Color, fg: Color) -> Element<'_, Message> {
    container(text(label).size(12).color(fg))
        .padding([3, 8])
        .style(theme::fill(bg, theme::PILL))
        .into()
}

fn status_card(app: &App) -> Element<'_, Message> {
    let recording = app.recording.as_ref();
    let rec_t = app
        .anims
        .t(AnimKey::Recording, recording.is_some(), app.now);
    let capture = &app.settings.capture;
    let dot = container(Space::new())
        .width(8)
        .height(8)
        .style(theme::fill(
            if recording.is_some() {
                WHITE
            } else {
                theme::MUTED
            },
            theme::PILL,
        ));
    let side = if capture.buffer_enabled {
        strings::overlay_buffer(capture.buffer_seconds)
    } else {
        strings::overlay_buffer_off().to_owned()
    };
    let status = row![
        dot,
        text(if recording.is_some() {
            strings::overlay_recording()
        } else {
            strings::overlay_idle()
        })
        .size(15)
        .font(theme::font(Weight::Medium)),
        Space::new().width(Length::Fill),
        text(side).size(12).color(DIM),
    ]
    .spacing(10)
    .align_y(Alignment::Center);

    let timer = recording.and_then(|state| {
        // A file only once the engine confirms it: no "REC" for a start that failed.
        state.path.as_ref()?;
        let seconds = app.now.saturating_duration_since(state.since).as_secs();
        let size = app
            .overlay
            .recording_size
            .as_ref()
            .map(|(_, bytes)| strings::size(*bytes))
            .unwrap_or_default();
        Some(
            row![
                text(strings::recording_time(seconds))
                    .size(40)
                    .line_height(1.0)
                    .font(theme::font(Weight::Light)),
                text(size).size(14).color(DIM),
            ]
            .spacing(12)
            .align_y(Alignment::End),
        )
    });

    let record = button(
        container(
            row![
                icon(
                    if recording.is_some() {
                        icons::REC_STOP
                    } else {
                        icons::REC_IDLE
                    },
                    14.0,
                    if recording.is_some() { WHITE } else { INK },
                ),
                text(if recording.is_some() {
                    strings::overlay_stop()
                } else {
                    strings::overlay_start()
                })
                .font(theme::font(Weight::Medium)),
                key_badge(
                    app.hotkey(Hotkey::Record),
                    if recording.is_some() {
                        white(0.12)
                    } else {
                        alpha(INK, 0.08)
                    },
                    if recording.is_some() {
                        SOFT
                    } else {
                        theme::LINE
                    },
                ),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        )
        .center_x(Length::Fill)
        .center_y(Length::Fill),
    )
    .width(Length::Fill)
    .height(48)
    .style(move |theme, status| {
        let idle = theme::primary(theme, status);
        let active = theme::record(1.0)(theme, status);
        if rec_t >= 0.5 { active } else { idle }
    })
    .padding(Padding::from([0, 16]))
    .on_press(Message::ToggleRecording);

    let buffer_on = capture.buffer_enabled;
    let flash = app.overlay.flash_at(app.now);
    let save_sub = match (buffer_on, flash) {
        (false, _) => strings::overlay_no_buffer().to_owned(),
        (true, Some(Flash::Clip)) => strings::overlay_last(capture.buffer_seconds),
        (true, _) => app.hotkey(Hotkey::SaveClip).to_owned(),
    };
    let save = action(
        icons::RESET,
        if flash == Some(Flash::Clip) {
            strings::overlay_saved()
        } else {
            strings::overlay_save_clip()
        },
        save_sub,
        flash == Some(Flash::Clip),
        buffer_on.then_some(Message::SaveClip),
    );
    let shot = action(
        icons::CAMERA,
        if flash == Some(Flash::Screenshot) {
            strings::overlay_shot_saved()
        } else {
            strings::overlay_screenshot()
        },
        app.hotkey(Hotkey::Screenshot).to_owned(),
        flash == Some(Flash::Screenshot),
        Some(Message::Screenshot),
    );
    let card = column![status]
        .push(timer)
        .push(record)
        .push(row![save, shot].spacing(8))
        .spacing(14);
    container(card)
        .padding(14)
        .width(Length::Fill)
        .style(|_| container::Style {
            background: Some(white(0.04).into()),
            border: Border {
                color: white(0.06),
                width: 1.0,
                radius: 22.0.into(),
            },
            ..container::Style::default()
        })
        .into()
}

/// "Save clip" / "Screenshot": icon, label, and the key (or a short note) under it.
fn action<'a>(
    glyph: &'static str,
    label: &'a str,
    sub: String,
    lit: bool,
    on_press: Option<Message>,
) -> Element<'a, Message> {
    let body = row![
        icon(glyph, 18.0, SOFT),
        column![
            text(label)
                .size(13)
                .font(theme::font(Weight::Medium))
                .wrapping(Wrapping::None),
            text(sub).size(12).color(DIM).wrapping(Wrapping::None),
        ]
        .spacing(2),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    button(container(body).center_y(Length::Fill))
        .width(Length::Fill)
        .height(62)
        .padding(Padding::from([0, 12]))
        .style(move |_, status| {
            let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
            let disabled = matches!(status, button::Status::Disabled);
            button::Style {
                background: Some(
                    if lit {
                        alpha(SOFT, 0.14)
                    } else if hovered {
                        white(0.06)
                    } else {
                        Color::TRANSPARENT
                    }
                    .into(),
                ),
                text_color: if disabled { DIM } else { WHITE },
                border: Border {
                    color: if lit { white(0.6) } else { white(0.14) },
                    width: 1.0,
                    radius: 16.0.into(),
                },
                ..button::Style::default()
            }
        })
        .on_press_maybe(on_press)
        .into()
}

fn buffer(app: &App) -> Element<'_, Message> {
    let capture = &app.settings.capture;
    let on = capture.buffer_enabled;
    let mut lengths: Vec<u32> = kuroclip_core::settings::BUFFER_PRESETS.to_vec();
    if !lengths.contains(&capture.buffer_seconds) {
        lengths.push(capture.buffer_seconds);
    }
    let pills = lengths.into_iter().map(|seconds| {
        let active = capture.buffer_seconds == seconds;
        button(
            container(
                text(strings::buffer_length(seconds))
                    .size(13)
                    .font(theme::font(Weight::Medium)),
            )
            .center_x(Length::Fill)
            .center_y(Length::Fill),
        )
        .width(Length::Fill)
        .height(32)
        .padding(0)
        .style(theme::choice(active))
        .on_press_maybe(on.then_some(Message::BufferPreset(seconds)))
        .into()
    });
    column![
        row![
            text(strings::overlay_buffer_title())
                .size(15)
                .font(theme::font(Weight::Medium)),
            Space::new().width(Length::Fill),
            switch(
                app.switch_t(Toggle::Buffer),
                Message::Toggle(Toggle::Buffer)
            ),
        ]
        .align_y(Alignment::Center),
        iced::widget::Row::with_children(pills).spacing(6),
    ]
    .spacing(10)
    .into()
}

fn section_title(label: &str) -> Element<'_, Message> {
    text(label)
        .size(15)
        .font(theme::font(Weight::Medium))
        .into()
}

fn note(label: &str) -> Element<'_, Message> {
    text(label).size(12).color(DIM).into()
}

fn source(app: &App) -> Element<'_, Message> {
    let recording = app.recording.is_some();
    let (list, selected) = targets::source_options(&app.monitors, &app.windows, &app.settings);
    let pick: Element<'_, Message> = if recording {
        // Locked while recording: a restart would cut the file.
        container(
            row![
                text(selected.to_string()).color(DIM),
                Space::new().width(Length::Fill),
            ]
            .align_y(Alignment::Center),
        )
        .padding([12, 14])
        .width(Length::Fill)
        .style(|_| container::Style {
            border: Border {
                color: white(0.08),
                width: 1.0,
                radius: 14.0.into(),
            },
            ..container::Style::default()
        })
        .into()
    } else {
        app.dropdown(
            MenuId::OverlaySource,
            list,
            selected,
            Message::SetTarget,
            false,
        )
    };
    column![
        section_title(strings::overlay_source()),
        pick,
        note(if recording {
            strings::overlay_source_locked()
        } else {
            strings::overlay_source_note()
        }),
    ]
    .spacing(8)
    .into()
}

fn microphone(app: &App) -> Element<'_, Message> {
    let audio = &app.settings.audio;
    let muted = !audio.mic_enabled;
    let options = devices::options(app.devices.as_ref(), true, audio.mic_device.as_deref());
    let list = app.dropdown(
        MenuId::OverlayMic,
        options.list,
        options.selected,
        Message::MicDevice,
        false,
    );
    let mute = button(
        container(icon(
            if muted { icons::MIC_OFF } else { icons::MIC },
            18.0,
            if muted { WHITE } else { SOFT },
        ))
        .center_x(Length::Fill)
        .center_y(Length::Fill),
    )
    .width(44)
    .height(44)
    .padding(0)
    .style(move |_, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        button::Style {
            background: Some(
                if muted {
                    alpha(SOFT, 0.16)
                } else if hovered {
                    white(0.06)
                } else {
                    alpha(INK, 0.6)
                }
                .into(),
            ),
            text_color: WHITE,
            border: Border {
                color: if muted { white(0.6) } else { white(0.12) },
                width: 1.0,
                radius: 14.0.into(),
            },
            ..button::Style::default()
        }
    })
    .on_press(Message::Toggle(Toggle::Mic));
    let level = if muted {
        0.0
    } else {
        super::super::recorder::meter_level(app.overlay.mic_level)
    };
    column![
        section_title(strings::overlay_mic()),
        row![container(list).width(Length::Fill), mute]
            .spacing(8)
            .align_y(Alignment::Center),
        meter(level, 8.0),
        note(if muted {
            strings::overlay_mic_off()
        } else {
            strings::overlay_mic_note()
        }),
    ]
    .spacing(8)
    .into()
}

fn storage(app: &App) -> Element<'_, Message> {
    let used = ::library::query::total_size(&app.items);
    let storage = &app.settings.storage;
    let limit = storage.limit_enabled.then_some(storage.limit_gb);
    let ratio = limit.map_or(0.0, |gb| {
        used as f32 / (gb as f32 * 1024.0 * 1024.0 * 1024.0)
    });
    let mut col = column![
        row![
            icon(icons::DRIVE, 16.0, SOFT),
            text(strings::overlay_clips()).font(theme::font(Weight::Medium)),
            Space::new().width(Length::Fill),
            text(strings::overlay_storage(used, limit))
                .size(13)
                .color(DIM),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(10);
    if limit.is_some() {
        col = col.push(bar(ratio.clamp(0.02, 1.0), 6.0, SOFT));
    }
    col.into()
}

fn divider<'a>() -> Element<'a, Message> {
    container(Space::new())
        .width(Length::Fill)
        .height(1)
        .style(theme::fill(white(0.06), 0.0))
        .into()
}

fn open_app<'a>() -> Element<'a, Message> {
    button(
        container(
            row![
                text(strings::overlay_open_app()).font(theme::font(Weight::Medium)),
                icon(icons::ARROW_UP_RIGHT, 14.0, WHITE),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .center_x(Length::Fill)
        .center_y(Length::Fill),
    )
    .width(Length::Fill)
    .height(44)
    .style(theme::outline)
    .on_press(Message::Overlay(Msg::OpenMain))
    .into()
}
