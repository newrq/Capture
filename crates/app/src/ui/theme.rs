//! Colors, fonts and widget styles from the approved mockups (`docs/PLAN.md`, section 8).

use iced::font::{Family, Weight};
use iced::widget::{button, container, scrollable, slider, text_editor, text_input};
use iced::{Background, Border, Color, Font, Shadow, Theme, Vector, border, theme};

pub const INK: Color = Color::from_rgb8(0x0B, 0x0B, 0x0B);
pub const PANEL: Color = Color::from_rgb8(0x1A, 0x1A, 0x1A);
pub const LINE: Color = Color::from_rgb8(0x33, 0x33, 0x33);
pub const MUTED: Color = Color::from_rgb8(0x6B, 0x6B, 0x6B);
pub const SOFT: Color = Color::from_rgb8(0xD9, 0xD9, 0xD9);
pub const WHITE: Color = Color::WHITE;
/// Tertiary text; lighter than `MUTED` so small text keeps enough contrast.
pub const DIM: Color = Color::from_rgb8(0x9A, 0x9A, 0x9A);

pub const RADIUS_PANEL: f32 = 28.0;
pub const RADIUS_SECTION: f32 = 24.0;
pub const RADIUS_CARD: f32 = 22.0;
pub const RADIUS_THUMB: f32 = 16.0;
pub const PILL: f32 = 999.0;

/// Onest (SIL OFL 1.1, `assets/fonts/OFL.txt`), embedded into the binary.
pub const FAMILY: &str = "Onest";

/// Static weights used by the UI: Light, Regular, Medium and SemiBold.
pub const FONT_FILES: [&[u8]; 4] = [
    include_bytes!("../../assets/fonts/Onest-Light.ttf"),
    include_bytes!("../../assets/fonts/Onest-Regular.ttf"),
    include_bytes!("../../assets/fonts/Onest-Medium.ttf"),
    include_bytes!("../../assets/fonts/Onest-SemiBold.ttf"),
];

pub const FONT: Font = Font {
    family: Family::Name(FAMILY),
    ..Font::DEFAULT
};

pub fn font(weight: Weight) -> Font {
    Font { weight, ..FONT }
}

pub fn app_theme() -> Theme {
    Theme::custom("Kuroclip", palette(INK))
}

/// The same look on a see-through window: overlay windows draw their own rounded panels.
pub fn overlay_theme() -> Theme {
    Theme::custom("Kuroclip overlay", palette(Color::TRANSPARENT))
}

fn palette(background: Color) -> theme::Palette {
    theme::Palette {
        background,
        text: WHITE,
        primary: WHITE,
        success: SOFT,
        warning: SOFT,
        danger: SOFT,
    }
}

pub const fn alpha(color: Color, a: f32) -> Color {
    Color { a, ..color }
}

/// White with the given opacity; most borders and fills in the mockups are built from it.
pub const fn white(a: f32) -> Color {
    alpha(WHITE, a)
}

pub fn mix(from: Color, to: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    Color {
        r: from.r + (to.r - from.r) * t,
        g: from.g + (to.g - from.g) * t,
        b: from.b + (to.b - from.b) * t,
        a: from.a + (to.a - from.a) * t,
    }
}

fn line(color: Color, radius: f32) -> Border {
    Border {
        color,
        width: 1.0,
        radius: radius.into(),
    }
}

// ---- containers ----

/// Frosted panel: sidebar, sections, search field.
pub fn glass(radius: f32) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(alpha(PANEL, 0.46).into()),
        border: line(white(0.08), radius),
        ..container::Style::default()
    }
}

/// Darker inset block inside a panel (disk usage card, live meters).
pub fn well(radius: f32) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(alpha(INK, 0.4).into()),
        border: line(white(0.06), radius),
        ..container::Style::default()
    }
}

pub fn card(hover: f32) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(mix(alpha(PANEL, 0.34), alpha(LINE, 0.5), hover).into()),
        border: line(mix(white(0.06), white(0.16), hover), RADIUS_CARD),
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.35 * hover),
            offset: Vector::new(0.0, 10.0),
            blur_radius: 30.0,
        },
        ..container::Style::default()
    }
}

pub fn fill(color: Color, radius: f32) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: Some(color.into()),
        border: border::rounded(radius),
        ..container::Style::default()
    }
}

