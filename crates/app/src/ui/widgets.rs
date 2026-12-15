//! Reusable pieces of the Kuroclip look: switches, help tooltips, sections, meters.

use iced::font::Weight;
use iced::widget::{Space, button, container, row, space, text, tooltip};
use iced::{Alignment, Color, Element, Length};

use super::theme::{self, DIM, INK, SOFT, mix, white};

/// On/off switch. `t` is the animated position, 0 = off, 1 = on.
pub fn switch<'a, M: Clone + 'a>(t: f32, on_toggle: M) -> Element<'a, M> {
    let knob = container(Space::new())
        .width(20)
        .height(20)
        .style(theme::fill(mix(SOFT, INK, t), theme::PILL));
    button(row![space().width(18.0 * t), knob])
        .width(44)
        .height(26)
        .padding(3)
        .style(theme::switch_track(t))
        .on_press(on_toggle)
        .into()
}

/// A short warning line with a "!" mark, in the monochrome palette.
pub fn warning<'a, M: 'a>(message: impl text::IntoFragment<'a>) -> Element<'a, M> {
    let mark = container(text("!").size(11).font(theme::font(Weight::Semibold)))
        .width(18)
        .height(18)
        .center_x(18)
        .center_y(18)
        .style(theme::help_icon);
    row![mark, text(message).size(12).color(SOFT)]
        .spacing(8)
        .align_y(Alignment::Center)
        .into()
}

/// "?" mark that shows a short explanation on hover.
pub fn help<'a, M: 'a>(tip: &'a str) -> Element<'a, M> {
    let mark = container(text("?").size(12).font(theme::font(Weight::Semibold)))
        .width(24)
        .height(24)
        .center_x(24)
        .center_y(24)
        .style(theme::help_icon);
    let bubble = container(text(tip).size(12).line_height(1.5))
        .padding([10, 12])
        .max_width(260)
        .style(theme::tooltip);
    tooltip(mark, bubble, tooltip::Position::Top).gap(10).into()
}

/// Glass section of the settings screen.
pub fn section<'a, M: 'a>(content: impl Into<Element<'a, M>>) -> Element<'a, M> {
    container(content)
        .padding(22)
        .width(Length::Fill)
        .style(theme::glass(theme::RADIUS_SECTION))
        .into()
}

pub fn h2<'a, M: 'a>(label: &'a str) -> Element<'a, M> {
    text(label)
        .size(18)
        .font(theme::font(Weight::Medium))
        .into()
}

/// Title row of a block that can be turned off: title, optional "?", switch on the right.
pub fn switch_row<'a, M: Clone + 'a>(
    label: &'a str,
    big: bool,
    tip: Option<&'a str>,
    t: f32,
    on_toggle: M,
) -> Element<'a, M> {
    let title = if big {
        text(label).size(18).font(theme::font(Weight::Medium))
    } else {
        text(label).size(14)
    };
    let mut line = row![title].spacing(10).align_y(Alignment::Center);
    if let Some(tip) = tip {
        line = line.push(help(tip));
    }
    line.push(space().width(Length::Fill))
        .push(switch(t, on_toggle))
        .into()
}

/// Label on the left, value on the right; used above sliders.
pub fn label_value<'a, M: 'a>(
    label: &'a str,
    tip: Option<&'a str>,
    value: String,
) -> Element<'a, M> {
    let mut line = row![text(label).color(SOFT)]
        .spacing(8)
        .align_y(Alignment::Center);
    if let Some(tip) = tip {
        line = line.push(help(tip));
    }
    line.push(space().width(Length::Fill))
        .push(text(value).color(theme::WHITE))
        .into()
}

/// Caption in dim text.
pub fn caption<'a, M: 'a>(label: impl text::IntoFragment<'a>) -> Element<'a, M> {
    text(label).size(12).color(DIM).into()
}

/// Segmented level meter, `level` 0..=1.
pub fn meter<'a, M: 'a>(level: f32, height: f32) -> Element<'a, M> {
    const SEGMENTS: usize = 24;
    let cells = (0..SEGMENTS).map(|i| {
        let lit = (i as f32) / (SEGMENTS as f32) < level;
        let color = match (lit, i > 19) {
            (true, true) => theme::WHITE,
            (true, false) => SOFT,
            _ => white(0.08),
        };
        container(Space::new())
            .width(Length::Fill)
            .height(height)
            .style(theme::fill(color, 2.0))
            .into()
    });
    row(cells).spacing(3).into()
}

/// Thin horizontal progress bar, `ratio` 0..=1.
pub fn bar<'a, M: 'a>(ratio: f32, height: f32, color: Color) -> Element<'a, M> {
    let ratio = ratio.clamp(0.0, 1.0);
    let filled = (ratio * 1000.0).round() as u16;
    let mut track = row![].height(height);
    if filled > 0 {
        track = track.push(
            container(Space::new())
                .width(Length::FillPortion(filled))
                .height(height)
                .style(theme::fill(color, theme::PILL)),
        );
    }
    if filled < 1000 {
        track = track.push(space().width(Length::FillPortion(1000 - filled)));
    }
    container(track)
        .width(Length::Fill)
        .style(theme::fill(white(0.1), theme::PILL))
        .into()
}

/// Group of choice pills; `items` are (label, active, enabled, message).
pub fn choices<'a, M: Clone + 'a>(items: Vec<(String, bool, bool, M)>) -> Element<'a, M> {
    let pills = items.into_iter().map(|(label, active, enabled, msg)| {
        button(text(label).font(theme::font(Weight::Medium)))
            .height(38)
            .padding([9, 14])
            .style(theme::choice(active))
            .on_press_maybe(enabled.then_some(msg))
            .into()
    });
    row(pills).spacing(6).wrap().into()
}

/// Thin divider line.
pub fn divider<'a, M: 'a>() -> Element<'a, M> {
    container(Space::new())
        .width(Length::Fill)
        .height(1)
        .style(theme::divider)
        .into()
}
