//! Settings screen: tabs Sound, Recording, Storage, Keys and General. Changes save right away.

use iced::font::Weight;
use iced::widget::{
    Space, button, column, container, responsive, row, scrollable, slider, space, stack, text,
    text_input, tooltip,
};
use iced::{Alignment, Element, Length, Padding};
use kuroclip_core::settings::{
    BACKGROUND_OPACITY_MIN, BUFFER_PRESETS, CaptureMethod, CaptureSource, Codec, Container,
    ImageFormat, LIMIT_MAX_GB, LIMIT_MIN_GB, Language, Quality, VOLUME_MAX,
};

use library::query::{Usage, total_size, usage_level};
use media::{EncoderSupport, VideoCodec};

use super::devices::{self, Choice};
use super::dropdown::MenuId;
use super::icons::{self, icon};
use super::keys::Issue;
use super::library::window_bar;
use super::recorder::meter_level;
use super::targets;
use super::theme::{self, DIM, MUTED, SOFT};
use super::widgets::{
    bar, caption, choices, divider, h2, help, label_value, meter, section, switch_row, warning,
};
use super::{AnimKey, App, Folder, Hotkey, Message, Tab, Toggle, same_folder, strings};

/// Room left on the buffer drive besides the buffer itself, in bytes.
const BUFFER_SPARE: u64 = 1024 * 1024 * 1024;

pub(super) fn video_codec(codec: Codec) -> VideoCodec {
    match codec {
        Codec::H264 => VideoCodec::H264,
        Codec::Hevc => VideoCodec::Hevc,
        Codec::Av1 => VideoCodec::Av1,
    }
}

fn codec_name(codec: VideoCodec) -> &'static str {
    match codec {
        VideoCodec::H264 => "H.264",
        VideoCodec::Hevc => "HEVC",
        VideoCodec::Av1 => "AV1",
    }
}

/// Codec help text for the encoders this machine has.
pub fn codec_tip(support: &EncoderSupport) -> String {
    let unavailable: Vec<&str> = VideoCodec::ALL
        .into_iter()
        .filter(|&c| support.get(c).is_none())
        .map(codec_name)
        .collect();
    let software = support.h264.is_some_and(|name| name.starts_with("lib"));
    strings::codec_tip(&unavailable, software)
}

/// Warnings about the buffer folder: a spinning drive or too little free space.
fn buffer_warnings<'a>(app: &App) -> Vec<Element<'a, Message>> {
    let Some(disk) = app
        .buffer_disk
        .filter(|_| app.settings.capture.buffer_enabled)
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    if disk.hdd {
        out.push(warning(strings::buffer_on_hdd()));
    }
    let (width, height) = picture_size(app);
    let need =
        u64::from(app.settings.capture.buffer_size_mb(width, height)) * 1_000_000 + BUFFER_SPARE;
    if disk.free < need {
        out.push(warning(strings::buffer_low_space(disk.free)));
    }
    out
}

/// The picture the buffer holds, for its size estimate: the chosen monitor, otherwise the
/// primary one (games run there as a rule); 1080p until the monitors are known.
fn picture_size(app: &App) -> (u32, u32) {
    let capture = &app.settings.capture;
    let chosen = (capture.source == CaptureSource::Monitor)
        .then_some(capture.monitor.as_deref())
        .flatten()
        .and_then(|id| app.monitors.iter().find(|m| m.id == id));
    chosen
        .or_else(|| app.monitors.iter().find(|m| m.primary))
        .map_or((1920, 1080), |m| (m.width, m.height))
}

/// Width at which two sections fit side by side.
const TWO_COLUMNS: f32 = 2.0 * 380.0 + 16.0;
const NARROW: f32 = 760.0;

pub fn view(app: &App) -> Element<'_, Message> {
    let header = row![
        text(strings::settings_title())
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
        let content = match *app.tab_fx.shown() {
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
    let veil = app.tab_fx.veil(app.now);
    let body: Element<'_, Message> = if veil > 0.001 {
        stack![
            body,
            super::veil::view(app.glow_colors(), app.window_size(), app.backdrop(), veil)
        ]
        .into()
    } else {
        body.into()
    };

    column![window_bar(), header, body]
        .spacing(16)
        .width(Length::Fill)
        .into()
}

