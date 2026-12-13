//! Settings screen: tabs Sound, Recording, Storage, Keys and General. Changes save right away.

use capture_core::settings::{
    BUFFER_PRESETS, CaptureSource, Codec, Container, ImageFormat, LIMIT_MAX_GB, LIMIT_MIN_GB,
    Quality, VOLUME_MAX,
};
use iced::font::Weight;
use iced::widget::{
    Space, button, column, container, pick_list, responsive, row, scrollable, slider, space, stack,
    text, text_input,
};
use iced::{Alignment, Element, Length, Padding};

use super::library::window_bar;
use super::theme::{self, DIM, MUTED, SOFT};
use super::widgets::{
    bar, caption, choices, divider, h2, help, label_value, meter, section, switch_row,
};
use super::{AnimKey, App, Folder, Hotkey, Message, Tab, Toggle, strings};

/// Width at which two sections fit side by side.
const TWO_COLUMNS: f32 = 2.0 * 380.0 + 16.0;
const NARROW: f32 = 760.0;

pub fn view(app: &App) -> Element<'_, Message> {
    let header = row![
        text(strings::SETTINGS_TITLE)
            .size(44)
            .font(theme::font(Weight::Light))
            .line_height(1.05)
            .width(Length::Fill),
        tabs(app),
    ]
    .spacing(16)
    .align_y(Alignment::End)
    .padding(Padding {
        left: 8.0,
        ..Padding::ZERO
    });

    let body = responsive(move |size| {
        let wide = size.width >= TWO_COLUMNS;
        let content = match app.tab {
            Tab::Sound => sound(app, wide),
            Tab::Recording => recording(app, wide, size.width),
            Tab::Storage => storage(app, wide),
            Tab::Keys => keys(app),
            Tab::General => general(app),
        };
        scrollable(container(content).padding(Padding {
            bottom: 8.0,
            ..Padding::ZERO
        }))
        .spacing(6)
        .style(theme::scroll)
        .height(Length::Fill)
        .into()
    });

    column![window_bar(), header, body]
        .spacing(16)
        .width(Length::Fill)
        .into()
}

fn tabs(app: &App) -> Element<'_, Message> {
    let items = [
        (Tab::Sound, strings::TAB_SOUND),
        (Tab::Recording, strings::TAB_RECORDING),
        (Tab::Storage, strings::TAB_STORAGE),
        (Tab::Keys, strings::TAB_KEYS),
        (Tab::General, strings::TAB_GENERAL),
    ]
    .into_iter()
    .map(|(tab, label)| {
        let t = app.anims.t(AnimKey::Tab(tab), app.tab == tab, app.now);
        button(text(label).font(theme::font(Weight::Medium)))
            .height(36)
            .padding([8, 16])
            .style(theme::segment(t))
            .on_press(Message::Tab(tab))
            .into()
    });
    container(row(items).spacing(2))
        .padding(4)
        .style(theme::glass(theme::PILL))
        .into()
}

/// Two blocks side by side when there is room, otherwise one under the other.
fn pair<'a>(wide: bool, a: Element<'a, Message>, b: Element<'a, Message>) -> Element<'a, Message> {
    if wide {
        row![a, b].spacing(16).into()
    } else {
        column![a, b].spacing(16).into()
    }
}

fn field<'a>(label: &'a str, input: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    column![text(label).color(SOFT), input.into()]
        .spacing(6)
        .into()
}

fn device_list<'a>() -> Element<'a, Message> {
    pick_list(
        [strings::DEFAULT_DEVICE],
        Some(strings::DEFAULT_DEVICE),
        |_| Message::Ignore,
    )
    .width(Length::Fill)
    .padding([12, 14])
    .style(theme::select)
    .menu_style(theme::menu)
    .into()
}

fn volume<'a>(value: u8, on_change: fn(u8) -> Message) -> Element<'a, Message> {
    column![
        label_value(strings::RECORD_VOLUME, None, format!("{value}%")),
        slider(0..=VOLUME_MAX, value, on_change).style(theme::range),
    ]
    .spacing(8)
    .into()
}

// ---- Sound ----

fn sound(app: &App, wide: bool) -> Element<'_, Message> {
    let audio = &app.settings.audio;
    let mic = section(
        column![
            switch_row(
                strings::MICROPHONE,
                true,
                None,
                app.switch_t(Toggle::Mic),
                Message::Toggle(Toggle::Mic)
            ),
            field(strings::DEVICE, device_list()),
            volume(audio.mic_volume, Message::MicVolume),
            column![text(strings::SIGNAL_LEVEL).color(SOFT), meter(0.0, 10.0)].spacing(6),
        ]
        .spacing(14),
    );
    let system = section(
        column![
            h2(strings::SYSTEM_SOUND),
            field(strings::OUTPUT_DEVICE, device_list()),
            volume(audio.system_volume, Message::SystemVolume),
        ]
        .spacing(14),
    );
    column![pair(wide, mic, system), noise(app, wide)]
        .spacing(16)
        .into()
}

