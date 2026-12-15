//! The clip player: video, controls, track volumes, speed, trim bar, export and delete.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use iced::font::Weight;
use iced::keyboard::{self, Key, key::Named};
use iced::mouse;
use iced::widget::canvas::{self, Frame, Geometry, Path as Shape};
use iced::widget::{
    Space, button, column, container, image, mouse_area, row, slider, space, stack, text,
    text_input,
};
use iced::{Alignment, Color, Element, Length, Point, Rectangle, Renderer, Size, Task, Theme};
use library::{Item, ItemId};
use player::{Layout, Options, Player, Status, VideoFrame};

use super::fade::{Fade, fade_status, fade_style};
use super::icons::{self, icon};
use super::library::window_bar;
use super::theme::{self, DIM, MUTED, SOFT};
use super::widgets::{caption, help};
use super::{AnimKey, App, Message, anim, background, feed, strings, video, viewer};

/// Speeds offered in the player.
pub const SPEEDS: [f64; 5] = [0.25, 0.5, 1.0, 1.5, 2.0];
/// Size limits in MB: free Discord, Nitro Basic, Nitro (checked December 2026).
pub const LIMITS: [u32; 3] = [20, 50, 1000];
/// Pictures in the trim bar.
const STRIP_COUNT: usize = 14;
/// The handles never get closer than this, in seconds.
const MIN_PART: f64 = 0.1;
/// ← and → jump this far.
const JUMP: f64 = 5.0;
/// Id of the player picture on the GPU (cards use their item ids, which are positive).
const VIDEO_ID: u64 = u64::MAX - 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Track {
    Game,
    Mic,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grip {
    Start,
    End,
    Position,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modal {
    Trim,
    Discord,
    Delete,
}

#[derive(Debug, Clone)]
pub enum Msg {
    Tick,
    PlayPause,
    Step(i32),
    Jump(f64),
    Drag(Grip, f32),
    Speed(f64),
    Volume(Track, u8),
    Mute(Track),
    Master(u8),
    ToggleLoop,
    MarkStart,
    MarkEnd,
    ResetTrim,
    Precise,
    Open(Modal),
    CloseModal,
    Trim { replace: bool },
    TrimDone(Result<PathBuf, String>, bool),
    Strip(Vec<image::Handle>),
    Limit(u32),
    OwnLimit,
    CustomLimit(String),
    ExportWhole(bool),
    ExportStart,
    ExportCancel,
    ExportDone(Result<(PathBuf, u64), String>),
    Copied(Result<(), String>),
    ShowExported,
    Fullscreen,
    Back,
    Key(Key),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Volume {
    pub level: u8,
    pub muted: bool,
}

impl Volume {
    fn gain(self) -> f32 {
        if self.muted {
            0.0
        } else {
            f32::from(self.level) / 100.0
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExportState {
    Idle,
    Running,
    Done { path: PathBuf, copied: bool },
}

/// A long job (trim or export) running in the background.
pub struct Job {
    progress: Arc<AtomicU32>,
    cancel: Arc<AtomicBool>,
}

impl Job {
    fn new() -> Self {
        Self {
            progress: Arc::new(AtomicU32::new(0)),
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    fn progress(&self) -> f32 {
        f32::from_bits(self.progress.load(Ordering::Relaxed))
    }
}

pub struct Screen {
    pub id: ItemId,
    path: PathBuf,
    player: Option<Player>,
    status: Status,
    frame: Option<(Arc<VideoFrame>, u64)>,
    speed: f64,
    master: u8,
    game: Volume,
    mic: Volume,
    loop_on: bool,
    /// Trim handles in seconds; known once the clip is open.
    trim: Option<(f64, f64)>,
    precise: bool,
    strip: Vec<image::Handle>,
    pub modal: Option<Modal>,
    /// The modal is wanted on screen; `modal` stays set while it fades out.
    pub modal_open: bool,
    limit: u32,
    own_limit: bool,
    custom_limit: String,
    whole: bool,
    export: ExportState,
    job: Option<Job>,
    trimming: bool,
    fullscreen: bool,
    dragging: bool,
}

impl Screen {
    /// Closes the clip file; the last picture stays for drawing.
    pub fn release(&mut self) {
        self.player = None;
        self.status.playing = false;
    }

    /// Whether the picture moves (the UI then redraws every frame).
    pub fn is_animating(&self) -> bool {
        self.status.playing || self.job.is_some() || self.dragging
    }

    fn duration(&self) -> f64 {
        self.status.info.as_ref().map_or(0.0, |i| i.duration)
    }

    fn layout(&self) -> Layout {
        self.status
            .info
            .as_ref()
            .map_or(Layout::NoAudio, |i| i.layout)
    }

    fn gains(&self) -> (f32, f32) {
        let master = f32::from(self.master) / 100.0;
        (self.game.gain() * master, self.mic.gain() * master)
    }

    /// The handles, or the whole clip before it is open.
    fn range(&self) -> (f64, f64) {
        self.trim.unwrap_or((0.0, self.duration()))
    }

    fn trimmed(&self) -> bool {
        let (a, b) = self.range();
        a > 0.05 || b < self.duration() - 0.05
    }

    /// Stops the sound and picture where they are (the window went to the tray).
    pub fn pause(&self) {
        self.with_player(Player::pause);
    }

    fn with_player(&self, f: impl FnOnce(&Player)) {
        if let Some(player) = &self.player {
            f(player);
        }
    }

    fn apply_loop(&self) {
        let range = (self.loop_on && self.trimmed()).then(|| self.range());
        self.with_player(|p| p.set_loop(range));
    }

    fn apply_gains(&self) {
        let (game, mic) = self.gains();
        self.with_player(|p| p.set_gains(game, mic));
    }

    fn open_player(&mut self) {
        let (game_gain, mic_gain) = self.gains();
        self.player = Some(Player::open(
            self.path.clone(),
            Options {
                autoplay: true,
                game_gain,
                mic_gain,
                ..Options::default()
            },
        ));
        self.status = Status::default();
        self.frame = None;
        if (self.speed - 1.0).abs() > f64::EPSILON {
            let speed = self.speed;
            self.with_player(|p| p.set_speed(speed));
        }
    }
}

impl App {
    /// Opens the player for a video and starts loading its trim bar pictures.
    pub(super) fn open_player(&mut self, item: &Item) -> Task<Message> {
        self.open_player_at(item.id, item.path.clone())
    }

    pub(super) fn open_player_at(&mut self, id: ItemId, path: PathBuf) -> Task<Message> {
        self.preview = None;
        let mut screen = Screen {
            id,
            path: path.clone(),
            player: None,
            status: Status::default(),
            frame: None,
            speed: 1.0,
            master: 100,
            game: Volume {
                level: 100,
                muted: false,
            },
            mic: Volume {
                level: 100,
                muted: false,
            },
            loop_on: false,
            trim: None,
            precise: false,
            strip: Vec::new(),
            modal: None,
            modal_open: false,
            limit: LIMITS[0],
            own_limit: false,
            custom_limit: "25".into(),
            whole: true,
            export: ExportState::Idle,
            job: None,
            trimming: false,
            fullscreen: false,
            dragging: false,
        };
        screen.open_player();
        self.playback = Some(screen);
        strip_task(path)
    }

    pub(super) fn playback_update(&mut self, msg: Msg) -> Task<Message> {
        let now = iced::time::Instant::now();
        let Some(screen) = self.playback.as_mut() else {
            return Task::none();
        };
        match msg {
            Msg::Tick => {
                if let Some(player) = &screen.player {
                    screen.status = player.status();
                    let (frame, seq) = player.frame();
                    if let Some(frame) = frame
                        && screen.frame.as_ref().is_none_or(|(_, s)| *s != seq)
                    {
                        screen.frame = Some((frame, seq));
                    }
                    if screen.trim.is_none()
                        && let Some(info) = &screen.status.info
                    {
                        screen.trim = Some((0.0, info.duration));
                    }
                    if let Some(err) = &screen.status.error {
                        tracing::warn!(error = %err, "player error");
                        screen.player = None;
                        self.show_toast(strings::player_failed().to_owned(), None, now);
                    }
                }
            }
            Msg::PlayPause => {
                let playing = screen.status.playing;
                screen.with_player(|p| if playing { p.pause() } else { p.play() });
                screen.status.playing = !playing;
            }
            Msg::Step(direction) => screen.with_player(|p| p.step(direction)),
            Msg::Jump(delta) => {
                let to = (screen.status.position + delta).clamp(0.0, screen.duration());
                screen.with_player(|p| p.seek(to));
            }
            Msg::Drag(grip, fraction) => {
                screen.dragging = true;
                let duration = screen.duration();
                let t = f64::from(fraction.clamp(0.0, 1.0)) * duration;
                let (a, b) = screen.range();
                let shown = match grip {
                    Grip::Position => t,
                    Grip::Start => {
                        let a = t.min(b - MIN_PART).max(0.0);
                        screen.trim = Some((a, b));
                        a
                    }
                    Grip::End => {
                        let b = t.max(a + MIN_PART).min(duration);
                        screen.trim = Some((a, b));
                        b
                    }
                };
                screen.with_player(|p| p.seek(shown));
                screen.apply_loop();
            }
            Msg::Speed(speed) => {
                screen.speed = speed;
                screen.with_player(|p| p.set_speed(speed));
            }
            Msg::Volume(track, level) => {
                match track {
                    Track::Game => {
                        screen.game = Volume {
                            level,
                            muted: false,
                        }
                    }
                    Track::Mic => {
                        screen.mic = Volume {
                            level,
                            muted: false,
                        }
                    }
                }
                screen.apply_gains();
            }
            Msg::Mute(track) => {
                let volume = match track {
                    Track::Game => &mut screen.game,
                    Track::Mic => &mut screen.mic,
                };
                volume.muted = !volume.muted;
                screen.apply_gains();
            }
            Msg::Master(level) => {
                screen.master = level;
                screen.apply_gains();
            }
            Msg::ToggleLoop => {
                screen.loop_on = !screen.loop_on;
                screen.apply_loop();
            }
            Msg::MarkStart | Msg::MarkEnd => {
                let t = screen.status.position;
                let (a, b) = screen.range();
                screen.trim = Some(if matches!(msg, Msg::MarkStart) {
                    (t.min(b - MIN_PART).max(0.0), b)
                } else {
                    (a, t.max(a + MIN_PART).min(screen.duration()))
                });
                screen.apply_loop();
            }
            Msg::ResetTrim => {
                screen.trim = Some((0.0, screen.duration()));
                screen.apply_loop();
            }
            Msg::Precise => screen.precise = !screen.precise,
            Msg::Open(modal) => {
                if modal == Modal::Discord && screen.export != ExportState::Running {
                    screen.export = ExportState::Idle;
                    screen.whole = !screen.trimmed();
                }
                screen.with_player(Player::pause);
                screen.modal = Some(modal);
                screen.modal_open = true;
                let open = anim::ms(super::modal::OPEN_MS);
                // A modal left "on" by a closed player would otherwise pop in.
                self.anims.play(AnimKey::Modal, true, now, open);
            }
            Msg::CloseModal => {
                if screen.job.is_none() {
                    screen.modal_open = false;
                    let close = anim::ms(super::modal::CLOSE_MS);
                    self.anims.set_timed(AnimKey::Modal, false, now, close);
                }
            }
            Msg::Trim { replace } => return self.start_trim(replace),
            Msg::TrimDone(result, replace) => {
                screen.job = None;
                screen.trimming = false;
                screen.modal_open = false;
                let close = anim::ms(super::modal::CLOSE_MS);
                self.anims.set_timed(AnimKey::Modal, false, now, close);
                match result {
                    Ok(path) => {
                        if replace {
                            screen.path = path;
                            screen.trim = None;
                            screen.open_player();
                            let strip = strip_task(screen.path.clone());
                            self.show_toast(strings::trimmed().to_owned(), None, now);
                            return strip;
                        }
                        self.show_toast(strings::trimmed().to_owned(), None, now);
                    }
                    Err(err) => {
                        tracing::warn!(error = %err, "trim failed");
                        if replace && screen.player.is_none() {
                            screen.open_player();
                        }
                        self.show_toast(strings::trim_failed().to_owned(), None, now);
                    }
                }
            }
            Msg::Strip(handles) => screen.strip = handles,
            Msg::Limit(mb) => {
                screen.limit = mb;
                screen.own_limit = false;
            }
            Msg::OwnLimit => screen.own_limit = true,
            Msg::CustomLimit(input) => {
                screen.custom_limit = input.chars().filter(char::is_ascii_digit).take(4).collect();
            }
            Msg::ExportWhole(whole) => screen.whole = whole,
            Msg::ExportStart => return self.start_export(),
            Msg::ExportCancel => {
                if let Some(job) = &screen.job {
                    job.cancel.store(true, Ordering::Relaxed);
                }
            }
            Msg::ExportDone(result) => {
                screen.job = None;
                match result {
                    Ok((path, size)) => {
                        tracing::info!(path = %path.display(), size, "exported for Discord");
                        let copy = self.settings.general.copy_discord_export;
                        if let Some(screen) = self.playback.as_mut() {
                            screen.export = ExportState::Done {
                                path: path.clone(),
                                copied: false,
                            };
                        }
                        if copy {
                            return Task::perform(viewer::copy_file(path), |r| {
                                Message::Playback(Msg::Copied(r))
                            });
                        }
                    }
                    Err(err) => {
                        screen.export = ExportState::Idle;
                        if err != "cancelled" {
                            tracing::warn!(error = %err, "export failed");
                            self.show_toast(strings::export_failed().to_owned(), None, now);
                        }
                    }
                }
            }
            Msg::Copied(result) => {
                if let Err(err) = &result {
                    tracing::warn!(error = %err, "cannot copy the export to the clipboard");
                }
                if let ExportState::Done { copied, .. } = &mut screen.export {
                    *copied = result.is_ok();
                }
            }
            Msg::ShowExported => {
                if let ExportState::Done { path, .. } = &screen.export {
                    return Task::perform(viewer::reveal(path.clone()), |_| {
                        Message::Frame(iced::time::Instant::now())
                    });
                }
            }
            Msg::Fullscreen => {
                screen.fullscreen = !screen.fullscreen;
                let mode = if screen.fullscreen {
                    iced::window::Mode::Fullscreen
                } else {
                    iced::window::Mode::Windowed
                };
                return self.with_window(move |id| iced::window::set_mode(id, mode));
            }
            Msg::Back => return self.close_player(),
            Msg::Key(key) => return self.playback_key(key),
        }
        Task::none()
    }

    pub(super) fn close_player(&mut self) -> Task<Message> {
        let Some(mut screen) = self.playback.take() else {
            return Task::none();
        };
        if let Some(job) = &screen.job {
            job.cancel.store(true, Ordering::Relaxed);
        }
        screen.release();
        let fullscreen = screen.fullscreen;
        // Kept only to be drawn while the player fades out; its file is already closed.
        self.leaving_player = Some(screen);
        if fullscreen {
            return self.with_window(|id| iced::window::set_mode(id, iced::window::Mode::Windowed));
        }
        Task::none()
    }

    fn playback_key(&mut self, key: Key) -> Task<Message> {
        let Some(screen) = self.playback.as_ref() else {
            return Task::none();
        };
        if screen.modal_open {
            if key == Key::Named(Named::Escape) {
                return self.playback_update(Msg::CloseModal);
            }
            return Task::none();
        }
        let msg = match key.as_ref() {
            Key::Named(Named::Space) => Msg::PlayPause,
            Key::Named(Named::ArrowLeft) => Msg::Jump(-JUMP),
            Key::Named(Named::ArrowRight) => Msg::Jump(JUMP),
            Key::Named(Named::Escape) if screen.fullscreen => Msg::Fullscreen,
            Key::Named(Named::Escape) => Msg::Back,
            Key::Character(",") | Key::Character("б") => Msg::Step(-1),
            Key::Character(".") | Key::Character("ю") => Msg::Step(1),
            Key::Character(c) if c.eq_ignore_ascii_case("i") || c == "ш" || c == "Ш" => {
                Msg::MarkStart
            }
            Key::Character(c) if c.eq_ignore_ascii_case("o") || c == "щ" || c == "Щ" => {
                Msg::MarkEnd
            }
            Key::Character(c) if c.eq_ignore_ascii_case("f") || c == "а" || c == "А" => {
                Msg::Fullscreen
            }
            _ => return Task::none(),
        };
        self.playback_update(msg)
    }

    fn start_trim(&mut self, replace: bool) -> Task<Message> {
        let Some(screen) = self.playback.as_mut() else {
            return Task::none();
        };
        if screen.job.is_some() {
            return Task::none();
        }
        let (start, end) = screen.range();
        let range = editor::Range { start, end };
        let precise = screen.precise;
        let source = screen.path.clone();
        if replace {
            // The player holds the file open; Windows would refuse to move it to the bin.
            screen.player = None;
        }
        let job = Job::new();
        let (progress, cancel) = (Arc::clone(&job.progress), Arc::clone(&job.cancel));
        screen.job = Some(job);
        screen.trimming = true;
        Task::perform(
            background(move || run_trim(&source, range, precise, replace, &progress, &cancel)),
            move |result| {
                let result = result.unwrap_or_else(|| Err("the trim did not run".into()));
                Message::Playback(Msg::TrimDone(result, replace))
            },
        )
    }

    fn start_export(&mut self) -> Task<Message> {
        let dir = self.settings.storage.discord_dir.clone();
        let Some(screen) = self.playback.as_mut() else {
            return Task::none();
        };
        if screen.job.is_some() {
            return Task::none();
        }
        let mb = if screen.own_limit {
            screen
                .custom_limit
                .parse::<u32>()
                .unwrap_or(0)
                .clamp(1, 4000)
        } else {
            screen.limit
        };
        let (start, end) = if screen.whole {
            (0.0, screen.duration())
        } else {
            screen.range()
        };
        let (game_gain, mic_gain) = screen.gains();
        let export_job = editor::ExportJob {
            range: editor::Range { start, end },
            limit_bytes: u64::from(mb) * 1024 * 1024,
            game_gain,
            mic_gain,
        };
        let source = screen.path.clone();
        let job = Job::new();
        let (progress, cancel) = (Arc::clone(&job.progress), Arc::clone(&job.cancel));
        screen.job = Some(job);
        screen.export = ExportState::Running;
        Task::perform(
            background(move || run_export(&source, &dir, &export_job, &progress, &cancel)),
            |result| {
                let result = result.unwrap_or_else(|| Err("the export did not run".into()));
                Message::Playback(Msg::ExportDone(result))
            },
        )
    }
}

/// The trim job: a copy next to the clip, or (replace) the clip itself with the old one in
/// the recycle bin. Returns where the result is.
fn run_trim(
    source: &Path,
    range: editor::Range,
    precise: bool,
    replace: bool,
    progress: &AtomicU32,
    cancel: &AtomicBool,
) -> Result<PathBuf, String> {
    let target = trimmed_name(source, replace);
    let ctl = editor::Job {
        progress: &|p| progress.store(p.to_bits(), Ordering::Relaxed),
        cancel,
    };
    let result = if precise {
        editor::trim_precise(source, &target, range, &ctl)
    } else {
        editor::trim_copy(source, &target, range, &ctl)
    };
    result.map_err(|e| e.to_string())?;
    if !replace {
        return Ok(target);
    }
    trash::delete(source).map_err(|e| {
        let _ = std::fs::remove_file(&target);
        e.to_string()
    })?;
    std::fs::rename(&target, source).map_err(|e| e.to_string())?;
    Ok(source.to_path_buf())
}

/// The export job: "<clip> (Discord).mp4" in the export folder, and its size.
fn run_export(
    source: &Path,
    dir: &Path,
    job: &editor::ExportJob,
    progress: &AtomicU32,
    cancel: &AtomicBool,
) -> Result<(PathBuf, u64), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let target = unique_sibling(dir, &stem(source), strings::export_suffix(), "mp4");
    let ctl = editor::Job {
        progress: &|p| progress.store(p.to_bits(), Ordering::Relaxed),
        cancel,
    };
    editor::export(source, &target, job, &ctl)
        .map(|(_, size)| (target, size))
        .map_err(|e| e.to_string())
}

/// Trim bar pictures, made in the background.
fn strip_task(path: PathBuf) -> Task<Message> {
    Task::perform(
        background(move || player::filmstrip(&path, STRIP_COUNT, 72)),
        |result| {
            let handles = match result {
                Some(Ok(thumbs)) => thumbs
                    .into_iter()
                    .map(|t| image::Handle::from_rgba(t.width, t.height, t.rgba))
                    .collect(),
                Some(Err(err)) => {
                    tracing::warn!(error = %err, "no trim bar pictures");
                    Vec::new()
                }
                None => Vec::new(),
            };
            Message::Playback(Msg::Strip(handles))
        },
    )
}

fn stem(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// "<stem> (<suffix>).ext" in `dir`, with a number when taken.
fn unique_sibling(dir: &Path, stem: &str, suffix: &str, ext: &str) -> PathBuf {
    let first = dir.join(format!("{stem} ({suffix}).{ext}"));
    if !first.exists() {
        return first;
    }
    (2..)
        .map(|n| dir.join(format!("{stem} ({suffix} {n}).{ext}")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

/// Where a trim goes: a copy next to the clip, or a temporary name that replaces it later.
fn trimmed_name(source: &Path, replace: bool) -> PathBuf {
    let dir = source.parent().unwrap_or(Path::new("."));
    let ext = source
        .extension()
        .map(|e| e.to_string_lossy().into_owned())
        .unwrap_or_else(|| "mp4".into());
    let suffix = if replace {
        "trim-tmp"
    } else {
        strings::trim_suffix()
    };
    unique_sibling(dir, &stem(source), suffix, &ext)
}

/// Player keys go to the player unless a text field has focus.
pub fn key_event(
    event: iced::Event,
    status: iced::event::Status,
    _: iced::window::Id,
) -> Option<Message> {
    match (event, status) {
        (
            iced::Event::Keyboard(keyboard::Event::KeyPressed { key, .. }),
            iced::event::Status::Ignored,
        ) => Some(Message::Playback(Msg::Key(key))),
        _ => None,
    }
}

// ---- view ----

pub fn view<'a>(app: &'a App, screen: &'a Screen) -> Element<'a, Message> {
    let item = feed::find(&app.items, screen.id);
    let video_panel = video_panel(screen);
    if screen.fullscreen {
        return column![video_panel, controls(screen)]
            .spacing(10)
            .padding(10)
            .into();
    }
    let body = row![
        column![video_panel, controls(screen)]
            .spacing(12)
            .width(Length::Fill),
        side_panel(screen, item),
    ]
    .spacing(16)
    .height(Length::Fill);
    column![window_bar(), header(screen, item), body, trim_panel(screen)]
        .spacing(14)
        .padding([0, 6])
        .into()
}

fn round_button<'a>(glyph: &'static str, size: f32, msg: Message) -> Element<'a, Message> {
    button(container(icon(glyph, size, theme::WHITE)).center(Length::Fill))
        .width(44)
        .height(44)
        .padding(0)
        .style(theme::glass_button)
        .on_press(msg)
        .into()
}

fn header<'a>(screen: &'a Screen, item: Option<&'a Item>) -> Element<'a, Message> {
    let mut facts = Vec::new();
    let title = item.map_or_else(|| stem(&screen.path), |i| i.title.clone());
    if let Some(item) = item {
        let created = chrono::DateTime::from_timestamp_millis(item.created_ms)
            .unwrap_or_default()
            .with_timezone(&chrono::Local);
        facts.push(strings::when(chrono::Local::now(), created));
    }
    if let Some(info) = &screen.status.info {
        facts.push(strings::clock(info.duration));
        facts.push(strings::video_info(
            info.width,
            info.height,
            info.fps.round() as u32,
        ));
    }
    if let Some(item) = item {
        facts.push(strings::size(item.size));
    }
    let titles = column![
        text(title).size(26).font(theme::font(Weight::Light)),
        caption(facts.join("    ")),
    ]
    .spacing(4);
    let discord = button(
        row![
            icon(icons::SEND, 16.0, theme::INK),
            text(strings::for_discord()).font(theme::font(Weight::Semibold))
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .height(44)
    .padding([12, 18])
    .style(theme::primary)
    .on_press(Message::Playback(Msg::Open(Modal::Discord)));
    let explorer = button(
        row![
            icon(icons::FOLDER, 16.0, theme::WHITE),
            text(strings::show_in_explorer()).font(theme::font(Weight::Medium))
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .height(44)
    .padding([12, 18])
    .style(theme::glass_button)
    .on_press(Message::RevealInExplorer(screen.id));
    row![
        round_button(icons::ARROW_LEFT, 18.0, Message::Playback(Msg::Back)),
        titles,
        space().width(Length::Fill),
        discord,
        explorer,
        round_button(
            icons::TRASH,
            18.0,
            Message::Playback(Msg::Open(Modal::Delete))
        ),
    ]
    .spacing(12)
    .align_y(Alignment::Center)
    .into()
}

fn video_panel(screen: &Screen) -> Element<'_, Message> {
    let picture = video::view(
        VIDEO_ID,
        screen.frame.clone(),
        video::Fit::Contain,
        18.0,
        Length::Fill,
        Length::Fill,
    );
    let mut layers = stack![mouse_area(picture).on_press(Message::Playback(Msg::PlayPause)),];
    if !screen.status.playing && screen.frame.is_some() && !screen.dragging {
        layers = layers.push(
            container(
                button(container(icon(icons::PLAY, 30.0, theme::WHITE)).center(Length::Fill))
                    .width(84)
                    .height(84)
                    .style(theme::float_icon)
                    .on_press(Message::Playback(Msg::PlayPause)),
            )
            .center(Length::Fill),
        );
    }
    if (screen.speed - 1.0).abs() > f64::EPSILON {
        layers = layers.push(
            container(
                container(text(strings::speed_label(screen.speed)).size(13))
                    .padding([4, 10])
                    .style(theme::badge),
            )
            .padding(16),
        );
    }
    container(layers)
        .padding(10)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(theme::glass(theme::RADIUS_PANEL))
        .into()
}

fn controls(screen: &Screen) -> Element<'_, Message> {
    let playing = screen.status.playing;
    let play = button(
        container(icon(
            if playing { icons::PAUSE } else { icons::PLAY },
            18.0,
            theme::INK,
        ))
        .center(Length::Fill),
    )
    .width(48)
    .height(48)
    .padding(0)
    .style(theme::primary)
    .on_press(Message::Playback(Msg::PlayPause));
    let small = |glyph, msg| {
        button(container(icon(glyph, 16.0, SOFT)).center(Length::Fill))
            .width(40)
            .height(40)
            .padding(0)
            .style(theme::float_icon)
            .on_press(Message::Playback(msg))
    };
    let time = row![
        text(strings::clock(screen.status.position)).font(theme::font(Weight::Medium)),
        text(format!(" / {}", strings::clock(screen.duration()))).color(DIM),
    ];
    let trimmed = screen.trimmed();
    let loop_button = button(
        row![
            icon(
                icons::LOOP,
                16.0,
                if trimmed { theme::WHITE } else { MUTED }
            ),
            text(strings::loop_part()).font(theme::font(Weight::Medium))
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .height(40)
    .padding([10, 16])
    .style(theme::choice(screen.loop_on && trimmed))
    .on_press_maybe(trimmed.then_some(Message::Playback(Msg::ToggleLoop)));
    let volume = row![
        icon(
            if screen.master == 0 {
                icons::SOUND_OFF
            } else {
                icons::SOUND_ON
            },
            18.0,
            SOFT
        ),
        slider(0..=100u8, screen.master, |v| Message::Playback(
            Msg::Master(v)
        ))
        .width(120)
        .style(theme::range),
    ]
    .spacing(10)
    .align_y(Alignment::Center);
    container(
        row![
            play,
            small(icons::STEP_BACK, Msg::Step(-1)),
            small(icons::STEP_FORWARD, Msg::Step(1)),
            time,
            space().width(Length::Fill),
            loop_button,
            volume,
            small(icons::FULLSCREEN, Msg::Fullscreen),
        ]
        .spacing(12)
        .align_y(Alignment::Center),
    )
    .padding([8, 12])
    .style(theme::glass(theme::RADIUS_PANEL))
    .into()
}

fn side_panel<'a>(screen: &'a Screen, item: Option<&'a Item>) -> Element<'a, Message> {
    let track = |label: &'static str, which: Track, volume: Volume| -> Element<'a, Message> {
        let value = if volume.muted {
            strings::muted().to_owned()
        } else {
            format!("{}%", volume.level)
        };
        let mute = button(
            container(icon(
                if volume.muted {
                    icons::SOUND_OFF
                } else {
                    icons::SOUND_ON
                },
                16.0,
                if volume.muted { theme::WHITE } else { SOFT },
            ))
            .center(Length::Fill),
        )
        .width(36)
        .height(36)
        .padding(0)
        .style(theme::choice(volume.muted))
        .on_press(Message::Playback(Msg::Mute(which)));
        column![
            row![
                text(label)
                    .font(theme::font(Weight::Medium))
                    .width(Length::Fill),
                text(value).size(13).color(DIM),
                mute
            ]
            .spacing(10)
            .align_y(Alignment::Center),
            slider(0..=150u8, volume.level, move |v| Message::Playback(
                Msg::Volume(which, v)
            ))
            .style(theme::range),
        ]
        .spacing(8)
        .into()
    };
    let mut sound = column![text(strings::sound()).font(theme::font(Weight::Semibold))].spacing(14);
    match screen.layout() {
        Layout::GameMic { .. } => {
            sound = sound
                .push(track(strings::track_game(), Track::Game, screen.game))
                .push(track(strings::track_mic(), Track::Mic, screen.mic));
        }
        Layout::Single(_) => {
            sound = sound.push(track(strings::track_only(), Track::Game, screen.game))
        }
        Layout::NoAudio => {}
    }
    sound = sound.push(caption(strings::tracks_hint()));

    let speeds = row(SPEEDS.iter().map(|&s| {
        button(
            container(
                text(strings::speed_label(s))
                    .size(13)
                    .font(theme::font(Weight::Medium)),
            )
            .center_x(Length::Fill),
        )
        .width(Length::Fill)
        .padding([8, 4])
        .style(theme::choice((screen.speed - s).abs() < 1e-9))
        .on_press(Message::Playback(Msg::Speed(s)))
        .into()
    }))
    .spacing(6);
    let speed = column![
        text(strings::speed()).font(theme::font(Weight::Semibold)),
        speeds
    ]
    .spacing(12);

    let mut about =
        column![text(strings::about_clip()).font(theme::font(Weight::Semibold))].spacing(10);
    if let Some(item) = item {
        about = about.push(if item.description.trim().is_empty() {
            text(strings::no_description()).color(MUTED)
        } else {
            text(item.description.as_str()).color(SOFT)
        });
        if !item.tags.is_empty() {
            about = about.push(
                row(item.tags.iter().map(|t| {
                    container(text(t.as_str()).size(12))
                        .padding([4, 10])
                        .style(theme::badge)
                        .into()
                }))
                .spacing(6)
                .wrap(),
            );
        }
    }
    let section = |content: Element<'a, Message>| {
        container(content)
            .padding(18)
            .width(Length::Fill)
            .style(theme::glass(theme::RADIUS_SECTION))
    };
    iced::widget::scrollable(
        column![
            section(sound.into()),
            section(speed.into()),
            section(about.into())
        ]
        .spacing(12),
    )
    .width(320)
    .height(Length::Fill)
    .style(theme::scroll)
    .into()
}

fn trim_panel(screen: &Screen) -> Element<'_, Message> {
    let (a, b) = screen.range();
    let precise = button(
        row![
            container(if screen.precise {
                Element::from(icon(icons::CHECK, 14.0, theme::INK))
            } else {
                Space::new().into()
            })
            .center_x(22)
            .center_y(22)
            .style(theme::check_box(screen.precise)),
            text(strings::precise()).color(SOFT),
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    )
    .padding([6, 8])
    .style(theme::float_icon)
    .on_press(Message::Playback(Msg::Precise));
    let top = row![
        text(strings::trim()).font(theme::font(Weight::Semibold)),
        text(strings::selection_line(a, b)).size(13).color(DIM),
        space().width(Length::Fill),
        precise,
        help(strings::precise_tip()),
        button(text(strings::reset()).font(theme::font(Weight::Medium)))
            .height(40)
            .padding([10, 16])
            .style(theme::outline)
            .on_press_maybe(
                screen
                    .trimmed()
                    .then_some(Message::Playback(Msg::ResetTrim))
            ),
        button(text(strings::cut()).font(theme::font(Weight::Semibold)))
            .height(40)
            .padding([10, 18])
            .style(theme::primary)
            .on_press_maybe(
                (screen.trimmed() && screen.job.is_none())
                    .then_some(Message::Playback(Msg::Open(Modal::Trim)))
            ),
    ]
    .spacing(12)
    .align_y(Alignment::Center);
    let duration = screen.duration();
    // Pictures are a layer below the canvas: iced draws canvas images above its shapes.
    let pictures = container(row(screen.strip.iter().map(|handle| {
        image(handle.clone())
            .content_fit(iced::ContentFit::Cover)
            .width(Length::Fill)
            .height(BAR_HEIGHT)
            .into()
    })))
    .width(Length::Fill)
    .height(BAR_HEIGHT)
    .clip(true)
    .style(theme::fill(theme::PANEL, 12.0));
    let marks = canvas::Canvas::new(TrimBar {
        duration,
        position: screen.status.position,
        a,
        b,
    })
    .width(Length::Fill)
    .height(BAR_HEIGHT);
    let bar = stack![pictures, marks];
    let scale = row((0..=4).map(|i| {
        let label = text(strings::clock(duration * f64::from(i) / 4.0))
            .size(12)
            .color(MUTED);
        let cell = container(label).width(Length::Fill);
        match i {
            0 => cell.align_left(Length::Fill),
            4 => cell.align_right(Length::Fill),
            _ => cell.center_x(Length::Fill),
        }
        .into()
    }));
    let mut content = column![top, bar, scale].spacing(10);
    if screen.trimming
        && let Some(job) = &screen.job
    {
        content = content.push(progress_line(strings::trimming(), job.progress()));
    }
    container(content)
        .padding([14, 18])
        .width(Length::Fill)
        .style(theme::glass(theme::RADIUS_PANEL))
        .into()
}

fn progress_line<'a>(label: &'a str, progress: f32) -> Element<'a, Message> {
    row![
        text(label).color(SOFT),
        super::widgets::bar(progress.clamp(0.0, 1.0), 6.0, theme::WHITE),
        text(format!("{}%", (progress * 100.0).round() as u32))
            .size(13)
            .color(DIM),
    ]
    .spacing(12)
    .align_y(Alignment::Center)
    .into()
}

// ---- trim bar ----

struct TrimBar {
    duration: f64,
    position: f64,
    a: f64,
    b: f64,
}

#[derive(Default)]
struct BarState {
    drag: Option<Grip>,
}

const HANDLE_W: f32 = 12.0;
const BAR_HEIGHT: f32 = 72.0;

impl TrimBar {
    fn x(&self, t: f64, width: f32) -> f32 {
        if self.duration <= 0.0 {
            0.0
        } else {
            (t / self.duration) as f32 * width
        }
    }

    fn grip_at(&self, x: f32, width: f32) -> Grip {
        let (ax, bx) = (self.x(self.a, width), self.x(self.b, width));
        if (x - ax).abs() <= HANDLE_W {
            Grip::Start
        } else if (x - bx).abs() <= HANDLE_W {
            Grip::End
        } else {
            Grip::Position
        }
    }
}

impl canvas::Program<Message> for TrimBar {
    type State = BarState;

    fn update(
        &self,
        state: &mut BarState,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<canvas::Action<Message>> {
        let fraction = |p: Point| ((p.x - bounds.x) / bounds.width.max(1.0)).clamp(0.0, 1.0);
        match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                let p = cursor.position_in(bounds)?;
                let grip = self.grip_at(p.x, bounds.width);
                state.drag = Some(grip);
                let f = (p.x / bounds.width.max(1.0)).clamp(0.0, 1.0);
                Some(canvas::Action::publish(Message::Playback(Msg::Drag(grip, f))).and_capture())
            }
            canvas::Event::Mouse(mouse::Event::CursorMoved { position }) => {
                let grip = state.drag?;
                Some(
                    canvas::Action::publish(Message::Playback(Msg::Drag(
                        grip,
                        fraction(*position),
                    )))
                    .and_capture(),
                )
            }
            canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                state.drag.take()?;
                Some(canvas::Action::publish(Message::Playback(Msg::Tick)).and_capture())
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        _state: &BarState,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        _cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        let (w, h) = (bounds.width, bounds.height);
        let (ax, bx) = (self.x(self.a, w), self.x(self.b, w));
        let shade = Color::from_rgba(0.0, 0.0, 0.0, 0.62);
        frame.fill_rectangle(Point::ORIGIN, Size::new(ax, h), shade);
        frame.fill_rectangle(Point::new(bx, 0.0), Size::new((w - bx).max(0.0), h), shade);
        // Frame around the kept part.
        frame.fill_rectangle(Point::new(ax, 0.0), Size::new(bx - ax, 2.0), theme::WHITE);
        frame.fill_rectangle(
            Point::new(ax, h - 2.0),
            Size::new(bx - ax, 2.0),
            theme::WHITE,
        );
        for x in [ax, bx] {
            let left = (x - HANDLE_W / 2.0).clamp(0.0, w - HANDLE_W);
            frame.fill(
                &Shape::rounded_rectangle(
                    Point::new(left, 0.0),
                    Size::new(HANDLE_W, h),
                    4.0.into(),
                ),
                theme::WHITE,
            );
            frame.fill_rectangle(
                Point::new(left + HANDLE_W / 2.0 - 1.0, h / 2.0 - 8.0),
                Size::new(2.0, 16.0),
                theme::MUTED,
            );
        }
        let px = self.x(self.position, w).clamp(1.0, w - 1.0);
        frame.fill_rectangle(Point::new(px - 1.0, 0.0), Size::new(2.0, h), theme::WHITE);
        frame.fill(&Shape::circle(Point::new(px, 3.0), 5.0), theme::WHITE);
        vec![frame.into_geometry()]
    }

    fn mouse_interaction(
        &self,
        state: &BarState,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> mouse::Interaction {
        match state.drag {
            Some(Grip::Start | Grip::End) => return mouse::Interaction::ResizingHorizontally,
            Some(Grip::Position) => return mouse::Interaction::Grabbing,
            None => {}
        }
        match cursor.position_in(bounds) {
            Some(p) => match self.grip_at(p.x, bounds.width) {
                Grip::Start | Grip::End => mouse::Interaction::ResizingHorizontally,
                Grip::Position => mouse::Interaction::Pointer,
            },
            None => mouse::Interaction::default(),
        }
    }
}

// ---- modals ----

fn faded_caption<'a>(t: f32, label: impl text::IntoFragment<'a>) -> Element<'a, Message> {
    text(label).size(12).color(DIM.fade(t)).into()
}

pub fn modal(screen: &Screen, which: Modal, t: f32) -> Element<'_, Message> {
    let content: Element<'_, Message> = match which {
        Modal::Trim => trim_modal(screen, t),
        Modal::Discord => discord_modal(screen, t),
        Modal::Delete => delete_modal(screen, t),
    };
    let panel = container(content)
        .padding(26)
        .width(Length::Fill)
        .max_width(520);
    super::modal::frame(
        panel,
        t,
        screen.modal_open,
        Message::Playback(Msg::CloseModal),
    )
}

fn option_button<'a>(
    title: &'a str,
    hint: &'a str,
    msg: Option<Message>,
    t: f32,
) -> Element<'a, Message> {
    button(
        column![
            text(title).font(theme::font(Weight::Semibold)),
            text(hint).size(13).color(DIM.fade(t))
        ]
        .spacing(4),
    )
    .width(Length::Fill)
    .padding([14, 18])
    .style(fade_status(theme::outline, t))
    .on_press_maybe(msg)
    .into()
}

fn cancel_button<'a>(msg: Message, t: f32) -> Element<'a, Message> {
    button(text(strings::cancel()).font(theme::font(Weight::Medium)))
        .height(40)
        .padding([10, 18])
        .style(fade_status(theme::outline, t))
        .on_press(msg)
        .into()
}

fn trim_modal(screen: &Screen, t: f32) -> Element<'_, Message> {
    let (a, b) = screen.range();
    let idle = screen.job.is_none();
    let mut body = column![
        text(strings::save_trimmed())
            .size(22)
            .font(theme::font(Weight::Light)),
        text(strings::selection_line(a, b)).color(DIM.fade(t)),
        option_button(
            strings::save_copy(),
            strings::save_copy_hint(),
            idle.then_some(Message::Playback(Msg::Trim { replace: false })),
            t,
        ),
        option_button(
            strings::replace_original(),
            strings::replace_original_hint(),
            idle.then_some(Message::Playback(Msg::Trim { replace: true })),
            t,
        ),
    ]
    .spacing(14);
    if let Some(job) = &screen.job {
        body = body.push(progress_line(strings::trimming(), job.progress()));
    } else {
        body = body.push(row![
            space().width(Length::Fill),
            cancel_button(Message::Playback(Msg::CloseModal), t)
        ]);
    }
    body.into()
}

fn delete_modal(screen: &Screen, t: f32) -> Element<'_, Message> {
    column![
        text(strings::ask_trash())
            .size(22)
            .font(theme::font(Weight::Light)),
        text(strings::ask_trash_hint()).color(DIM.fade(t)),
        row![
            space().width(Length::Fill),
            cancel_button(Message::Playback(Msg::CloseModal), t),
            button(text(strings::to_trash()).font(theme::font(Weight::Semibold)))
                .height(40)
                .padding([10, 18])
                .style(fade_status(theme::primary, t))
                .on_press(Message::ConfirmDelete(screen.id)),
        ]
        .spacing(10),
    ]
    .spacing(16)
    .into()
}

fn discord_modal<'a>(screen: &'a Screen, t: f32) -> Element<'a, Message> {
    let title = text(strings::export_title())
        .size(22)
        .font(theme::font(Weight::Light));
    match &screen.export {
        ExportState::Done { copied, .. } => {
            let done = if *copied {
                strings::export_done_clipboard()
            } else {
                strings::export_done()
            };
            return column![
                title,
                text(done).color(SOFT.fade(t)),
                row![
                    space().width(Length::Fill),
                    button(text(strings::show_in_folder()).font(theme::font(Weight::Medium)))
                        .height(40)
                        .padding([10, 18])
                        .style(fade_status(theme::outline, t))
                        .on_press(Message::Playback(Msg::ShowExported)),
                    button(text(strings::close()).font(theme::font(Weight::Semibold)))
                        .height(40)
                        .padding([10, 18])
                        .style(fade_status(theme::primary, t))
                        .on_press(Message::Playback(Msg::CloseModal)),
                ]
                .spacing(10),
            ]
            .spacing(16)
            .into();
        }
        ExportState::Running => {
            let progress = screen.job.as_ref().map_or(0.0, Job::progress);
            return column![
                title,
                progress_line(strings::exporting(), progress),
                row![
                    space().width(Length::Fill),
                    cancel_button(Message::Playback(Msg::ExportCancel), t)
                ],
            ]
            .spacing(16)
            .into();
        }
        ExportState::Idle => {}
    }
    let limits = row(LIMITS
        .iter()
        .map(|&mb| {
            button(
                container(text(strings::limit_label(mb)).font(theme::font(Weight::Medium)))
                    .center_x(Length::Fill),
            )
            .width(Length::Fill)
            .padding([9, 8])
            .style(fade_status(
                theme::choice(!screen.own_limit && screen.limit == mb),
                t,
            ))
            .on_press(Message::Playback(Msg::Limit(mb)))
            .into()
        })
        .chain(std::iter::once(
            button(
                container(text(strings::own_limit()).font(theme::font(Weight::Medium)))
                    .center_x(Length::Fill),
            )
            .width(Length::Fill)
            .padding([9, 8])
            .style(fade_status(theme::choice(screen.own_limit), t))
            .on_press(Message::Playback(Msg::OwnLimit))
            .into(),
        )))
    .spacing(6);
    let mb = if screen.own_limit {
        screen
            .custom_limit
            .parse::<u32>()
            .unwrap_or(0)
            .clamp(1, 4000)
    } else {
        screen.limit
    };
    let mut body = column![
        title,
        text(strings::size_limit()).color(SOFT.fade(t)),
        limits
    ]
    .spacing(12);
    if screen.own_limit {
        body = body.push(
            row![
                text_input("25", &screen.custom_limit)
                    .on_input(|v| Message::Playback(Msg::CustomLimit(v)))
                    .width(100)
                    .padding([9, 12])
                    .style(fade_status(theme::field_input, t)),
                text(strings::megabytes()).color(SOFT.fade(t)),
            ]
            .spacing(10)
            .align_y(Alignment::Center),
        );
    } else {
        body = body.push(faded_caption(t, strings::limit_hint(mb)));
    }
    let trimmed = screen.trimmed();
    let scope = |label: &'a str, whole: bool, enabled: bool| {
        button(container(text(label).font(theme::font(Weight::Medium))).center_x(Length::Fill))
            .width(Length::Fill)
            .padding([9, 8])
            .style(fade_status(theme::choice(screen.whole == whole), t))
            .on_press_maybe(enabled.then_some(Message::Playback(Msg::ExportWhole(whole))))
    };
    body = body
        .push(text(strings::what_to_export()).color(SOFT.fade(t)))
        .push(
            row![
                scope(strings::export_part(), false, trimmed),
                scope(strings::export_whole(), true, true)
            ]
            .spacing(6),
        );
    if screen.layout().has_mic() {
        body = body.push(faded_caption(t, strings::export_mix_hint()));
    }
    if let Some(info) = &screen.status.info {
        let seconds = if screen.whole {
            info.duration
        } else {
            let (a, b) = screen.range();
            b - a
        };
        let plan = editor::plan_export(
            seconds,
            info.width,
            info.height,
            info.fps,
            u64::from(mb) * 1024 * 1024,
        );
        let (res, words) = strings::export_forecast(plan.height, plan.fps, plan.quality);
        let color = if plan.quality == editor::Quality::Low {
            theme::WHITE
        } else {
            SOFT
        };
        body = body.push(
            container(
                column![
                    text(res).font(theme::font(Weight::Medium)),
                    text(words).size(13).color(color.fade(t))
                ]
                .spacing(4),
            )
            .padding([12, 14])
            .width(Length::Fill)
            .style(fade_style(theme::well(16.0), t)),
        );
    }
    body.push(
        row![
            space().width(Length::Fill),
            cancel_button(Message::Playback(Msg::CloseModal), t),
            button(text(strings::export()).font(theme::font(Weight::Semibold)))
                .height(40)
                .padding([10, 18])
                .style(fade_status(theme::primary, t))
                .on_press(Message::Playback(Msg::ExportStart)),
        ]
        .spacing(10),
    )
    .into()
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use kuroclip_core::{AppPaths, Settings};

    use super::*;

    fn app_with_clip(dir: &Path) -> App {
        let clip = dir.join("clip.mp4");
        media::fixtures::write_clip(
            &clip,
            4,
            320,
            180,
            30,
            &[("Mix", 300.0), ("Game", 440.0), ("Microphone", 880.0)],
        )
        .unwrap();
        let start = super::super::StartView {
            page: super::super::Page::Library,
            tab: super::super::Tab::Sound,
            open: Some(clip),
            hidden: false,
        };
        let launch = super::super::Launch {
            instance_key: "Kuroclip.test".into(),
            manage_autostart: false,
        };
        let (mut app, _) = App::boot(
            AppPaths::in_root(&dir.join("data")),
            Settings::default(),
            start,
            launch,
        );
        let begun = Instant::now();
        while app
            .playback
            .as_ref()
            .is_none_or(|s| s.status.info.is_none() || s.frame.is_none())
        {
            assert!(
                begun.elapsed() < Duration::from_secs(10),
                "the clip did not open"
            );
            let _ = app.playback_update(Msg::Tick);
            std::thread::sleep(Duration::from_millis(10));
        }
        app
    }

    fn screen(app: &App) -> &Screen {
        app.playback.as_ref().unwrap()
    }

    #[test]
    fn modal_animates_again_after_player_closed() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app_with_clip(dir.path());
        let _ = app.playback_update(Msg::Open(Modal::Delete));
        // The first modal has fully opened.
        std::thread::sleep(Duration::from_millis(350));
        let (id, path) = (screen(&app).id, screen(&app).path.clone());
        let _ = app.close_player();
        let _ = app.open_player_at(id, path);
        let _ = app.playback_update(Msg::Open(Modal::Trim));
        let t = app.anims.t(AnimKey::Modal, true, Instant::now());
        assert!(t < 0.5, "the modal popped in at {t}");
    }

    #[test]
    fn release_drops_decoder() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app_with_clip(dir.path());
        let _ = app.close_player();
        assert!(app.playback.is_none());
        let leaving = app.leaving_player.as_ref().expect("kept for the fade");
        assert!(leaving.player.is_none(), "the file must be closed");
        assert!(leaving.frame.is_some(), "the last picture stays on screen");
    }

    #[test]
    fn handles_follow_drags_and_keep_apart() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app_with_clip(dir.path());
        let duration = screen(&app).duration();
        assert!((duration - 4.0).abs() < 0.1);
        let _ = app.playback_update(Msg::Drag(Grip::Start, 0.25));
        let _ = app.playback_update(Msg::Drag(Grip::End, 0.75));
        let (a, b) = screen(&app).range();
        assert!((a - duration * 0.25).abs() < 1e-6 && (b - duration * 0.75).abs() < 1e-6);
        assert!(screen(&app).trimmed());
        // The start handle cannot pass the end one.
        let _ = app.playback_update(Msg::Drag(Grip::Start, 0.95));
        let (a, b) = screen(&app).range();
        assert!((b - a - MIN_PART).abs() < 1e-6);
        let _ = app.playback_update(Msg::ResetTrim);
        assert!(!screen(&app).trimmed());
    }

    #[test]
    fn i_and_o_mark_the_current_position() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app_with_clip(dir.path());
        let _ = app.playback_update(Msg::PlayPause);
        let _ = app.playback_update(Msg::Drag(Grip::Position, 0.5));
        std::thread::sleep(Duration::from_millis(300));
        let _ = app.playback_update(Msg::Tick);
        let at = screen(&app).status.position;
        let _ = app.playback_update(Msg::Key(Key::Character("i".into())));
        assert!((screen(&app).range().0 - at).abs() < 1e-6);
        // Russian layout: the same key types "щ".
        let _ = app.playback_update(Msg::Key(Key::Character("щ".into())));
        assert!((screen(&app).range().1 - at.max(screen(&app).range().0 + MIN_PART)).abs() < 1e-6);
    }

    #[test]
    fn volumes_mute_and_speed() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app_with_clip(dir.path());
        assert!(screen(&app).layout().has_mic());
        let _ = app.playback_update(Msg::Volume(Track::Game, 50));
        let _ = app.playback_update(Msg::Mute(Track::Mic));
        let _ = app.playback_update(Msg::Master(80));
        let (game, mic) = screen(&app).gains();
        assert!((game - 0.4).abs() < 1e-6);
        assert_eq!(mic, 0.0);
        let _ = app.playback_update(Msg::Speed(0.5));
        assert_eq!(screen(&app).speed, 0.5);
    }

    #[test]
    fn modals_open_close_and_escape_goes_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app_with_clip(dir.path());
        let _ = app.playback_update(Msg::Open(Modal::Discord));
        assert_eq!(screen(&app).modal, Some(Modal::Discord));
        // A whole clip is exported when nothing is trimmed.
        assert!(screen(&app).whole);
        let _ = app.playback_update(Msg::Key(Key::Named(Named::Escape)));
        assert!(!screen(&app).modal_open);
        // The window stays drawn while it fades out.
        assert_eq!(screen(&app).modal, Some(Modal::Discord));
        let _ = app.playback_update(Msg::Key(Key::Named(Named::Escape)));
        assert!(app.playback.is_none());
    }

    #[test]
    fn grips_are_found_near_the_handles() {
        let bar = TrimBar {
            duration: 10.0,
            position: 5.0,
            a: 2.0,
            b: 8.0,
        };
        assert_eq!(bar.grip_at(200.0, 1000.0), Grip::Start);
        assert_eq!(bar.grip_at(805.0, 1000.0), Grip::End);
        assert_eq!(bar.grip_at(500.0, 1000.0), Grip::Position);
    }

    #[test]
    fn output_names_do_not_clash() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("Clip.mp4");
        std::fs::write(&src, b"x").unwrap();
        let copy = trimmed_name(&src, false);
        assert_eq!(copy.file_name().unwrap(), "Clip (trimmed).mp4");
        std::fs::write(&copy, b"x").unwrap();
        assert_eq!(
            trimmed_name(&src, false).file_name().unwrap(),
            "Clip (trimmed 2).mp4"
        );
        assert_eq!(
            trimmed_name(&src, true).file_name().unwrap(),
            "Clip (trim-tmp).mp4"
        );
    }
}

