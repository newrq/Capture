use super::{App, Message, anim, background, icons, strings, theme, widgets};
use iced::{
    Alignment, Element, Length, Radians, Rotation, Task,
    widget::{
        button, column, container, mouse_area, opaque, row, scrollable, space, stack, svg, text,
    },
};
use platform::updater::{self, Release};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    },
    time::Instant,
};

#[derive(Debug, Clone)]
pub enum Event {
    Checked(Option<Release>),
    Open,
    Dismiss,
    Start,
    Finished(bool),
}

#[derive(Default)]
pub struct State {
    release: Option<Release>,
    since: Option<Instant>,
    pub open: bool,
    progress: Option<Arc<AtomicU8>>,
    failed: bool,
}

pub fn check() -> Task<Message> {
    Task::perform(
        background(|| match updater::latest() {
            Ok(release) => release,
            Err(error) => {
                tracing::debug!(%error,"update check unavailable");
                None
            }
        }),
        |r| Message::UpdateApp(Event::Checked(r.flatten())),
    )
}

impl App {
    pub(super) fn update_app(&mut self, event: Event) -> Task<Message> {
        let state = &mut self.updates;
        match event {
            Event::Checked(Some(r)) => {
                state.release = Some(r);
                state.since = Some(self.now);
            }
            Event::Open => state.open = true,
            Event::Dismiss if !state.busy() => {
                state.open = false;
                state.since = None;
            }
            Event::Start if state.open && !state.busy() && self.recording.is_none() => {
                let Some(release) = state.release.clone() else {
                    return Task::none();
                };
                let progress = Arc::new(AtomicU8::new(0));
                state.progress = Some(progress.clone());
                state.failed = false;
                return Task::perform(
                    background(move || match release.install(&progress) {
                        Ok(()) => true,
                        Err(error) => {
                            tracing::warn!(%error,"update failed");
                            false
                        }
                    }),
                    |ok| Message::UpdateApp(Event::Finished(ok == Some(true))),
                );
            }
            Event::Finished(true) => return self.quit(),
            Event::Finished(false) => {
                state.failed = true;
                state.progress = None;
                state.since = None;
            }
            _ => {}
        }
        Task::none()
    }
}

impl State {
    pub fn busy(&self) -> bool {
        self.progress.is_some()
    }
    pub fn animating(&self) -> bool {
        self.busy() || (self.since.is_some() && !anim::reduced_motion())
    }

    fn glyph(&self, now: Instant, size: f32) -> Element<'static, Message> {
        let ring = if let Some(p) = &self.progress {
            let length =
                std::f32::consts::TAU * 14.0 * f32::from(p.load(Ordering::Relaxed)) / 100.0;
            let source = format!(
                r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"><circle cx="16" cy="16" r="14" stroke="#555" fill="none" stroke-width="2"/><circle cx="16" cy="16" r="14" stroke="#fff" fill="none" stroke-width="2" stroke-linecap="round" transform="rotate(-90 16 16)" stroke-dasharray="{length} 90"/></svg>"##
            );
            svg(svg::Handle::from_memory(source.into_bytes()))
                .width(size)
                .height(size)
        } else {
            let angle = self
                .since
                .filter(|_| !anim::reduced_motion())
                .map_or(0.0, |t| {
                    now.saturating_duration_since(t).as_secs_f32() * 1.25
                });
            icons::icon(icons::DASHES, size, theme::SOFT)
                .rotation(Rotation::Floating(Radians(angle)))
        };
        stack![
            ring,
            container(icons::icon(icons::DOWNLOAD, size * 0.58, theme::WHITE)).center(size)
        ]
        .into()
    }

    pub fn indicator(&self, now: Instant) -> Option<Element<'static, Message>> {
        self.release.as_ref()?;
        Some(
            button(self.glyph(now, 28.0))
                .padding([0, 8])
                .style(theme::float_icon)
                .on_press(Message::UpdateApp(Event::Open))
                .into(),
        )
    }

    pub fn panel(&self, recording: bool, now: Instant) -> Option<Element<'_, Message>> {
        if !self.open {
            return None;
        }
        let release = self.release.as_ref()?;
        let mut body = column![
            row![
                self.glyph(now, 42.0),
                column![
                    text(if self.busy() {
                        strings::update_progress()
                    } else {
                        strings::update_title()
                    })
                    .size(18),
                    text(format!(
                        "{}  →  {}",
                        env!("CARGO_PKG_VERSION"),
                        release.version
                    ))
                    .size(13)
                    .color(theme::DIM)
                ]
                .spacing(3)
            ]
            .spacing(14)
            .align_y(Alignment::Center)
        ]
        .spacing(16);
        if let Some(p) = &self.progress {
            let percent = p.load(Ordering::Relaxed);
            body = body.push(
                row![
                    container(widgets::bar(f32::from(percent) / 100.0, 5.0, theme::WHITE))
                        .width(Length::Fill),
                    text(format!("{percent}%")).size(14)
                ]
                .spacing(12)
                .align_y(Alignment::Center),
            );
        } else {
            if !release.notes.is_empty() {
                body = body.push(
                    container(scrollable(text(&release.notes).size(14).color(theme::SOFT)))
                        .max_height(130),
                );
            }
            let hint = if recording {
                strings::update_wait()
            } else if self.failed {
                strings::update_error()
            } else {
                strings::update_hint()
            };
            body = body.push(text(hint).size(13).color(theme::SOFT)).push(
                row![
                    space().width(Length::Fill),
                    button(text(strings::update_no()))
                        .padding([9, 18])
                        .style(theme::outline)
                        .on_press(Message::UpdateApp(Event::Dismiss)),
                    button(text(strings::update_start()))
                        .padding([9, 18])
                        .style(theme::primary)
                        .on_press_maybe((!recording).then_some(Message::UpdateApp(Event::Start)))
                ]
                .spacing(10),
            );
        }
        let card = container(body)
            .width(364)
            .padding(20)
            .style(theme::menu_panel);
        Some(opaque(
            mouse_area(
                container(opaque(card))
                    .padding([68, 24])
                    .width(Length::Fill)
                    .height(Length::Fill),
            )
            .on_press(Message::UpdateApp(Event::Dismiss)),
        ))
    }
}

#[test]
fn dismiss_stops_motion_and_allows_reopening() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = super::window_tests::app(dir.path());
    app.updates.since = Some(Instant::now());
    let _ = app.update_app(Event::Open);
    assert!(app.updates.open);
    let _ = app.update_app(Event::Dismiss);
    assert!(!app.updates.open);
    assert!(!app.updates.animating());
    let _ = app.update_app(Event::Open);
    assert!(app.updates.open);
    assert!(!app.updates.animating());
}