fn noise(app: &App, wide: bool) -> Element<'_, Message> {
    let ns = &app.settings.audio.noise;
    let gate = ns.voice_threshold;
    let sliders = column![
        column![
            label_value(
                strings::NOISE_STRENGTH,
                Some(strings::NOISE_STRENGTH_TIP),
                format!("{}%", ns.strength)
            ),
            slider(0..=100u8, ns.strength, Message::NoiseStrength)
                .step(5u8)
                .style(theme::range),
        ]
        .spacing(8),
        column![
            label_value(
                strings::NOISE_GATE,
                Some(strings::NOISE_GATE_TIP),
                if gate == 0 {
                    strings::OFF.to_owned()
                } else {
                    format!("{gate}%")
                }
            ),
            slider(0..=95u8, gate, Message::NoiseThreshold)
                .step(5u8)
                .style(theme::range),
        ]
        .spacing(8),
        column![
            label_value(
                strings::NOISE_RELEASE,
                Some(strings::NOISE_RELEASE_TIP),
                format!("{} мс", ns.release_ms)
            ),
            slider(0..=1000u16, ns.release_ms, Message::NoiseRelease)
                .step(50u16)
                .style(theme::range),
        ]
        .spacing(8),
        // Plays the processed mic back; needs the audio engine (phase 4).
        button(text(strings::LISTEN_SELF).font(theme::font(Weight::Medium)))
            .height(44)
            .padding([12, 20])
            .style(theme::outline),
    ]
    .spacing(20)
    .width(Length::Fill);

    let live = container(
        column![
            text(strings::LIVE_RESULT).font(theme::font(Weight::Medium)),
            column![caption(strings::BEFORE_PROCESSING), meter(0.0, 12.0)].spacing(6),
            column![caption(strings::AFTER_PROCESSING), meter(0.0, 12.0)].spacing(6),
            voice_probability(0, if ns.enabled { gate } else { 0 }),
        ]
        .spacing(16),
    )
    .padding(18)
    .width(Length::Fill)
    .style(theme::well(20.0));

    let controls: Element<'_, Message> = if wide {
        row![sliders, live].spacing(28).into()
    } else {
        column![sliders, live].spacing(20).into()
    };
    section(
        column![
            switch_row(
                strings::NOISE,
                true,
                Some(strings::NOISE_TIP),
                app.switch_t(Toggle::Noise),
                Message::Toggle(Toggle::Noise)
            ),
            controls,
        ]
        .spacing(18),
    )
}

/// Voice probability bar with a white mark at the gate threshold.
fn voice_probability<'a>(voice: u8, gate: u8) -> Element<'a, Message> {
    let at = |percent: u8, mark: Element<'a, Message>| -> Element<'a, Message> {
        let p = u16::from(percent.min(100));
        let mut line = row![].width(Length::Fill);
        if p > 0 {
            line = line.push(space().width(Length::FillPortion(p)));
        }
        line = line.push(mark);
        if p < 100 {
            line = line.push(space().width(Length::FillPortion(100 - p)));
        }
        line.into()
    };
    let mut col = column![row![
        caption(strings::VOICE_PROBABILITY),
        space().width(Length::Fill),
        text(format!("{voice}%")).size(12)
    ],]
    .spacing(6);
    let track = container(bar(f32::from(voice) / 100.0, 12.0, MUTED)).padding([4, 0]);
    if gate > 0 {
        let mark = container(Space::new())
            .width(2)
            .height(20)
            .style(theme::fill(theme::WHITE, 2.0));
        col = col.push(stack![track, at(gate, mark.into())]);
        col = col.push(at(
            gate,
            text(strings::THRESHOLD).size(12).color(DIM).into(),
        ));
    } else {
        col = col.push(track);
    }
    col.into()
}

// ---- Recording ----