pub fn badge(_: &Theme) -> container::Style {
    container::Style {
        background: Some(alpha(INK, 0.6).into()),
        border: border::rounded(PILL),
        text_color: Some(WHITE),
        ..container::Style::default()
    }
}

pub fn tooltip(_: &Theme) -> container::Style {
    container::Style {
        background: Some(alpha(PANEL, 0.96).into()),
        border: line(white(0.12), 14.0),
        text_color: Some(SOFT),
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.5),
            offset: Vector::new(0.0, 16.0),
            blur_radius: 40.0,
        },
        ..container::Style::default()
    }
}

pub fn divider(_: &Theme) -> container::Style {
    container::Style {
        background: Some(white(0.07).into()),
        ..container::Style::default()
    }
}

// ---- buttons ----

fn hovered(status: button::Status) -> bool {
    matches!(status, button::Status::Hovered | button::Status::Pressed)
}

/// Segment of a pill group (tabs, filters). `t` is the selection animation, 0..=1.
pub fn segment(t: f32) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let idle = if hovered(status) {
            white(0.06)
        } else {
            Color::TRANSPARENT
        };
        button::Style {
            background: Some(mix(idle, WHITE, t).into()),
            text_color: mix(SOFT, INK, t),
            border: border::rounded(PILL),
            ..button::Style::default()
        }
    }
}

/// Sidebar navigation item.
pub fn nav(t: f32) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let idle = if hovered(status) {
            white(0.06)
        } else {
            Color::TRANSPARENT
        };
        button::Style {
            background: Some(mix(idle, WHITE, t).into()),
            text_color: mix(SOFT, INK, t),
            border: border::rounded(16.0),
            ..button::Style::default()
        }
    }
}

/// Tag item in the sidebar tree.
pub fn tag_item(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: Some(
            if active {
                white(0.1)
            } else if hovered(status) {
                white(0.05)
            } else {
                Color::TRANSPARENT
            }
            .into(),
        ),
        text_color: if active { WHITE } else { SOFT },
        border: border::rounded(12.0),
        ..button::Style::default()
    }
}

/// Choice pill with an outline (buffer length, codec, fps).
pub fn choice(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let disabled = matches!(status, button::Status::Disabled);
        let (bg, fg, edge) = if active {
            (WHITE, INK, WHITE)
        } else if hovered(status) {
            (white(0.06), WHITE, white(0.24))
        } else {
            (Color::TRANSPARENT, SOFT, white(0.16))
        };
        button::Style {
            background: Some(bg.into()),
            text_color: if disabled { alpha(fg, 0.35) } else { fg },
            border: line(if disabled { white(0.06) } else { edge }, PILL),
            ..button::Style::default()
        }
    }
}

/// Transparent pill with a thin outline.
pub fn outline(_: &Theme, status: button::Status) -> button::Style {
    let disabled = matches!(status, button::Status::Disabled);
    button::Style {
        background: Some(
            if hovered(status) {
                white(0.06)
            } else {
                Color::TRANSPARENT
            }
            .into(),
        ),
        text_color: if disabled { DIM } else { WHITE },
        border: line(white(if disabled { 0.08 } else { 0.14 }), PILL),
        ..button::Style::default()
    }
}

/// Glass pill used in the library header.
pub fn glass_button(_: &Theme, status: button::Status) -> button::Style {
    button::Style {
        background: Some(alpha(PANEL, if hovered(status) { 0.7 } else { 0.46 }).into()),
        text_color: WHITE,
        border: line(white(0.08), PILL),
        ..button::Style::default()
    }
}

pub fn primary(_: &Theme, status: button::Status) -> button::Style {
    if status == button::Status::Disabled {
        return button::Style {
            background: Some(alpha(WHITE, 0.12).into()),
            text_color: MUTED,
            border: border::rounded(PILL),
            ..button::Style::default()
        };
    }
    button::Style {
        background: Some(if hovered(status) { SOFT } else { WHITE }.into()),
        text_color: INK,
        border: border::rounded(PILL),
        ..button::Style::default()
    }
}

/// Record button. `t` is the recording glow, 0 when idle and 1 while recording.
pub fn record(t: f32) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let idle = alpha(LINE, if hovered(status) { 0.7 } else { 0.5 });
        button::Style {
            background: Some(mix(idle, alpha(SOFT, 0.18), t).into()),
            text_color: WHITE,
            border: line(mix(white(0.14), white(0.75), t), PILL),
            shadow: Shadow {
                color: alpha(SOFT, 0.38 * t),
                offset: Vector::ZERO,
                blur_radius: 28.0 * t,
            },
            ..button::Style::default()
        }
    }
}

