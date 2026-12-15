//! The HUD over the game: the "REC" pill while recording and "saved" notices.
//! It never takes focus and lets every click through. Layout follows the
//! "Overlay: in game" mockup (docs/design/Capture-HUD.png).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use iced::font::Weight;
use iced::widget::{Space, column, container, row, text};
use iced::{Alignment, Border, Color, Element, Length, Shadow, Vector};

use super::super::icons::{self, icon};
use super::super::theme::{self, DIM, SOFT, WHITE, alpha, white};
use super::super::{App, Message, strings};

/// Logical size of the HUD window: the pill and one notice under it.
pub const WIDTH: f32 = 340.0;
pub const HEIGHT: f32 = 150.0;
/// How long a notice stays.
pub const TOAST_FOR: Duration = Duration::from_secs(4);

/// What was saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SavedKind {
    Clip,
    Screenshot,
    Recording,
}

/// A "saved" notice.
#[derive(Debug, Clone)]
pub struct Toast {
    pub kind: SavedKind,
    pub path: PathBuf,
    /// Size, format: filled in once the file has been looked at.
    pub detail: Option<String>,
    pub since: Instant,
}

impl Toast {
    /// 0 off screen, 1 in place: slides in, stays, slides out.
    pub fn t(&self, now: Instant) -> f32 {
        let slide = super::slide().as_secs_f32();
        let age = now.saturating_duration_since(self.since).as_secs_f32();
        let total = TOAST_FOR.as_secs_f32();
        if slide <= 0.0 {
            return if age < total { 1.0 } else { 0.0 };
        }
        let rise = (age / slide).min(1.0);
        let fall = ((total - age) / slide).clamp(0.0, 1.0);
        rise.min(fall)
    }

    pub fn is_over(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.since) >= TOAST_FOR
    }

    pub fn title(&self) -> &'static str {
        match self.kind {
            SavedKind::Clip => strings::overlay_clip_saved(),
            SavedKind::Screenshot => strings::overlay_shot_done(),
            SavedKind::Recording => strings::overlay_recording_saved(),
        }
    }
}

/// What decides whether the HUD shows and what is in it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Inputs {
    /// A recording the engine has confirmed (its file is open).
    pub recording: bool,
    /// The "show REC" setting.
    pub rec_setting: bool,
    /// The main Kuroclip window is in front: it shows all this itself.
    pub main_focused: bool,
    pub panel_open: bool,
    /// A notice is on (or sliding out).
    pub toast: bool,
}

pub fn rec_visible(i: Inputs) -> bool {
    i.recording && i.rec_setting && !i.main_focused && !i.panel_open
}

pub fn wanted(i: Inputs) -> bool {
    rec_visible(i) || (i.toast && !i.main_focused)
}

/// The HUD contents, right-aligned in its window.
pub fn view(app: &App) -> Element<'_, Message> {
    let now = app.now;
    let inputs = app.hud_inputs();
    let mut col = column![].spacing(10).align_x(Alignment::End);
    if rec_visible(inputs)
        && let Some(state) = &app.recording
    {
        let seconds = now.saturating_duration_since(state.since).as_secs();
        col = col.push(pill(seconds, !app.settings.audio.mic_enabled));
    }
    if let Some(toast) = &app.overlay.toast
        && !inputs.main_focused
    {
        let t = super::super::anim::ease_out_cubic(toast.t(now));
        if t > 0.0 {
            col = col.push(super::super::shift::shift(
                notice(toast),
                Vector::new((1.0 - t) * 24.0, 0.0),
            ));
        }
    }
    container(col)
        .width(Length::Fill)
        .height(Length::Fill)
        .align_right(Length::Fill)
        .into()
}