fn tabs(app: &App) -> Element<'_, Message> {
    let items = [
        (Tab::Sound, strings::tab_sound()),
        (Tab::Recording, strings::tab_recording()),
        (Tab::Storage, strings::tab_storage()),
        (Tab::Keys, strings::tab_keys()),
        (Tab::General, strings::tab_general()),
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

/// Device pick list; under it a warning when the saved device is unplugged.
fn device_list<'a>(
    app: &App,
    input: bool,
    on_select: fn(Choice) -> Message,
) -> Element<'a, Message> {
    let audio = &app.settings.audio;
    let saved = if input {
        audio.mic_device.as_deref()
    } else {
        audio.system_device.as_deref()
    };
    let options = devices::options(app.devices.as_ref(), input, saved);
    let id = if input {
        MenuId::Microphone
    } else {
        MenuId::SystemAudio
    };
    let list = app.dropdown(id, options.list, options.selected, on_select, false);
    if options.missing {
        column![list, warning(strings::device_missing_hint())]
            .spacing(8)
            .into()
    } else {
        list
    }
}

fn volume<'a>(value: u8, on_change: fn(u8) -> Message) -> Element<'a, Message> {
    column![
        label_value(strings::record_volume(), None, format!("{value}%")),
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
                strings::microphone(),
                true,
                None,
                app.switch_t(Toggle::Mic),
                Message::Toggle(Toggle::Mic)
            ),
            field(
                strings::device(),
                device_list(app, true, Message::MicDevice)
            ),
            volume(audio.mic_volume, Message::MicVolume),
            column![
                text(strings::signal_level()).color(SOFT),
                meter(
                    meter_level(app.mic_levels.before * f32::from(audio.mic_volume) / 100.0),
                    10.0
                )
            ]
            .spacing(6),
        ]
        .spacing(14),
    );
    let system = section(
        column![
            h2(strings::system_sound()),
            field(
                strings::output_device(),
                device_list(app, false, Message::OutputDevice)
            ),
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
    let levels = app.mic_levels;
    let mic_on = app.settings.audio.mic_enabled;
    let sliders = column![
        column![
            label_value(
                strings::noise_strength(),
                Some(strings::noise_strength_tip()),
                format!("{}%", ns.strength)
            ),
            slider(0..=100u8, ns.strength, Message::NoiseStrength)
                .step(5u8)
                .style(theme::range),
        ]
        .spacing(8),
        column![
            label_value(
                strings::noise_gate(),
                Some(strings::noise_gate_tip()),
                if gate == 0 {
                    strings::off().to_owned()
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
                strings::noise_release(),
                Some(strings::noise_release_tip()),
                strings::milliseconds(ns.release_ms)
            ),
            slider(0..=1000u16, ns.release_ms, Message::NoiseRelease)
                .step(50u16)
                .style(theme::range),
        ]
        .spacing(8),
        // Plays the processed mic to the output device chosen above.
        button(
            text(if app.listen_self {
                strings::listen_stop()
            } else {
                strings::listen_self()
            })
            .font(theme::font(Weight::Medium))
        )
        .height(44)
        .padding([12, 20])
        .style(theme::outline)
        .on_press_maybe(mic_on.then_some(Message::ListenSelf)),
    ]
    .spacing(20)
    .width(Length::Fill);

    let live = container(
        column![
            text(strings::live_result()).font(theme::font(Weight::Medium)),
            column![
                caption(strings::before_processing()),
                meter(meter_level(levels.before), 12.0)
            ]
            .spacing(6),
            column![
                caption(strings::after_processing()),
                meter(meter_level(levels.after), 12.0)
            ]
            .spacing(6),
            voice_probability(
                (levels.voice * 100.0).round() as u8,
                if ns.enabled { gate } else { 0 }
            ),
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
                strings::noise(),
                true,
                Some(strings::noise_tip()),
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
        caption(strings::voice_probability()),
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
            text(strings::threshold()).size(12).color(DIM).into(),
        ));
    } else {
        col = col.push(track);
    }
    col.into()
}

// ---- Recording ----

fn recording<'a>(app: &'a App, wide: bool, width: f32) -> Element<'a, Message> {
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
        strings::buffer_custom().to_owned(),
        app.custom_length,
        true,
        Message::BufferCustom,
    ));
    let mut buffer = column![
        switch_row(
            strings::buffer(),
            true,
            Some(strings::buffer_tip()),
            app.switch_t(Toggle::Buffer),
            Message::Toggle(Toggle::Buffer)
        ),
        text(strings::buffer_length_title()).color(SOFT),
        choices(lengths),
    ]
    .spacing(12);
    if app.custom_length {
        buffer = buffer.push(
            row![
                text(strings::custom_value()).color(SOFT),
                text_input("15", &app.custom_minutes)
                    .on_input(Message::CustomMinutes)
                    .width(80)
                    .padding([9, 12])
                    .style(theme::field_input),
                text(strings::minutes_up_to_60()).color(SOFT),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        );
    }
    let (picture_w, picture_h) = picture_size(app);
    buffer = buffer.push(caption(strings::buffer_estimate(
        capture.buffer_size_mb(picture_w, picture_h),
    )));
    for line in buffer_warnings(app) {
        buffer = buffer.push(line);
    }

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
    let target: Element<'a, Message> = if monitor {
        let (list, selected) = targets::monitor_options(&app.monitors, capture.monitor.as_deref());
        field(
            strings::monitor(),
            app.dropdown(MenuId::Monitor, list, selected, Message::Monitor, false),
        )
    } else {
        window_list(app)
    };
    let method_choice = |method, label: &str| {
        (
            label.to_owned(),
            capture.method == method,
            true,
            Message::CaptureMethod(method),
        )
    };
    let mut method = column![
        row![
            text(strings::capture_method()).color(SOFT),
            help(strings::capture_method_tip())
        ]
        .spacing(8)
        .align_y(Alignment::Center),
        choices(vec![
            method_choice(CaptureMethod::Wgc, strings::method_wgc()),
            method_choice(CaptureMethod::Dxgi, strings::method_dxgi()),
        ]),
    ]
    .spacing(8);
    let one_program = matches!(
        capture.window,
        kuroclip_core::settings::WindowChoice::Specific { .. }
    );
    if capture.method == CaptureMethod::Dxgi && !monitor && one_program {
        method = method.push(caption(strings::method_window_note()));
    }
    let source = column![
        h2(strings::what_to_record()),
        row![
            source_pill(strings::whole_monitor(), monitor, CaptureSource::Monitor),
            source_pill(strings::one_window(), !monitor, CaptureSource::Window),
        ]
        .spacing(6),
        target,
        method,
    ]
    .spacing(14);

    let group = |label: &'static str, tip: &'a str, items| -> Element<'a, Message> {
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
    // Until the probe finishes every codec stays clickable.
    let works = |c: Codec| {
        app.encoders
            .is_none_or(|support| support.get(video_codec(c)).is_some())
    };
    let codec = group(
        strings::codec(),
        &app.codec_tip,
        [Codec::H264, Codec::Hevc, Codec::Av1]
            .into_iter()
            .map(|c| {
                (
                    codec_name(video_codec(c)).to_owned(),
                    capture.codec == c,
                    works(c),
                    Message::Codec(c),
                )
            })
            .collect(),
    );
    let codec_warning = (!works(capture.codec)).then(|| {
        warning(strings::codec_unavailable(codec_name(video_codec(
            capture.codec,
        ))))
    });
    let fps = group(
        strings::fps(),
        strings::fps_tip(),
        [30u16, 60, 120, 144]
            .into_iter()
            .map(|f| (f.to_string(), capture.fps == f, true, Message::Fps(f)))
            .collect(),
    );
    let quality = group(
        strings::quality(),
        strings::quality_tip(),
        [
            (Quality::Low, strings::quality_low()),
            (Quality::Medium, strings::quality_medium()),
            (Quality::High, strings::quality_high()),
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
        strings::container(),
        strings::container_tip(),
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
    let video = section(
        column![h2(strings::video()), groups]
            .push(codec_warning)
            .spacing(20),
    );

    column![pair(wide, section(buffer), section(source)), video]
        .spacing(16)
        .into()
}

/// "Active game" plus every open window, with icons; the picked one is highlighted.
fn window_list(app: &App) -> Element<'_, Message> {
    use iced::widget::image;
    use kuroclip_core::settings::WindowChoice;

    let saved = &app.settings.capture.window;
    let entry = |icon: Element<'static, Message>,
                 title: String,
                 hint: String,
                 active: bool,
                 choice: WindowChoice|
     -> Element<'static, Message> {
        button(
            row![
                container(icon).width(24).center_x(24),
                column![
                    text(title).wrapping(text::Wrapping::None),
                    text(hint)
                        .size(12)
                        .color(MUTED)
                        .wrapping(text::Wrapping::None),
                ]
                .spacing(2)
                .width(Length::Fill),
            ]
            .spacing(12)
            .align_y(Alignment::Center),
        )
        .width(Length::Fill)
        .padding([8, 12])
        .style(theme::choice(active))
        .on_press(Message::PickWindow(choice))
        .into()
    };
    let blank = || -> Element<'static, Message> { Space::new().width(20).height(20).into() };

    let mut rows = column![entry(
        icon(icons::LOGO, 18.0, SOFT).into(),
        strings::active_game().to_owned(),
        strings::active_game_hint().to_owned(),
        *saved == WindowChoice::ActiveGame,
        WindowChoice::ActiveGame,
    )]
    .spacing(4);
    if let Some(title) = targets::missing_saved(&app.windows, saved) {
        let hint = match saved {
            WindowChoice::Specific { exe, .. } => exe.clone(),
            WindowChoice::ActiveGame => String::new(),
        };
        rows = rows.push(entry(blank(), title, hint, true, saved.clone()));
    }
    for window in &app.windows {
        let picture: Element<'static, Message> = match &window.icon {
            Some(handle) => image(handle.clone()).width(20).height(20).into(),
            None => blank(),
        };
        rows = rows.push(entry(
            picture,
            window.title.clone(),
            window.exe.clone(),
            window.is(saved),
            window.choice(),
        ));
    }
    if app.windows.is_empty() {
        rows = rows.push(caption(strings::no_windows()));
    }
    column![
        row![
            text(strings::window()).color(SOFT).width(Length::Fill),
            button(text(strings::refresh_windows()).size(13))
                .padding([6, 12])
                .style(theme::outline)
                .on_press(Message::RefreshTargets),
        ]
        .align_y(Alignment::Center),
        scrollable(rows).height(Length::Shrink).height(280),
    ]
    .spacing(8)
    .into()
}

