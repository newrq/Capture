//! The in-game overlay: a panel opened by a hotkey, and a HUD with the recording pill and
//! "saved" notices. Both are separate always-on-top windows of the same app; they never touch
//! the game process.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use iced::{Element, Size, Task, window};
use platform::overlay::{OverlayKind, WorkArea};

use super::{App, Message, background};

pub mod hud;
mod panel;

pub use hud::SavedKind;

/// Logical width of the panel and its distance from the screen edges.
pub const PANEL_WIDTH: f32 = 380.0;
pub const MARGIN: f32 = 24.0;
/// Panel heights from the mockup: idle, and with the big recording timer.
const PANEL_IDLE: f32 = 748.0;
const PANEL_RECORDING: f32 = 802.0;

/// A save the panel confirms on its button for a moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flash {
    Clip,
    Screenshot,
}

/// How long a button says "Saved".
const FLASH: Duration = Duration::from_millis(1600);

/// Messages of the overlay windows.
#[derive(Debug, Clone)]
pub enum Msg {
    /// The overlay hotkey.
    Toggle,
    /// Esc pressed in an overlay window.
    Escape,
    /// The panel window exists; its Win32 handle (`None` if Windows gave none).
    Ready(window::Id, Option<isize>),
    /// The cross, Esc, or "Open Kuroclip": focus goes back where it was.
    Close,
    OpenMain,
    /// Reads the microphone level for the meter.
    Level,
    /// Asks for the size of the recording file.
    SizeTick,
    RecordingSize(PathBuf, Option<u64>),
    /// The HUD window exists; its Win32 handle.
    HudReady(window::Id, Option<isize>),
    /// Size or format of a saved file, for its notice.
    ToastDetail(PathBuf, Option<String>),
}

/// How long the panel slides in or out (0 when Windows animations are off).
pub fn slide() -> Duration {
    super::anim::ms(450)
}

/// Where the panel is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    /// The window is being created; it shows once Windows gives us its handle.
    Creating,
    /// Shown and sliding in (or fully in once the slide is over).
    Open,
    /// Sliding out; the window closes when the slide ends.
    Closing,
}

#[derive(Debug, Clone)]
pub struct Panel {
    pub id: window::Id,
    pub stage: Stage,
    /// Logical height of the window.
    pub height: f32,
    /// When the current slide started.
    pub since: Instant,
    pub hwnd: Option<isize>,
}

impl Panel {
    /// How far in the panel is: 0 off screen, 1 fully in.
    pub fn t(&self, now: Instant) -> f32 {
        let total = slide().as_secs_f32();
        let done = if total <= 0.0 {
            1.0
        } else {
            (now.saturating_duration_since(self.since).as_secs_f32() / total).min(1.0)
        };
        match self.stage {
            Stage::Creating => 0.0,
            Stage::Open => done,
            Stage::Closing => 1.0 - done,
        }
    }

    pub fn is_sliding(&self, now: Instant) -> bool {
        self.stage != Stage::Creating && now.saturating_duration_since(self.since) < slide()
    }
}

/// The HUD window and where it stands.
#[derive(Debug, Clone)]
pub struct HudWindow {
    pub id: window::Id,
    pub hwnd: Option<isize>,
    pub area: Option<WorkArea>,
    /// Placed left of the open panel rather than in the corner.
    pub beside_panel: bool,
}

/// What the app has to do after the hotkey (or another open/close request).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Create the panel window.
    Create,
    /// Nothing to do with windows: the slide changed direction.
    Slide,
    Nothing,
}

#[derive(Debug, Default)]
pub struct Overlay {
    pub panel: Option<Panel>,
    /// The monitor the panel opened on.
    pub area: Option<WorkArea>,
    /// Focus goes back to `back_to` when the panel closes (not when the user clicked away).
    pub give_back: bool,
    /// Smoothed microphone level for the meter, 0..1.
    pub mic_level: f32,
    /// Size of the recording file, with the file it belongs to.
    pub recording_size: Option<(PathBuf, u64)>,
    /// Whether Windows keeps the overlay out of captures (`None` until the first window).
    pub hidden_from_capture: Option<bool>,
    /// The last confirmed save, for the "Saved" label on its button.
    pub flash: Option<(Flash, Instant)>,
    /// The HUD window, while it is wanted.
    pub hud: Option<HudWindow>,
    /// The current "saved" notice.
    pub toast: Option<hud::Toast>,
    /// A notice whose file has not been looked at yet.
    pending_detail: Option<(SavedKind, PathBuf)>,
    /// The window in front before the panel took focus; it gets focus back on close.
    pub back_to: Option<isize>,
    /// The game in front before the panel opened, for the "active game" source.
    pub game_before: Option<isize>,
}