/// Hotkey field; glows while it waits for a key combination.
pub fn hotkey(t: f32) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let idle = alpha(INK, if hovered(status) { 0.6 } else { 0.4 });
        button::Style {
            background: Some(mix(idle, alpha(SOFT, 0.16), t).into()),
            text_color: WHITE,
            border: line(mix(white(0.14), white(0.75), t), PILL),
            shadow: Shadow {
                color: alpha(SOFT, 0.3 * t),
                offset: Vector::ZERO,
                blur_radius: 24.0 * t,
            },
            ..button::Style::default()
        }
    }
}

/// Round icon button over a thumbnail.
pub fn float_icon(_: &Theme, status: button::Status) -> button::Style {
    button::Style {
        background: Some(alpha(INK, if hovered(status) { 0.75 } else { 0.5 }).into()),
        text_color: WHITE,
        border: line(white(0.14), PILL),
        ..button::Style::default()
    }
}

/// Window controls (minimize, maximize, close).
pub fn window_control(close: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| button::Style {
        background: hovered(status)
            .then(|| Background::from(if close { alpha(SOFT, 0.2) } else { white(0.08) })),
        text_color: if hovered(status) { WHITE } else { SOFT },
        border: border::rounded(10.0),
        ..button::Style::default()
    }
}

/// Switch track. `t` is the on-state animation.
pub fn switch_track(t: f32) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, _| button::Style {
        background: Some(mix(LINE, WHITE, t).into()),
        border: border::rounded(PILL),
        ..button::Style::default()
    }
}

pub fn help_icon(_: &Theme) -> container::Style {
    container::Style {
        border: line(white(0.22), PILL),
        text_color: Some(SOFT),
        ..container::Style::default()
    }
}

// ---- inputs ----

pub fn bare_input(_: &Theme, _: text_input::Status) -> text_input::Style {
    text_input::Style {
        background: Color::TRANSPARENT.into(),
        border: Border::default(),
        icon: DIM,
        placeholder: DIM,
        value: WHITE,
        selection: white(0.25),
    }
}

pub fn field_input(_: &Theme, status: text_input::Status) -> text_input::Style {
    let focused = matches!(status, text_input::Status::Focused { .. });
    text_input::Style {
        background: alpha(INK, 0.45).into(),
        border: line(white(if focused { 0.4 } else { 0.14 }), 12.0),
        icon: DIM,
        placeholder: DIM,
        value: WHITE,
        selection: white(0.25),
    }
}

pub fn range(_: &Theme, status: slider::Status) -> slider::Style {
    let grab = matches!(status, slider::Status::Hovered | slider::Status::Dragged);
    slider::Style {
        rail: slider::Rail {
            backgrounds: (WHITE.into(), white(0.12).into()),
            width: 4.0,
            border: border::rounded(PILL),
        },
        handle: slider::Handle {
            shape: slider::HandleShape::Circle {
                radius: if grab { 9.0 } else { 8.0 },
            },
            background: WHITE.into(),
            border_width: 0.0,
            border_color: Color::TRANSPARENT,
        },
    }
}

pub fn scroll(_: &Theme, status: scrollable::Status) -> scrollable::Style {
    let active = !matches!(status, scrollable::Status::Active { .. });
    let rail = scrollable::Rail {
        background: None,
        border: Border::default(),
        scroller: scrollable::Scroller {
            background: white(if active { 0.22 } else { 0.1 }).into(),
            border: border::rounded(PILL),
        },
    };
    scrollable::Style {
        container: container::Style::default(),
        vertical_rail: rail,
        horizontal_rail: rail,
        gap: None,
        auto_scroll: scrollable::AutoScroll {
            background: alpha(PANEL, 0.9).into(),
            border: border::rounded(PILL),
            shadow: Shadow::default(),
            icon: WHITE,
        },
    }
}

// ---- clip settings panel and toast ----

/// The sliding clip settings panel.
pub fn drawer(_: &Theme) -> container::Style {
    container::Style {
        background: Some(alpha(PANEL, 0.96).into()),
        border: line(white(0.1), RADIUS_PANEL),
        shadow: Shadow {
            color: alpha(Color::BLACK, 0.5),
            offset: Vector::new(0.0, 30.0),
            blur_radius: 80.0,
        },
        ..container::Style::default()
    }
}