// ---- Storage ----

fn storage(app: &App, wide: bool) -> Element<'_, Message> {
    let store = &app.settings.storage;
    let mut folders =
        column![container(h2(strings::folders())).padding(iced::padding::bottom(10))].spacing(0);
    for folder in Folder::ALL {
        let label = match folder {
            Folder::Clips => strings::folder_clips(),
            Folder::Screenshots => strings::folder_shots(),
            Folder::Discord => strings::folder_discord(),
            Folder::Buffer => strings::folder_buffer(),
        };
        let path = app.folder(folder).display().to_string();
        let mut info = column![text(label), caption(path)]
            .spacing(2)
            .width(Length::Fill);
        if folder == Folder::Buffer {
            for line in buffer_warnings(app) {
                info = info.push(container(line).padding(iced::padding::top(6)));
            }
        }
        let mut line = row![info].spacing(8).align_y(Alignment::Center);
        let default = folder.default_in(&app.default_storage);
        if !same_folder(app.folder(folder), default) {
            line = line.push(reset_folder_button(folder, default));
        }
        line = line.push(
            button(text(strings::change()))
                .height(36)
                .padding([8, 14])
                .style(theme::outline)
                .on_press(Message::PickFolder(folder)),
        );
        folders = folders
            .push(divider())
            .push(container(line).padding([10, 0]));
    }

    let used = total_size(&app.items);
    let usage = usage_level(used, super::cleanup::limit_bytes(store.limit_gb));
    let mut usage_line = row![caption(strings::storage_usage(used, store.limit_gb))]
        .spacing(12)
        .align_y(Alignment::Center);
    if store.limit_enabled {
        usage_line = usage_line.push(space().width(Length::Fill)).push(
            button(text(strings::clean()))
                .height(36)
                .padding([8, 14])
                .style(theme::outline)
                .on_press(Message::OpenCleanup),
        );
    }
    let usage_warning = match (store.limit_enabled, usage) {
        (true, Usage::Near) => Some(warning(strings::limit_near())),
        (true, Usage::Over) => Some(warning(strings::limit_over())),
        _ => None,
    };
    let limit = column![
        switch_row(
            strings::limit(),
            true,
            Some(strings::limit_tip()),
            app.switch_t(Toggle::Limit),
            Message::Toggle(Toggle::Limit)
        ),
        label_value(
            strings::not_more_than(),
            None,
            strings::gigabytes(store.limit_gb)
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
        usage_line,
    ]
    .push(usage_warning)
    .push(divider())
    .push(
        row![
            text(strings::shot_format()).width(Length::Fill),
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
    )
    .spacing(14);

    pair(wide, section(folders), section(limit))
}

/// Round "↺" button that puts a folder back to its default; the tooltip shows where.
/// The default goes through the same write check as a folder picked in the dialog.
fn reset_folder_button<'a>(folder: Folder, default: &std::path::Path) -> Element<'a, Message> {
    let reset = button(
        container(icon(icons::RESET, 16.0, theme::WHITE))
            .center_x(Length::Fill)
            .center_y(Length::Fill),
    )
    .width(36)
    .height(36)
    .padding(0)
    .style(theme::outline)
    .on_press(Message::FolderPicked(folder, Some(default.to_path_buf())));
    let bubble = container(
        text(strings::reset_folder(&default.display().to_string()))
            .size(12)
            .line_height(1.5),
    )
    .padding([10, 12])
    .max_width(320)
    .style(theme::tooltip);
    tooltip(reset, bubble, tooltip::Position::Top).gap(8).into()
}

// ---- Keys ----

fn action_name(key: Hotkey) -> &'static str {
    match key {
        Hotkey::SaveClip => strings::key_save_clip(),
        Hotkey::Record => strings::key_record(),
        Hotkey::Screenshot => strings::key_screenshot(),
        Hotkey::Overlay => strings::key_overlay(),
    }
}