impl Overlay {
    /// A save went through: its button says so for a moment.
    pub fn saved(&mut self, kind: Flash, now: Instant) {
        self.flash = Some((kind, now));
    }

    pub fn flash_at(&self, now: Instant) -> Option<Flash> {
        self.flash
            .filter(|(_, at)| now.saturating_duration_since(*at) < FLASH)
            .map(|(kind, _)| kind)
    }

    pub fn is_open(&self) -> bool {
        self.panel
            .as_ref()
            .is_some_and(|p| p.stage != Stage::Closing)
    }

    /// Opens a closed panel, closes an open one. A second press during a slide turns it
    /// around; it never creates a second window.
    pub fn toggle(&mut self, now: Instant) -> Step {
        if self.is_open() {
            self.close(now)
        } else {
            self.open(now)
        }
    }

    /// Asks for the panel. `None` id: the caller creates the window and calls [`Self::created`].
    pub fn open(&mut self, now: Instant) -> Step {
        match &mut self.panel {
            None => Step::Create,
            Some(p) if p.stage == Stage::Closing => {
                if p.hwnd.is_none() {
                    // Never shown: it shows once created, as first asked.
                    p.stage = Stage::Creating;
                } else {
                    // Turn around from where the slide is now.
                    let t = p.t(now);
                    p.stage = Stage::Open;
                    p.since = now - slide().mul_f32(t);
                }
                Step::Slide
            }
            Some(_) => Step::Nothing,
        }
    }

    /// The panel window was asked for; it shows once its handle arrives.
    pub fn created(&mut self, id: window::Id, height: f32, now: Instant) {
        self.panel = Some(Panel {
            id,
            height,
            stage: Stage::Creating,
            since: now,
            hwnd: None,
        });
    }

    /// The window got its handle. `true`: show it now, the slide starts. `false` for a panel
    /// closed before it was created (it closes at once) and for an old window.
    pub fn shown(&mut self, id: window::Id, hwnd: isize, now: Instant) -> bool {
        match &mut self.panel {
            Some(p) if p.id == id && p.hwnd.is_none() => {
                p.hwnd = Some(hwnd);
                if p.stage == Stage::Creating {
                    p.stage = Stage::Open;
                    p.since = now;
                    return true;
                }
                false
            }
            _ => false,
        }
    }

    pub fn close(&mut self, now: Instant) -> Step {
        match &mut self.panel {
            Some(p) if p.stage == Stage::Open => {
                let t = p.t(now);
                p.stage = Stage::Closing;
                p.since = now - slide().mul_f32(1.0 - t);
                Step::Slide
            }
            Some(p) if p.stage == Stage::Creating => {
                // Not shown yet: it closes as soon as it is created.
                p.stage = Stage::Closing;
                p.since = now - slide();
                Step::Slide
            }
            _ => Step::Nothing,
        }
    }

    /// A panel that has finished sliding out: the caller closes this window.
    pub fn finished(&mut self, now: Instant) -> Option<window::Id> {
        let done = self
            .panel
            .as_ref()
            .is_some_and(|p| p.stage == Stage::Closing && p.hwnd.is_some() && !p.is_sliding(now));
        if done {
            self.game_before = None;
            return self.panel.take().map(|p| p.id);
        }
        None
    }

    /// The game hint for the capture engine: only while the panel holds focus.
    pub fn game_hint(&self) -> Option<isize> {
        self.panel.as_ref().and(self.game_before)
    }

    pub fn is_panel(&self, id: window::Id) -> bool {
        self.panel.as_ref().is_some_and(|p| p.id == id)
    }
}

/// Height of the panel window: what the content needs, never taller than the work area.
pub fn panel_height(area: Option<&WorkArea>, recording: bool) -> f32 {
    let wanted = if recording {
        PANEL_RECORDING
    } else {
        PANEL_IDLE
    };
    match area {
        Some(area) => wanted.min(area.logical_height() - 2.0 * MARGIN).max(320.0),
        None => wanted,
    }
}