#[cfg(test)]
mod job_tests {
    use super::*;

    #[test]
    fn copy_trim_and_export_write_their_files() {
        let dir = tempfile::tempdir().unwrap();
        let clip = dir.path().join("Clip.mp4");
        media::fixtures::write_clip(
            &clip,
            4,
            320,
            180,
            30,
            &[("Mix", 300.0), ("Game", 440.0), ("Microphone", 880.0)],
        )
        .unwrap();
        let (progress, cancel) = (AtomicU32::new(0), AtomicBool::new(false));
        let range = editor::Range {
            start: 1.0,
            end: 3.0,
        };
        let trimmed = run_trim(&clip, range, false, false, &progress, &cancel).unwrap();
        assert_eq!(trimmed.file_name().unwrap(), "Clip (trimmed).mp4");
        assert!(clip.exists() && trimmed.exists());
        assert!(f32::from_bits(progress.load(Ordering::Relaxed)) > 0.5);

        let exports = dir.path().join("Discord");
        let job = editor::ExportJob {
            range,
            limit_bytes: 20 * 1024 * 1024,
            game_gain: 1.0,
            mic_gain: 0.5,
        };
        let (path, size) = run_export(&clip, &exports, &job, &progress, &cancel).unwrap();
        assert_eq!(path.file_name().unwrap(), "Clip (Discord).mp4");
        assert!(size > 0 && size <= job.limit_bytes);
    }
}