fn recording(app: &App, wide: bool, width: f32) -> Element<'_, Message> {
    let capture = &app.settings.capture;
    let mut lengths: Vec<(String, bool, bool, Message)> = BUFFER_PRESETS
        .iter()
        .map(|&s| {
            (
                strings::buffer_length(s),
                !app.custom_length && capture.buffer_seconds == s,
                true,
                Message::BufferPreset(s),
            )
        })
        .collect();
    lengths.push((
        strings::BUFFER_CUSTOM.to_owned(),
        app.custom_length,
        true,
        Message::BufferCustom,
    ));
    let mut buffer = column![
        switch_row(
            strings::BUFFER,
            true,
            Some(strings::BUFFER_TIP),
            app.switch_t(Toggle::Buffer),
            Message::Toggle(Toggle::Buffer)
        ),
        text(strings::BUFFER_LENGTH).color(SOFT),
        choices(lengths),
    ]
    .spacing(12);
    if app.custom_length {
        buffer = buffer.push(
            row![
                text(strings::CUSTOM_VALUE).color(SOFT),
                text_input("15", &app.custom_minutes)
                    .on_input(Message::CustomMinutes)
                    .width(80)
                    .padding([9, 12])
                    .style(theme::field_input),
                text(strings::MINUTES_UP_TO_60).color(SOFT),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        );
    }
    buffer = buffer.push(caption(strings::buffer_estimate(capture.buffer_size_mb())));

    let monitor = capture.source == CaptureSource::Monitor;
    let source_pill = |label: &'static str, active: bool, source| {
        button(
            container(text(label).font(theme::font(Weight::Medium)))
                .center_x(Length::Fill)
                .center_y(Length::Fill),
        )
        .width(Length::Fill)
        .height(40)
        .style(theme::choice(active))
        .on_press(Message::Source(source))
    };
    let (target_label, target) = if monitor {
        (strings::MONITOR, strings::PRIMARY_MONITOR)
    } else {
        (strings::WINDOW, strings::ACTIVE_GAME)
    };
    let source = column![
        h2(strings::WHAT_TO_RECORD),
        row![
            source_pill(strings::WHOLE_MONITOR, monitor, CaptureSource::Monitor),
            source_pill(strings::ONE_WINDOW, !monitor, CaptureSource::Window),
        ]
        .spacing(6),
        field(
            target_label,
            pick_list([target], Some(target), |_| Message::Ignore)
                .width(Length::Fill)
                .padding([12, 14])
                .style(theme::select)
                .menu_style(theme::menu),
        ),
    ]
    .spacing(14);

    let group = |label: &'static str, tip: &'static str, items| -> Element<'_, Message> {
        column![
            row![text(label).color(SOFT), help(tip)]
                .spacing(8)
                .align_y(Alignment::Center),
            choices(items),
        ]
        .spacing(8)
        .width(Length::Fill)
        .into()
    };
    let codec = group(
        strings::CODEC,
        strings::CODEC_TIP,
        [
            (Codec::H264, "H.264"),
            (Codec::Hevc, "HEVC"),
            (Codec::Av1, "AV1"),
        ]
        .into_iter()
        .map(|(c, l)| (l.to_owned(), capture.codec == c, true, Message::Codec(c)))
        .collect(),
    );
    let fps = group(
        strings::FPS,
        strings::FPS_TIP,
        [30u16, 60, 120, 144]
            .into_iter()
            .map(|f| (f.to_string(), capture.fps == f, true, Message::Fps(f)))
            .collect(),
    );
    let quality = group(
        strings::QUALITY,
        strings::QUALITY_TIP,
        [
            (Quality::Low, strings::QUALITY_LOW),
            (Quality::Medium, strings::QUALITY_MEDIUM),
            (Quality::High, strings::QUALITY_HIGH),
        ]
        .into_iter()
        .map(|(q, l)| {
            (
                l.to_owned(),
                capture.quality == q,
                true,
                Message::Quality(q),
            )
        })
        .collect(),
    );
    let container_group = group(
        strings::CONTAINER,
        strings::CONTAINER_TIP,
        [(Container::Mp4, "MP4"), (Container::Mkv, "MKV")]
            .into_iter()
            .map(|(c, l)| {
                (
                    l.to_owned(),
                    capture.container == c,
                    true,
                    Message::Container(c),
                )
            })
            .collect(),
    );
    let groups: Element<'_, Message> = if width >= 1300.0 {
        row![codec, fps, quality, container_group]
            .spacing(28)
            .into()
    } else {
        column![
            row![codec, fps].spacing(28),
            row![quality, container_group].spacing(28)
        ]
        .spacing(20)
        .into()
    };
    let video = section(column![h2(strings::VIDEO), groups].spacing(20));

    column![pair(wide, section(buffer), section(source)), video]
        .spacing(16)
        .into()
}

// ---- Storage ----