fn panel_settings(height: f32) -> window::Settings {
    window::Settings {
        size: Size::new(PANEL_WIDTH, height),
        visible: false,
        resizable: false,
        decorations: false,
        transparent: true,
        level: window::Level::AlwaysOnTop,
        exit_on_close_request: false,
        platform_specific: window::settings::PlatformSpecific {
            skip_taskbar: true,
            ..Default::default()
        },
        ..window::Settings::default()
    }
}

/// Debug builds only: `CAPTURE_OVERLAY_IN_CAPTURES=1` keeps overlay windows visible to screen
/// captures, so they can be screenshotted while developing. Release builds always hide them.
fn show_in_captures_for_debugging(hwnd: isize) {
    if cfg!(debug_assertions) && std::env::var_os("CAPTURE_OVERLAY_IN_CAPTURES").is_some() {
        tracing::warn!("debug: the overlay is visible to screen captures");
        platform::overlay::show_in_captures(hwnd);
    }
}

fn hud_settings() -> window::Settings {
    window::Settings {
        size: Size::new(hud::WIDTH, hud::HEIGHT),
        ..panel_settings(hud::HEIGHT)
    }
}

/// Puts the HUD in the top-right corner, or left of the open panel.
fn place_hud(hwnd: isize, hud: &HudWindow) {
    let Some(area) = &hud.area else { return };
    let width = if hud.beside_panel {
        hud::WIDTH + 16.0 + PANEL_WIDTH
    } else {
        hud::WIDTH
    };
    let (x, y) = platform::overlay::place_top_right(area, width, MARGIN);
    platform::overlay::move_to(hwnd, x, y);
}

/// The Win32 handle of an iced window.
fn hwnd_of(id: window::Id) -> Task<Option<isize>> {
    window::run(id, |w| {
        use window::raw_window_handle::RawWindowHandle;
        match w.window_handle().map(|h| h.as_raw()) {
            Ok(RawWindowHandle::Win32(h)) => Some(h.hwnd.get()),
            _ => None,
        }
    })
}

impl App {
    pub(super) fn overlay_update(&mut self, msg: Msg, now: Instant) -> Task<Message> {
        if !matches!(msg, Msg::Level | Msg::SizeTick) {
            tracing::debug!(?msg, "overlay message");
        }
        match msg {
            Msg::Toggle => {
                if self.listening.is_some() {
                    // The user is typing a new combo in the settings.
                    return Task::none();
                }
                self.overlay.give_back = true;
                if self.overlay.toggle(now) == Step::Create {
                    return self.create_panel(now);
                }
            }
            Msg::Ready(id, Some(hwnd)) => {
                match platform::overlay::style_overlay(hwnd, OverlayKind::Panel) {
                    Ok(hidden) => {
                        self.overlay.hidden_from_capture = Some(hidden);
                        show_in_captures_for_debugging(hwnd);
                    }
                    Err(err) => {
                        tracing::warn!(error = %err, "overlay panel cannot be set up");
                        self.overlay.panel = None;
                        return window::close(id);
                    }
                }
                if self.overlay.shown(id, hwnd, now) {
                    if let Some(area) = &self.overlay.area {
                        let (x, y) = platform::overlay::place_top_right(area, PANEL_WIDTH, MARGIN);
                        platform::overlay::move_to(hwnd, x, y);
                    }
                    let focused = platform::overlay::show_with_focus(hwnd);
                    tracing::debug!(focused, "overlay panel shown");
                    return self.poll_recording_size();
                }
            }
            Msg::Ready(id, None) => {
                tracing::warn!("overlay panel has no window handle");
                if self.overlay.is_panel(id) {
                    self.overlay.panel = None;
                }
                return window::close(id);
            }
            Msg::Escape => {}
            Msg::Close => {
                self.overlay.give_back = true;
                let _ = self.overlay.close(now);
            }
            Msg::OpenMain => {
                // Focus stays on the main window, not back in the game.
                self.overlay.give_back = false;
                self.overlay.back_to = None;
                let _ = self.overlay.close(now);
                return self.show_window();
            }
            Msg::Level => {
                let level = self.recorder.mic_level();
                let old = self.overlay.mic_level;
                // Rise at once, fall softly.
                self.overlay.mic_level = if level > old {
                    level
                } else {
                    old * 0.7 + level * 0.3
                };
            }
            Msg::HudReady(id, Some(hwnd)) => {
                let ours = self.overlay.hud.as_ref().is_some_and(|h| h.id == id);
                if !ours {
                    return window::close(id);
                }
                match platform::overlay::style_overlay(hwnd, OverlayKind::Hud) {
                    Ok(hidden) => {
                        self.overlay.hidden_from_capture = Some(hidden);
                        show_in_captures_for_debugging(hwnd);
                    }
                    Err(err) => {
                        tracing::warn!(error = %err, "overlay HUD cannot be set up");
                        self.overlay.hud = None;
                        return window::close(id);
                    }
                }
                if let Some(h) = &mut self.overlay.hud {
                    h.hwnd = Some(hwnd);
                    place_hud(hwnd, h);
                }
                platform::overlay::show_without_focus(hwnd);
            }
            Msg::HudReady(id, None) => {
                tracing::warn!("overlay HUD has no window handle");
                if self.overlay.hud.as_ref().is_some_and(|h| h.id == id) {
                    self.overlay.hud = None;
                }
                return window::close(id);
            }
            Msg::ToastDetail(path, detail) => {
                if let Some(toast) = &mut self.overlay.toast
                    && toast.path == path
                {
                    toast.detail = detail;
                }
            }
            Msg::SizeTick => return self.poll_recording_size(),
            Msg::RecordingSize(path, size) => {
                let current = self.recording.as_ref().and_then(|r| r.path.as_ref());
                if current == Some(&path) {
                    self.overlay.recording_size = size.map(|s| (path, s));
                }
            }
        }
        Task::none()
    }