/// Multi-line field, same look as `field_input`.
pub fn field_editor(_: &Theme, status: text_editor::Status) -> text_editor::Style {
    let focused = matches!(status, text_editor::Status::Focused { .. });
    text_editor::Style {
        background: alpha(INK, 0.45).into(),
        border: line(white(if focused { 0.4 } else { 0.14 }), 12.0),
        placeholder: DIM,
        value: WHITE,
        selection: white(0.25),
    }
}

/// Dashed-looking pill for typing a new tag.
pub fn tag_input(_: &Theme, status: text_input::Status) -> text_input::Style {
    let focused = matches!(status, text_input::Status::Focused { .. });
    text_input::Style {
        background: Color::TRANSPARENT.into(),
        border: line(white(if focused { 0.4 } else { 0.2 }), PILL),
        icon: DIM,
        placeholder: DIM,
        value: WHITE,
        selection: white(0.25),
    }
}

/// Small round "x" inside a tag chip.
pub fn chip_x(_: &Theme, status: button::Status) -> button::Style {
    button::Style {
        background: hovered(status).then(|| white(0.12).into()),
        text_color: SOFT,
        border: border::rounded(PILL),
        ..button::Style::default()
    }
}

/// Pill at the bottom of the window with a short message.
pub fn toast(_: &Theme) -> container::Style {
    container::Style {
        background: Some(alpha(PANEL, 0.92).into()),
        border: line(white(0.12), PILL),
        shadow: Shadow {
            color: alpha(Color::BLACK, 0.45),
            offset: Vector::new(0.0, 20.0),
            blur_radius: 50.0,
        },
        text_color: Some(WHITE),
        ..container::Style::default()
    }
}

/// Dark glass over a thumbnail, used by the delete confirmation.
pub fn confirm_scrim(_: &Theme) -> container::Style {
    container::Style {
        background: Some(alpha(INK, 0.8).into()),
        border: border::rounded(RADIUS_THUMB),
        text_color: Some(WHITE),
        ..container::Style::default()
    }
}

/// Square tick box in the cleanup list.
pub fn check_box(on: bool) -> impl Fn(&Theme) -> container::Style {
    move |_| container::Style {
        background: on.then(|| WHITE.into()),
        border: line(if on { WHITE } else { white(0.3) }, 7.0),
        ..container::Style::default()
    }
}

// ---- select boxes (ui/dropdown.rs) ----

/// The head of a select box; `glass` is the pill in the library header.
pub fn select_head(glass: bool, open: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let lit = open || matches!(status, button::Status::Hovered | button::Status::Pressed);
        let (background, border, text_color) = if glass {
            (
                alpha(PANEL, if lit { 0.7 } else { 0.46 }),
                line(white(0.08), PILL),
                SOFT,
            )
        } else {
            (
                alpha(INK, if lit { 0.6 } else { 0.45 }),
                line(white(if lit { 0.24 } else { 0.12 }), 14.0),
                WHITE,
            )
        };
        button::Style {
            background: Some(background.into()),
            text_color,
            border,
            ..button::Style::default()
        }
    }
}

/// The floating list of a select box.
pub fn menu_panel(_: &Theme) -> container::Style {
    container::Style {
        background: Some(alpha(PANEL, 0.97).into()),
        border: line(white(0.1), 16.0),
        text_color: Some(WHITE),
        shadow: Shadow {
            color: Color::from_rgba(0.0, 0.0, 0.0, 0.45),
            offset: Vector::new(0.0, 24.0),
            blur_radius: 60.0,
        },
        ..container::Style::default()
    }
}

/// One line of the list; the chosen one keeps a soft highlight.
pub fn menu_item(chosen: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_, status| {
        let hovered = matches!(status, button::Status::Hovered | button::Status::Pressed);
        let fill = match (chosen, hovered) {
            (_, true) => Some(white(0.1).into()),
            (true, false) => Some(white(0.06).into()),
            (false, false) => None,
        };
        button::Style {
            background: fill,
            text_color: WHITE,
            border: border::rounded(10.0),
            ..button::Style::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mix_hits_both_ends_and_clamps() {
        assert_eq!(mix(INK, WHITE, 0.0), INK);
        assert_eq!(mix(INK, WHITE, 1.0), WHITE);
        assert_eq!(mix(INK, WHITE, 2.0), WHITE);
    }
}