fn storage(app: &App, wide: bool) -> Element<'_, Message> {
    let store = &app.settings.storage;
    let mut folders =
        column![container(h2(strings::FOLDERS)).padding(iced::padding::bottom(10))].spacing(0);
    for folder in Folder::ALL {
        let label = match folder {
            Folder::Clips => strings::FOLDER_CLIPS,
            Folder::Screenshots => strings::FOLDER_SHOTS,
            Folder::Discord => strings::FOLDER_DISCORD,
            Folder::Buffer => strings::FOLDER_BUFFER,
        };
        let path = app.folder(folder).display().to_string();
        folders = folders.push(divider()).push(
            row![
                column![text(label), caption(path)].width(Length::Fill),
                button(text(strings::CHANGE))
                    .height(36)
                    .padding([8, 14])
                    .style(theme::outline)
                    .on_press(Message::PickFolder(folder)),
            ]
            .spacing(12)
            .align_y(Alignment::Center)
            .padding([10, 0]),
        );
    }

    let used = library::query::total_size(&app.items);
    let limit = column![
        switch_row(
            strings::LIMIT,
            true,
            Some(strings::LIMIT_TIP),
            app.switch_t(Toggle::Limit),
            Message::Toggle(Toggle::Limit)
        ),
        label_value(
            strings::NOT_MORE_THAN,
            None,
            format!("{} ГБ", store.limit_gb)
        ),
        slider(
            LIMIT_MIN_GB..=LIMIT_MAX_GB,
            store.limit_gb,
            Message::LimitGb
        )
        .step(5u32)
        .style(theme::range),
        bar(
            (used as f32 / (store.limit_gb as f32 * 1024.0 * 1024.0 * 1024.0)).max(0.01),
            6.0,
            SOFT
        ),
        caption(strings::storage_usage(used, store.limit_gb)),
        divider(),
        row![
            text(strings::SHOT_FORMAT).width(Length::Fill),
            choices(vec![
                (
                    "PNG".to_owned(),
                    store.screenshot_format == ImageFormat::Png,
                    true,
                    Message::ShotFormat(ImageFormat::Png)
                ),
                (
                    "JPG".to_owned(),
                    store.screenshot_format == ImageFormat::Jpg,
                    true,
                    Message::ShotFormat(ImageFormat::Jpg)
                ),
            ]),
        ]
        .align_y(Alignment::Center),
    ]
    .spacing(14);

    pair(wide, section(folders), section(limit))
}

// ---- Keys ----

fn keys(app: &App) -> Element<'_, Message> {
    let mut list = column![container(h2(strings::HOTKEYS)).padding(iced::padding::bottom(10))];
    for key in Hotkey::ALL {
        let label = match key {
            Hotkey::SaveClip => strings::KEY_SAVE_CLIP,
            Hotkey::Record => strings::KEY_RECORD,
            Hotkey::Screenshot => strings::KEY_SCREENSHOT,
        };
        let listening = app.listening == Some(key);
        let t = app.anims.t(AnimKey::Hotkey(key), listening, app.now);
        let shown = if listening {
            strings::PRESS_KEYS
        } else {
            app.hotkey(key)
        };
        list = list.push(divider()).push(
            row![
                text(label).width(Length::Fill),
                button(
                    container(text(shown).font(theme::font(Weight::Medium)))
                        .center_x(Length::Fill)
                        .center_y(Length::Fill)
                )
                .width(170)
                .height(40)
                .style(theme::hotkey(t))
                .on_press(Message::ListenHotkey(key)),
            ]
            .spacing(16)
            .align_y(Alignment::Center)
            .padding([12, 0]),
        );
    }
    list = list.push(
        container(
            button(text(strings::RESET_DEFAULTS))
                .height(40)
                .padding([10, 16])
                .style(theme::outline)
                .on_press(Message::ResetHotkeys),
        )
        .padding(iced::padding::top(10)),
    );
    container(section(list)).max_width(NARROW).into()
}

// ---- General ----

fn general(app: &App) -> Element<'_, Message> {
    let items = [
        (
            Toggle::Autostart,
            strings::AUTOSTART,
            Some(strings::AUTOSTART_TIP),
        ),
        (
            Toggle::Tray,
            strings::CLOSE_TO_TRAY,
            Some(strings::CLOSE_TO_TRAY_TIP),
        ),
        (Toggle::SaveSound, strings::SAVE_SOUND, None),
        (Toggle::SaveNotify, strings::SAVE_NOTIFY, None),
        (
            Toggle::CopyDiscord,
            strings::COPY_DISCORD,
            Some(strings::COPY_DISCORD_TIP),
        ),
        (
            Toggle::PreviewSound,
            strings::PREVIEW_SOUND,
            Some(strings::PREVIEW_SOUND_TIP),
        ),
    ];
    let last = items.len() - 1;
    let mut list = column![];
    for (i, (toggle, label, tip)) in items.into_iter().enumerate() {
        list = list.push(
            container(switch_row(
                label,
                false,
                tip,
                app.switch_t(toggle),
                Message::Toggle(toggle),
            ))
            .center_y(60),
        );
        if i < last {
            list = list.push(divider());
        }
    }
    container(
        container(list)
            .padding([10, 22])
            .width(Length::Fill)
            .style(theme::glass(theme::RADIUS_SECTION)),
    )
    .max_width(NARROW)
    .into()
}