fn pill<'a>(seconds: u64, mic_off: bool) -> Element<'a, Message> {
    let dot = container(Space::new())
        .width(8)
        .height(8)
        .style(theme::fill(WHITE, theme::PILL));
    let mut items = row![
        dot,
        text(strings::overlay_rec())
            .size(12)
            .font(theme::font(Weight::Semibold))
            .color(SOFT),
        text(strings::recording_time(seconds)).font(theme::font(Weight::Medium)),
    ]
    .spacing(8)
    .align_y(Alignment::Center);
    if mic_off {
        items = items.push(icon(icons::MIC_OFF, 16.0, SOFT));
    }
    container(items)
        .padding([7, 14])
        .style(|_| container::Style {
            background: Some(alpha(Color::from_rgb8(14, 14, 14), 0.82).into()),
            border: Border {
                color: white(0.1),
                width: 1.0,
                radius: theme::PILL.into(),
            },
            shadow: Shadow {
                color: alpha(Color::BLACK, 0.35),
                offset: Vector::new(0.0, 8.0),
                blur_radius: 24.0,
            },
            ..container::Style::default()
        })
        .into()
}

fn notice(toast: &Toast) -> Element<'_, Message> {
    let mut lines = column![
        text(toast.title())
            .size(15)
            .font(theme::font(Weight::Medium))
    ]
    .spacing(2);
    if let Some(detail) = &toast.detail {
        lines = lines.push(text(detail).size(13).color(DIM));
    }
    container(lines)
        .padding([14, 16])
        .width(WIDTH)
        .style(|_| container::Style {
            background: Some(alpha(Color::from_rgb8(14, 14, 14), 0.9).into()),
            border: Border {
                color: white(0.08),
                width: 1.0,
                radius: 22.0.into(),
            },
            ..container::Style::default()
        })
        .into()
}

/// "PNG, 2560×1440" for a screenshot, the size for a clip or a recording. Blocking: run it off
/// the UI thread.
pub fn detail(kind: SavedKind, path: &std::path::Path) -> Option<String> {
    match kind {
        SavedKind::Screenshot => {
            let (w, h) = image::image_dimensions(path).ok()?;
            let format = path
                .extension()
                .and_then(|e| e.to_str())
                .map(str::to_ascii_uppercase)
                .unwrap_or_default();
            Some(format!("{format}, {w}×{h}"))
        }
        SavedKind::Clip | SavedKind::Recording => {
            let bytes = std::fs::metadata(path).ok()?.len();
            Some(strings::size(bytes))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs() -> Inputs {
        Inputs {
            recording: true,
            rec_setting: true,
            ..Inputs::default()
        }
    }

    #[test]
    fn hud_hidden_while_main_focused() {
        let i = Inputs {
            main_focused: true,
            toast: true,
            ..inputs()
        };
        assert!(!wanted(i));
    }

    #[test]
    fn open_panel_hides_only_rec() {
        let i = Inputs {
            panel_open: true,
            toast: true,
            ..inputs()
        };
        assert!(!rec_visible(i));
        assert!(wanted(i));
        assert!(!wanted(Inputs { toast: false, ..i }));
    }

    #[test]
    fn rec_off_still_allows_toast() {
        let i = Inputs {
            rec_setting: false,
            ..inputs()
        };
        assert!(!wanted(i));
        assert!(wanted(Inputs { toast: true, ..i }));
    }

    #[test]
    fn toast_slides_in_stays_and_leaves() {
        let now = Instant::now();
        let toast = Toast {
            kind: SavedKind::Clip,
            path: PathBuf::from("a.mp4"),
            detail: None,
            since: now,
        };
        assert!(toast.t(now) < 0.01);
        assert!((toast.t(now + Duration::from_secs(2)) - 1.0).abs() < 0.01);
        assert!(toast.is_over(now + TOAST_FOR));
        assert_eq!(toast.title(), "Clip saved");
    }

    #[test]
    fn screenshot_detail_names_format_and_size() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("shot.png");
        image::RgbaImage::new(4, 3).save(&path).unwrap();
        assert_eq!(
            detail(SavedKind::Screenshot, &path).as_deref(),
            Some("PNG, 4×3")
        );
        assert_eq!(detail(SavedKind::Clip, &dir.path().join("none.mp4")), None);
    }
}