    /// Creates the panel window; it shows once Windows gives its handle.
    fn create_panel(&mut self, now: Instant) -> Task<Message> {
        // Read before the panel takes focus: the game is still in front.
        self.overlay.area = platform::overlay::foreground_work_area();
        self.overlay.back_to = platform::overlay::foreground_window();
        self.overlay.game_before = capture::active_game();
        self.overlay.give_back = true;
        self.overlay.mic_level = 0.0;
        self.open_menu = None;
        let height = panel_height(self.overlay.area.as_ref(), self.recording.is_some());
        let (id, open) = window::open(panel_settings(height));
        self.overlay.created(id, height, now);
        tracing::info!("overlay panel opened");
        open.then(hwnd_of)
            .map(move |hwnd| Message::Overlay(Msg::Ready(id, hwnd)))
    }

    /// Closes overlay windows whose slide has ended. Runs after every message.
    pub(super) fn sync_overlay(&mut self, now: Instant) -> Task<Message> {
        let mut tasks = Vec::new();
        let give_back = self.overlay.give_back;
        let back_to = self.overlay.back_to;
        if let Some(id) = self.overlay.finished(now) {
            tracing::info!("overlay panel closed");
            if give_back && let Some(hwnd) = back_to {
                platform::overlay::bring_back(hwnd);
            }
            self.overlay.back_to = None;
            self.overlay.recording_size = None;
            tasks.push(window::close(id));
        }
        // The panel follows the recording timer row in or out.
        if let Some(p) = &self.overlay.panel
            && p.stage == Stage::Open
        {
            let height = panel_height(self.overlay.area.as_ref(), self.recording.is_some());
            if (height - p.height).abs() > 0.5 {
                let id = p.id;
                if let Some(p) = &mut self.overlay.panel {
                    p.height = height;
                }
                tasks.push(window::resize(id, Size::new(PANEL_WIDTH, height)));
            }
        }
        tasks.push(self.overlay_hud_sync(now));
        Task::batch(tasks)
    }

    fn poll_recording_size(&self) -> Task<Message> {
        let Some(path) = self.recording.as_ref().and_then(|r| r.path.clone()) else {
            return Task::none();
        };
        if !self.overlay.is_open() {
            return Task::none();
        }
        Task::perform(
            background(move || {
                let size = std::fs::metadata(replay::recording_path(&path))
                    .or_else(|_| std::fs::metadata(&path))
                    .map(|m| m.len())
                    .ok();
                (path, size)
            }),
            |result| match result {
                Some((path, size)) => Message::Overlay(Msg::RecordingSize(path, size)),
                None => Message::Ignore,
            },
        )
    }