/// Why the last combo was refused, with "Поменять местами" for a duplicate.
fn key_issue<'a>(key: Hotkey, issue: &Issue) -> Element<'a, Message> {
    match issue {
        Issue::Duplicate { other, combo } => row![
            warning(strings::key_duplicate(combo, action_name(*other))),
            space().width(Length::Fill),
            button(text(strings::swap()).size(13))
                .height(32)
                .padding([6, 12])
                .style(theme::outline)
                .on_press(Message::SwapHotkeys(key, *other)),
        ]
        .spacing(12)
        .align_y(Alignment::Center)
        .into(),
        Issue::Reserved(combo) => warning(strings::key_reserved(combo)),
        Issue::NeedsModifier(combo) => warning(strings::key_needs_modifier(combo)),
        Issue::Taken(combo) => warning(strings::key_taken(combo)),
    }
}

fn keys(app: &App) -> Element<'_, Message> {
    let mut list = column![container(h2(strings::hotkeys())).padding(iced::padding::bottom(10))];
    for key in Hotkey::ALL {
        let label = action_name(key);
        let listening = app.listening == Some(key);
        let t = app.anims.t(AnimKey::Hotkey(key), listening, app.now);
        let shown = if listening {
            strings::press_keys()
        } else {
            app.hotkey(key)
        };
        let key_row = row![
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
        .align_y(Alignment::Center);
        let mut block = column![key_row].spacing(10).padding([12, 0]);
        if let Some(issue) = app.key_issues.get(&key) {
            block = block.push(key_issue(key, issue));
        }
        list = list.push(divider()).push(block);
    }
    list = list.push(
        container(
            button(text(strings::reset_defaults()))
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
            strings::autostart(),
            Some(strings::autostart_tip()),
        ),
        (
            Toggle::Tray,
            strings::close_to_tray(),
            Some(strings::close_to_tray_tip()),
        ),
        (Toggle::SaveSound, strings::save_sound(), None),
        (Toggle::SaveNotify, strings::save_notify(), None),
        (
            Toggle::CopyDiscord,
            strings::copy_discord(),
            Some(strings::copy_discord_tip()),
        ),
        (
            Toggle::PreviewSound,
            strings::preview_sound(),
            Some(strings::preview_sound_tip()),
        ),
        (
            Toggle::OverlayRec,
            strings::overlay_show_rec(),
            Some(strings::overlay_tip()),
        ),
        (Toggle::OverlayToasts, strings::overlay_show_toasts(), None),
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
    let link = |label: &'static str, message: Message| {
        button(text(label))
            .height(36)
            .padding([8, 14])
            .style(theme::outline)
            .on_press(message)
    };
    let about = column![
        container(h2(strings::about())).padding(iced::padding::bottom(10)),
        divider(),
        container(
            column![
                text(strings::about_version(env!("CARGO_PKG_VERSION"))),
                caption(strings::about_license()),
            ]
            .spacing(4)
        )
        .padding([12, 0]),
        row![
            link(strings::about_source(), Message::OpenSourcePage),
            link(strings::about_licenses(), Message::OpenLicenses),
            link(strings::about_logs(), Message::OpenLogs),
        ]
        .spacing(8),
    ];
    container(
        column![
            container(language(app))
                .padding([20, 22])
                .width(Length::Fill)
                .style(theme::glass(theme::RADIUS_SECTION)),
            container(list)
                .padding([10, 22])
                .width(Length::Fill)
                .style(theme::glass(theme::RADIUS_SECTION)),
            container(appearance(app))
                .padding([20, 22])
                .width(Length::Fill)
                .style(theme::glass(theme::RADIUS_SECTION)),
            container(about)
                .padding([20, 22])
                .width(Length::Fill)
                .style(theme::glass(theme::RADIUS_SECTION)),
        ]
        .spacing(16),
    )
    .max_width(NARROW)
    .into()
}