    /// Something happened in an overlay window (not the main one).
    pub(super) fn overlay_window_event(
        &mut self,
        id: window::Id,
        message: Message,
    ) -> Task<Message> {
        let now = self.now;
        match message {
            Message::Overlay(Msg::Escape) if self.overlay.is_panel(id) => {
                if self.open_menu.is_some() {
                    self.open_menu = None;
                    return Task::none();
                }
                self.overlay_update(Msg::Close, now)
            }
            Message::WindowEvent(event @ (window::Event::Focused | window::Event::Unfocused))
                if self.overlay.is_panel(id) && event == window::Event::Focused =>
            {
                tracing::debug!("overlay panel focused");
                Task::none()
            }
            Message::WindowEvent(window::Event::Unfocused) if self.overlay.is_panel(id) => {
                tracing::debug!("overlay panel lost focus");
                // A click in the game or Alt+Tab: close, and leave focus where the user put it.
                if self
                    .overlay
                    .panel
                    .as_ref()
                    .is_some_and(|p| p.stage == Stage::Open)
                {
                    self.overlay.give_back = false;
                    let _ = self.overlay.close(now);
                }
                Task::none()
            }
            _ => Task::none(),
        }
    }

    pub(super) fn overlay_view(&self, id: window::Id) -> Element<'_, Message> {
        match &self.overlay.panel {
            Some(p) if p.id == id => panel::view(self, p.t(self.now)),
            _ if self.overlay.hud.as_ref().is_some_and(|h| h.id == id) => hud::view(self),
            _ => iced::widget::Space::new().into(),
        }
    }

    /// Whether overlay windows need animation frames.
    pub(super) fn overlay_animating(&self) -> bool {
        let toast = self.overlay.toast.as_ref().is_some_and(|t| {
            let at = t.t(self.now);
            at > 0.0 && at < 1.0
        });
        toast
            || self
                .overlay
                .panel
                .as_ref()
                .is_some_and(|p| p.is_sliding(self.now) || p.stage == Stage::Closing)
    }

    /// What the HUD rules look at, from the app state.
    pub(super) fn hud_inputs(&self) -> hud::Inputs {
        hud::Inputs {
            recording: self.recording.as_ref().is_some_and(|r| r.path.is_some()),
            rec_setting: self.settings.general.overlay_rec,
            main_focused: self.focused && !self.hidden,
            panel_open: self.overlay.panel.is_some(),
            toast: self.overlay.toast.is_some(),
        }
    }

    /// A save went through: the panel button and (if wanted) a notice over the game say so.
    pub(super) fn overlay_notice(&mut self, kind: SavedKind, path: &std::path::Path, now: Instant) {
        match kind {
            SavedKind::Clip => self.overlay.saved(Flash::Clip, now),
            SavedKind::Screenshot => self.overlay.saved(Flash::Screenshot, now),
            SavedKind::Recording => {}
        }
        if !self.settings.general.overlay_toasts {
            return;
        }
        // A new notice takes the place of the old one.
        self.overlay.toast = Some(hud::Toast {
            kind,
            path: path.to_path_buf(),
            detail: None,
            since: now,
        });
        self.overlay.pending_detail = Some((kind, path.to_path_buf()));
    }

    /// Opens, moves or closes the HUD window to match the state. Runs after every message.
    fn overlay_hud_sync(&mut self, now: Instant) -> Task<Message> {
        let mut tasks = Vec::new();
        if self.overlay.toast.as_ref().is_some_and(|t| t.is_over(now)) {
            self.overlay.toast = None;
        }
        if let Some((kind, path)) = self.overlay.pending_detail.take() {
            tasks.push(Task::perform(
                background(move || {
                    let detail = hud::detail(kind, &path);
                    (path, detail)
                }),
                |result| match result {
                    Some((path, detail)) => Message::Overlay(Msg::ToastDetail(path, detail)),
                    None => Message::Ignore,
                },
            ));
        }
        let wanted = hud::wanted(self.hud_inputs());
        let beside = self.overlay.panel.is_some();
        match &mut self.overlay.hud {
            None if wanted => {
                let area = self
                    .overlay
                    .area
                    .filter(|_| beside)
                    .or_else(platform::overlay::foreground_work_area);
                let (id, open) = window::open(hud_settings());
                self.overlay.hud = Some(HudWindow {
                    id,
                    hwnd: None,
                    area,
                    beside_panel: beside,
                });
                tasks.push(
                    open.then(hwnd_of)
                        .map(move |hwnd| Message::Overlay(Msg::HudReady(id, hwnd))),
                );
            }
            Some(h) if !wanted => {
                tasks.push(window::close(h.id));
                self.overlay.hud = None;
            }
            Some(h) if h.beside_panel != beside => {
                h.beside_panel = beside;
                if let Some(hwnd) = h.hwnd {
                    place_hud(hwnd, h);
                }
            }
            _ => {}
        }
        Task::batch(tasks)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_fits_work_area() {
        let area = |w: u32, h: u32, scale: f32| WorkArea {
            x: 0,
            y: 0,
            width: w,
            height: h,
            scale,
        };
        // 1440×900 with a 48 px taskbar: the mockup heights fit.
        assert_eq!(panel_height(Some(&area(1440, 852, 1.0)), false), PANEL_IDLE);
        assert_eq!(
            panel_height(Some(&area(1440, 852, 1.0)), true),
            PANEL_RECORDING
        );
        // 1280×720: shorter than the content; never past the screen edges.
        let small = panel_height(Some(&area(1280, 672, 1.0)), true);
        assert!((small - (672.0 - 2.0 * MARGIN)).abs() < 0.01);
        // 1920×1080 at 150% is 720 logical pixels tall.
        let scaled = panel_height(Some(&area(1920, 1032, 1.5)), false);
        assert!(scaled <= 1032.0 / 1.5 - 2.0 * MARGIN);
        assert_eq!(panel_height(None, false), PANEL_IDLE);
    }

    #[test]
    fn panel_closed_before_it_was_created_closes_at_once() {
        let mut o = Overlay::default();
        let now = Instant::now();
        assert_eq!(o.toggle(now), Step::Create);
        let id = window::Id::unique();
        o.created(id, 748.0, now);
        let _ = o.close(now);
        assert!(!o.shown(id, 42, now));
        assert_eq!(o.finished(now), Some(id));
    }

    #[test]
    fn saved_flash_lasts_a_moment() {
        let mut o = Overlay::default();
        let now = Instant::now();
        assert_eq!(o.flash_at(now), None);
        o.saved(Flash::Clip, now);
        assert_eq!(
            o.flash_at(now + Duration::from_millis(1500)),
            Some(Flash::Clip)
        );
        assert_eq!(o.flash_at(now + FLASH), None);
    }

    fn opened(o: &mut Overlay, now: Instant) -> window::Id {
        assert_eq!(o.toggle(now), Step::Create);
        let id = window::Id::unique();
        o.created(id, 748.0, now);
        assert!(o.shown(id, 42, now));
        id
    }

    #[test]
    fn toggle_twice_keeps_one_panel() {
        let mut o = Overlay::default();
        let now = Instant::now();
        assert_eq!(o.toggle(now), Step::Create);
        let id = window::Id::unique();
        o.created(id, 748.0, now);
        // Second press before the window exists: it will close, no new window.
        assert_eq!(o.toggle(now), Step::Slide);
        // Third press: back to opening, still the same window, shown once created.
        assert_eq!(o.toggle(now), Step::Slide);
        assert!(o.is_panel(id));
        assert!(o.shown(id, 42, now));
        assert!(o.is_open());
    }

    #[test]
    fn closing_turns_around_without_a_new_window() {
        let mut o = Overlay::default();
        let now = Instant::now();
        let id = opened(&mut o, now);
        let later = now + slide();
        assert_eq!(o.toggle(later), Step::Slide);
        assert!(!o.is_open());
        let mid = later + slide() / 2;
        assert_eq!(o.toggle(mid), Step::Slide);
        assert!(o.is_open() && o.is_panel(id));
        let t = o.panel.as_ref().unwrap().t(mid);
        assert!((0.4..=0.6).contains(&t), "turned around halfway, t = {t}");
    }

    #[test]
    fn late_event_of_an_old_window_is_ignored() {
        let mut o = Overlay::default();
        let now = Instant::now();
        let _ = opened(&mut o, now);
        assert!(!o.shown(window::Id::unique(), 7, now));
    }

    #[test]
    fn panel_window_closes_after_the_slide() {
        let mut o = Overlay::default();
        let now = Instant::now();
        let id = opened(&mut o, now);
        o.game_before = Some(9);
        assert_eq!(o.game_hint(), Some(9));
        let at = now + slide();
        let _ = o.close(at);
        assert_eq!(o.finished(at), None);
        assert_eq!(o.finished(at + slide()), Some(id));
        assert!(o.panel.is_none());
        assert_eq!(o.game_hint(), None);
    }
}