/// "As in Windows", English or Russian; the switch shows at once.
fn language(app: &App) -> Element<'_, Message> {
    let current = app.settings.general.language;
    let options = [Language::System, Language::English, Language::Russian]
        .into_iter()
        .map(|option| {
            (
                strings::language_option(option),
                option == current,
                true,
                Message::Language(option),
            )
        })
        .collect();
    column![
        row![h2(strings::language_title()), help(strings::language_tip())]
            .spacing(8)
            .align_y(Alignment::Center),
        choices(options),
    ]
    .spacing(14)
    .into()
}

/// The background switch and, while it is on, which picture is used.
fn appearance(app: &App) -> Element<'_, Message> {
    let general = &app.settings.general;
    let mut block = column![
        container(h2(strings::appearance())).padding(iced::padding::bottom(10)),
        divider(),
        container(switch_row(
            strings::background(),
            false,
            Some(strings::background_tip()),
            app.switch_t(Toggle::Background),
            Message::Toggle(Toggle::Background),
        ))
        .center_y(60),
    ];
    if general.background {
        let name = general
            .background_image
            .as_deref()
            .and_then(|path| path.file_name())
            .map_or_else(
                || strings::background_built_in().to_owned(),
                |name| name.to_string_lossy().into_owned(),
            );
        let info = column![text(strings::background_picture()), caption(name)]
            .spacing(2)
            .width(Length::Fill);
        let mut line = row![info].spacing(8).align_y(Alignment::Center);
        if general.background_image.is_some() {
            line = line.push(reset_background_button());
        }
        line = line.push(
            button(text(strings::change()))
                .height(36)
                .padding([8, 14])
                .style(theme::outline)
                .on_press(Message::PickBackground),
        );
        block = block.push(divider()).push(container(line).padding([10, 0]));

        // The slider shows transparency; the setting keeps how much of the picture shows.
        let transparency = 100 - general.background_opacity;
        let strength = column![
            label_value(
                strings::background_transparency(),
                None,
                format!("{transparency} %")
            ),
            slider(0..=100 - BACKGROUND_OPACITY_MIN, transparency, |t| {
                Message::BackgroundOpacity(100 - t)
            })
            .step(5u8)
            .style(theme::range),
        ]
        .spacing(14);
        block = block
            .push(divider())
            .push(container(strength).padding(iced::padding::top(14)));
    }
    block.into()
}

/// Round "↺" button that brings back the built-in picture.
fn reset_background_button<'a>() -> Element<'a, Message> {
    let reset = button(
        container(icon(icons::RESET, 16.0, theme::WHITE))
            .center_x(Length::Fill)
            .center_y(Length::Fill),
    )
    .width(36)
    .height(36)
    .padding(0)
    .style(theme::outline)
    .on_press(Message::ResetBackground);
    let bubble = container(text(strings::background_reset()).size(12).line_height(1.5))
        .padding([10, 12])
        .max_width(320)
        .style(theme::tooltip);
    tooltip(reset, bubble, tooltip::Position::Top).gap(8).into()
}
