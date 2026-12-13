//! iced application: state, messages and the window frame. Screens live in submodules.

mod ambient;
mod anim;
mod drawer;
mod feed;
mod icons;
mod library;
mod settings;
mod sidebar;
mod strings;
mod theme;
mod toast;
mod viewer;
mod widgets;

use std::path::PathBuf;
use std::time::Duration;

use capture_core::settings::{CaptureSource, Codec, Container, ImageFormat, Quality};
use capture_core::{AppPaths, Settings};
use iced::keyboard::{self, Key, key::Named};
use iced::mouse::Interaction;
use iced::time::{self, Instant};
use iced::widget::canvas::{self, Cache};
use iced::widget::{column, container, mouse_area, row, space, stack};
use iced::window::{self, Direction};
use iced::{Animation, Color, Element, Length, Size, Subscription, Task};

use ::library::{Command, Item, ItemId, LibraryHandle};

use self::anim::Anims;

/// Screen to open first. Set from the command line, e.g. `--page=settings --tab=keys`.
#[derive(Debug, Clone, Copy)]
pub struct StartView {
    pub page: Page,
    pub tab: Tab,
}

impl StartView {
    pub fn from_args(args: impl Iterator<Item = String>) -> Self {
        let mut view = Self {
            page: Page::Library,
            tab: Tab::Sound,
        };
        for arg in args {
            match arg.as_str() {
                "--page=settings" => view.page = Page::Settings,
                "--tab=recording" => view.tab = Tab::Recording,
                "--tab=storage" => view.tab = Tab::Storage,
                "--tab=keys" => view.tab = Tab::Keys,
                "--tab=general" => view.tab = Tab::General,
                _ => {}
            }
        }
        view
    }
}

pub fn run(paths: AppPaths, settings: Settings, start: StartView) -> iced::Result {
    let window = window::Settings {
        size: Size::new(1440.0, 920.0),
        min_size: Some(Size::new(1040.0, 680.0)),
        decorations: false,
        platform_specific: window::settings::PlatformSpecific {
            undecorated_shadow: true,
            corner_preference: window::settings::platform::CornerPreference::Round,
            ..Default::default()
        },
        ..window::Settings::default()
    };
    let app = iced::application(
        move || App::boot(paths.clone(), settings.clone(), start),
        App::update,
        App::view,
    );
    theme::FONT_FILES
        .into_iter()
        .fold(app, |app, bytes| app.font(bytes))
        .title(|_: &App| strings::APP_NAME.to_owned())
        .theme(|_: &App| theme::app_theme())
        .subscription(App::subscription)
        .window(window)
        .default_font(theme::FONT)
        .antialiasing(true)
        .run()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Page {
    Library,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tab {
    Sound,
    Recording,
    Storage,
    Keys,
    General,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Filter {
    All,
    Video,
    Screenshots,
    Favorites,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortOrder {
    Newest,
    Oldest,
    Size,
    Duration,
}

impl SortOrder {
    pub const ALL: [Self; 4] = [Self::Newest, Self::Oldest, Self::Size, Self::Duration];
}

impl std::fmt::Display for SortOrder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Newest => strings::SORT_NEW,
            Self::Oldest => strings::SORT_OLD,
            Self::Size => strings::SORT_SIZE,
            Self::Duration => strings::SORT_DURATION,
        })
    }
}

/// Boolean settings that are shown as switches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Toggle {
    Mic,
    Noise,
    Buffer,
    Limit,
    Autostart,
    Tray,
    SaveSound,
    SaveNotify,
    CopyDiscord,
    PreviewSound,
}

impl Toggle {
    fn field(self, s: &mut Settings) -> &mut bool {
        match self {
            Self::Mic => &mut s.audio.mic_enabled,
            Self::Noise => &mut s.audio.noise.enabled,
            Self::Buffer => &mut s.capture.buffer_enabled,
            Self::Limit => &mut s.storage.limit_enabled,
            Self::Autostart => &mut s.general.autostart,
            Self::Tray => &mut s.general.close_to_tray,
            Self::SaveSound => &mut s.general.sound_on_save,
            Self::SaveNotify => &mut s.general.notify_on_save,
            Self::CopyDiscord => &mut s.general.copy_discord_export,
            Self::PreviewSound => &mut s.general.preview_sound,
        }
    }

    pub fn get(self, s: &Settings) -> bool {
        match self {
            Self::Mic => s.audio.mic_enabled,
            Self::Noise => s.audio.noise.enabled,
            Self::Buffer => s.capture.buffer_enabled,
            Self::Limit => s.storage.limit_enabled,
            Self::Autostart => s.general.autostart,
            Self::Tray => s.general.close_to_tray,
            Self::SaveSound => s.general.sound_on_save,
            Self::SaveNotify => s.general.notify_on_save,
            Self::CopyDiscord => s.general.copy_discord_export,
            Self::PreviewSound => s.general.preview_sound,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Folder {
    Clips,
    Screenshots,
    Discord,
    Buffer,
}

impl Folder {
    pub const ALL: [Self; 4] = [Self::Clips, Self::Screenshots, Self::Discord, Self::Buffer];

    fn field(self, s: &mut Settings) -> &mut PathBuf {
        match self {
            Self::Clips => &mut s.storage.clips_dir,
            Self::Screenshots => &mut s.storage.screenshots_dir,
            Self::Discord => &mut s.storage.discord_dir,
            Self::Buffer => &mut s.storage.buffer_dir,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Hotkey {
    SaveClip,
    Record,
    Screenshot,
}

impl Hotkey {
    pub const ALL: [Self; 3] = [Self::SaveClip, Self::Record, Self::Screenshot];

    fn field(self, s: &mut Settings) -> &mut String {
        match self {
            Self::SaveClip => &mut s.hotkeys.save_clip,
            Self::Record => &mut s.hotkeys.toggle_recording,
            Self::Screenshot => &mut s.hotkeys.screenshot,
        }
    }
}

/// Keys of the running UI transitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AnimKey {
    Nav(Page),
    Tab(Tab),
    Filter(Filter),
    Switch(Toggle),
    Card(ItemId),
    Hotkey(Hotkey),
    Recording,
    Tags,
    Toast,
    Drawer,
}

#[derive(Debug, Clone)]
pub enum Message {
    WindowFound(Option<window::Id>),
    WindowResized(Size),
    Frame(Instant),
    DragWindow,
    ResizeWindow(Direction),
    Minimize,
    ToggleMaximize,
    Close,

    Navigate(Page),
    ToggleTags,
    PickTag(String),
    ClearTag,
    OpenClipsFolder,

    Search(String),
    ToggleRecording,
    SaveClip,
    Filter(Filter),
    Sort(SortOrder),
    Hover(Option<ItemId>),
    ToggleFavorite(ItemId),
    AskDelete(ItemId),
    CancelDelete,
    ConfirmDelete(ItemId),
    Undo,
    Tick(Instant),
    /// Esc, even when a text field used it to drop focus.
    Escape,
    OpenDrawer(ItemId),
    DrawerTitle(String),
    DrawerDescription(iced::widget::text_editor::Action),
    DrawerTagInput(String),
    DrawerAddTag,
    DrawerPickTag(String),
    DrawerRemoveTag(String),
    DrawerFavorite,
    DrawerSave,
    DrawerCancel,
    OpenItem(ItemId),
    ViewerBack,
    CopyFile(ItemId),
    Copied(Result<(), String>),
    RevealInExplorer(ItemId),
    LibraryReady(LibraryHandle),
    Library(::library::Event),
    ResetFilters,

    Tab(Tab),
    Toggle(Toggle),
    MicVolume(u8),
    SystemVolume(u8),
    NoiseStrength(u8),
    NoiseThreshold(u8),
    NoiseRelease(u16),
    BufferPreset(u32),
    BufferCustom,
    CustomMinutes(String),
    Source(CaptureSource),
    Codec(Codec),
    Fps(u16),
    Quality(Quality),
    Container(Container),
    LimitGb(u32),
    ShotFormat(ImageFormat),
    PickFolder(Folder),
    FolderPicked(Folder, Option<PathBuf>),
    ListenHotkey(Hotkey),
    Key(keyboard::Event),
    ResetHotkeys,
    FlushSettings,
    SettingsSaved(Result<(), String>),
    /// For controls that have nothing to change yet (device lists before phase 4).
    Ignore,
}

pub struct App {
    paths: AppPaths,
    settings: Settings,
    dirty: bool,
    saving: bool,
    window: Option<window::Id>,
    /// Logical width of the window; the library header adapts to it.
    window_width: f32,
    now: Instant,
    anims: Anims<AnimKey>,

    page: Page,
    tab: Tab,

    items: Vec<Item>,
    library: Option<LibraryHandle>,
    search: String,
    filter: Filter,
    sort: SortOrder,
    tag: Option<String>,
    tags_open: bool,
    hover: Option<ItemId>,
    recording: bool,

    glow_from: [Color; 2],
    glow_to: [Color; 2],
    glow: Animation<bool>,
    ambient: Cache,

    custom_length: bool,
    custom_minutes: String,
    listening: Option<Hotkey>,

    /// Card that shows "move to the recycle bin?".
    confirm: Option<ItemId>,
    toast: Option<toast::Toast>,
    toast_on: bool,
    drawer: Option<drawer::Draft>,
    drawer_open: bool,
    /// Screenshot shown full size instead of the grid.
    viewer: Option<ItemId>,
}

impl App {
    fn boot(paths: AppPaths, settings: Settings, start: StartView) -> (Self, Task<Message>) {
        let glow = [theme::MUTED, theme::SOFT];
        let seconds = settings.capture.buffer_seconds;
        let custom_length = !capture_core::settings::BUFFER_PRESETS.contains(&seconds);
        let app = Self {
            paths,
            dirty: false,
            saving: false,
            window: None,
            window_width: 1440.0,
            now: Instant::now(),
            anims: Anims::new(),
            page: start.page,
            tab: start.tab,
            items: Vec::new(),
            library: None,
            search: String::new(),
            filter: Filter::All,
            sort: SortOrder::Newest,
            tag: None,
            tags_open: true,
            hover: None,
            recording: false,
            glow_from: glow,
            glow_to: glow,
            glow: anim::transition(true),
            ambient: Cache::new(),
            custom_length,
            custom_minutes: (seconds / 60).max(1).to_string(),
            listening: None,
            confirm: None,
            toast: None,
            toast_on: false,
            drawer: None,
            drawer_open: false,
            viewer: None,
            settings,
        };
        (app, window::oldest().map(Message::WindowFound))
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        let now = Instant::now();
        self.now = now;
        match message {
            Message::WindowFound(id) => {
                self.window = id;
                return self.with_window(|id| window::size(id).map(Message::WindowResized));
            }
            Message::WindowResized(size) => self.window_width = size.width,
            Message::Frame(at) => {
                self.now = at;
                if self.glow.is_animating(at) {
                    self.ambient.clear();
                }
            }
            Message::DragWindow => return self.with_window(window::drag),
            Message::ResizeWindow(direction) => {
                return self.with_window(move |id| window::drag_resize(id, direction));
            }
            Message::Minimize => return self.with_window(|id| window::minimize(id, true)),
            Message::ToggleMaximize => return self.with_window(window::toggle_maximize),
            Message::Close => {
                if self.dirty
                    && let Err(err) = self.settings.save(&self.paths.settings_file())
                {
                    tracing::error!(error = %err, "could not save settings on exit");
                }
                tracing::info!("window closed");
                return iced::exit();
            }

            Message::Navigate(page) => {
                self.anims.set(AnimKey::Nav(self.page), false, now);
                self.anims.set(AnimKey::Nav(page), true, now);
                self.page = page;
                self.listening = None;
            }
            Message::ToggleTags => {
                self.tags_open = !self.tags_open;
                self.anims.set(AnimKey::Tags, self.tags_open, now);
            }
            Message::PickTag(tag) => {
                self.tag = (self.tag.as_deref() != Some(tag.as_str())).then_some(tag);
                self.page_to_library(now);
            }
            Message::ClearTag => self.tag = None,
            Message::OpenClipsFolder => {
                let dir = self.settings.storage.clips_dir.clone();
                return Task::perform(open_folder(dir), |_| Message::Frame(Instant::now()));
            }

            Message::Search(query) => self.search = query,
            Message::ToggleRecording => {
                self.recording = !self.recording;
                self.anims.set(AnimKey::Recording, self.recording, now);
                tracing::info!(
                    recording = self.recording,
                    "record button (capture comes in phase 5)"
                );
            }
            Message::SaveClip => tracing::info!("save clip pressed (capture comes in phase 5)"),
            Message::Filter(filter) => {
                self.anims.set(AnimKey::Filter(self.filter), false, now);
                self.anims.set(AnimKey::Filter(filter), true, now);
                self.filter = filter;
            }
            Message::Sort(sort) => self.sort = sort,
            Message::Hover(id) => self.set_hover(id, now),
            Message::ToggleFavorite(id) => {
                if let Some(item) = self.items.iter_mut().find(|i| i.id == id) {
                    item.favorite = !item.favorite;
                    let on = item.favorite;
                    self.send(Command::SetFavorite(id, on));
                }
            }
            Message::AskDelete(id) => self.confirm = Some(id),
            Message::CancelDelete => self.confirm = None,
            Message::ConfirmDelete(id) => {
                self.confirm = None;
                self.send(Command::Trash(id));
                self.set_hover(None, now);
            }
            Message::Undo => {
                if let Some(id) = self.toast.as_ref().and_then(|t| t.undo) {
                    self.send(Command::Restore(id));
                }
                self.hide_toast(now);
            }
            Message::Tick(at) => {
                if self.toast_on && self.toast.as_ref().is_some_and(|t| t.expired(at)) {
                    self.hide_toast(now);
                }
            }
            Message::OpenDrawer(id) => {
                if let Some(item) = feed::find(&self.items, id) {
                    self.drawer = Some(drawer::Draft::from_item(item));
                    self.drawer_open = true;
                    self.anims.set(AnimKey::Drawer, true, now);
                }
            }
            Message::DrawerTitle(title) => {
                if let Some(d) = &mut self.drawer {
                    d.title = title;
                }
            }
            Message::DrawerDescription(action) => {
                if let Some(d) = &mut self.drawer {
                    d.description.perform(action);
                }
            }
            Message::DrawerTagInput(input) => {
                if let Some(d) = &mut self.drawer {
                    d.tag_input = input;
                }
            }
            Message::DrawerAddTag => {
                if let Some(d) = &mut self.drawer {
                    let tag = d.tag_input.clone();
                    d.add_tag(&tag);
                }
                return iced::widget::operation::focus(drawer::TAG_INPUT);
            }
            Message::DrawerPickTag(tag) => {
                if let Some(d) = &mut self.drawer {
                    d.add_tag(&tag);
                }
            }
            Message::DrawerRemoveTag(tag) => {
                if let Some(d) = &mut self.drawer {
                    d.tags.retain(|t| *t != tag);
                }
            }
            Message::DrawerFavorite => {
                if let Some(d) = &mut self.drawer {
                    d.favorite = !d.favorite;
                }
            }
            Message::DrawerSave => {
                if let Some(d) = &self.drawer {
                    self.send(Command::UpdateMeta(d.id, d.edit()));
                }
                self.close_drawer(now);
            }
            Message::DrawerCancel => self.close_drawer(now),
            Message::OpenItem(id) => match feed::find(&self.items, id) {
                Some(item) if item.kind == ::library::Kind::Screenshot => {
                    self.viewer = Some(id);
                    self.confirm = None;
                    self.set_hover(None, now);
                }
                Some(item) => {
                    return Task::perform(open_file(item.path.clone()), |_| {
                        Message::Frame(Instant::now())
                    });
                }
                None => {}
            },
            Message::ViewerBack => {
                self.viewer = None;
                self.confirm = None;
            }
            Message::CopyFile(id) => {
                if let Some(item) = feed::find(&self.items, id) {
                    return Task::perform(viewer::copy_file(item.path.clone()), Message::Copied);
                }
            }
            Message::Copied(result) => {
                let text = match result {
                    Ok(()) => strings::COPIED,
                    Err(err) => {
                        tracing::warn!(error = %err, "cannot copy file to the clipboard");
                        strings::COPY_FAILED
                    }
                };
                self.show_toast(text.to_owned(), None, now);
            }
            Message::RevealInExplorer(id) => {
                if let Some(item) = feed::find(&self.items, id) {
                    return Task::perform(viewer::reveal(item.path.clone()), |_| {
                        Message::Frame(Instant::now())
                    });
                }
            }
            Message::LibraryReady(handle) => self.library = Some(handle),
            Message::Library(event) => {
                if let ::library::Event::Error(err) = &event {
                    tracing::debug!(error = %err, "library reported a problem");
                }
                match &event {
                    ::library::Event::RestoreFailed(..) => {
                        self.show_toast(strings::RESTORE_FAILED.to_owned(), None, now);
                    }
                    ::library::Event::TrashFailed(..) => {
                        self.show_toast(strings::TRASH_FAILED.to_owned(), None, now);
                    }
                    _ => {}
                }
                if let Some(item) = feed::apply(&mut self.items, &event) {
                    self.show_toast(strings::trashed(&item.title), Some(item.id), now);
                }
                if self
                    .viewer
                    .is_some_and(|id| feed::find(&self.items, id).is_none())
                {
                    self.viewer = None;
                }
                if self
                    .hover
                    .is_some_and(|id| feed::find(&self.items, id).is_none())
                {
                    self.set_hover(None, now);
                }
            }
            Message::ResetFilters => {
                self.search.clear();
                self.tag = None;
                return self.update(Message::Filter(Filter::All));
            }

            Message::Tab(tab) => {
                self.anims.set(AnimKey::Tab(self.tab), false, now);
                self.anims.set(AnimKey::Tab(tab), true, now);
                self.tab = tab;
                self.listening = None;
            }
            Message::Toggle(toggle) => {
                let field = toggle.field(&mut self.settings);
                *field = !*field;
                let on = *field;
                self.anims.set(AnimKey::Switch(toggle), on, now);
                self.dirty = true;
            }
            Message::MicVolume(v) => self.change(|s| s.audio.mic_volume = v),
            Message::SystemVolume(v) => self.change(|s| s.audio.system_volume = v),
            Message::NoiseStrength(v) => self.change(|s| s.audio.noise.strength = v),
            Message::NoiseThreshold(v) => self.change(|s| s.audio.noise.voice_threshold = v),
            Message::NoiseRelease(v) => self.change(|s| s.audio.noise.release_ms = v),
            Message::BufferPreset(seconds) => {
                self.custom_length = false;
                self.change(|s| s.capture.buffer_seconds = seconds);
            }
            Message::BufferCustom => {
                self.custom_length = true;
                self.apply_custom_minutes();
            }
            Message::CustomMinutes(input) => {
                self.custom_minutes = input.chars().filter(char::is_ascii_digit).take(2).collect();
                self.apply_custom_minutes();
            }
            Message::Source(v) => self.change(|s| s.capture.source = v),
            Message::Codec(v) => self.change(|s| s.capture.codec = v),
            Message::Fps(v) => self.change(|s| s.capture.fps = v),
            Message::Quality(v) => self.change(|s| s.capture.quality = v),
            Message::Container(v) => self.change(|s| s.capture.container = v),
            Message::LimitGb(v) => self.change(|s| s.storage.limit_gb = v),
            Message::ShotFormat(v) => self.change(|s| s.storage.screenshot_format = v),
            Message::PickFolder(folder) => {
                let start = self.folder(folder).to_path_buf();
                return Task::perform(pick_folder(start), move |picked| {
                    Message::FolderPicked(folder, picked)
                });
            }
            Message::FolderPicked(folder, Some(path)) => {
                self.change(|s| *folder.field(s) = path);
                self.send(Command::SetRoots(feed::roots(&self.settings)));
            }
            Message::FolderPicked(_, None) | Message::Ignore => {}
            Message::ListenHotkey(key) => {
                let next = (self.listening != Some(key)).then_some(key);
                if let Some(old) = self.listening {
                    self.anims.set(AnimKey::Hotkey(old), false, now);
                }
                if let Some(new) = next {
                    self.anims.set(AnimKey::Hotkey(new), true, now);
                }
                self.listening = next;
            }
            Message::Key(event) => self.capture_hotkey(event, now),
            Message::Escape => {
                if self.drawer_open {
                    self.close_drawer(now);
                } else if self.confirm.is_some() {
                    self.confirm = None;
                } else {
                    self.viewer = None;
                }
            }
            Message::ResetHotkeys => {
                if let Some(old) = self.listening.take() {
                    self.anims.set(AnimKey::Hotkey(old), false, now);
                }
                self.change(|s| s.hotkeys = Default::default());
            }
            Message::FlushSettings => {
                if self.dirty && !self.saving {
                    self.dirty = false;
                    self.saving = true;
                    let settings = self.settings.clone();
                    let path = self.paths.settings_file();
                    return Task::perform(save_settings(settings, path), Message::SettingsSaved);
                }
            }
            Message::SettingsSaved(result) => {
                self.saving = false;
                if let Err(err) = result {
                    tracing::error!(error = %err, "could not save settings");
                    self.dirty = true;
                }
            }
        }
        Task::none()
    }

    fn view(&self) -> Element<'_, Message> {
        let page = match self.page {
            Page::Library => library::view(self),
            Page::Settings => settings::view(self),
        };
        let body = row![sidebar::view(self), page]
            .spacing(16)
            .height(Length::Fill);
        let framed = resize_frame(container(body).padding(10).into());
        let colors = self.glow_colors();
        let background = canvas::Canvas::new(ambient::Ambient {
            cache: &self.ambient,
            colors,
        })
        .width(Length::Fill)
        .height(Length::Fill);
        let mut layers = stack![background, framed];
        let drawer_t = self.anims.t(AnimKey::Drawer, self.drawer_open, self.now);
        if let Some(draft) = &self.drawer
            && drawer_t > 0.01
        {
            layers = layers.push(drawer::overlay(self, draft, drawer_t));
        }
        let toast_t = self.anims.t(AnimKey::Toast, self.toast_on, self.now);
        if let Some(toast) = &self.toast
            && toast_t > 0.01
        {
            layers = layers.push(toast::view(toast, toast_t));
        }
        layers.into()
    }

    fn subscription(&self) -> Subscription<Message> {
        let mut subs = Vec::new();
        if self.anims.is_animating(self.now) || self.glow.is_animating(self.now) {
            subs.push(window::frames().map(Message::Frame));
        }
        if self.dirty {
            subs.push(time::every(Duration::from_millis(400)).map(|_| Message::FlushSettings));
        }
        if self.listening.is_some() {
            subs.push(keyboard::listen().map(Message::Key));
        } else if self.drawer_open || self.confirm.is_some() || self.viewer.is_some() {
            subs.push(iced::event::listen_with(escape_key));
        }
        if self.toast_on {
            subs.push(time::every(Duration::from_millis(250)).map(Message::Tick));
        }
        subs.push(window::resize_events().map(|(_, size)| Message::WindowResized(size)));
        subs.push(Subscription::run_with(
            feed::boot(&self.paths, &self.settings),
            feed::stream,
        ));
        Subscription::batch(subs)
    }

    // ---- helpers ----

    fn with_window(&self, f: impl FnOnce(window::Id) -> Task<Message>) -> Task<Message> {
        self.window.map_or_else(Task::none, f)
    }

    fn show_toast(&mut self, text: String, undo: Option<ItemId>, now: Instant) {
        self.toast = Some(toast::Toast::new(text, undo, now));
        self.toast_on = true;
        self.anims.set(AnimKey::Toast, true, now);
    }

    fn hide_toast(&mut self, now: Instant) {
        self.toast_on = false;
        self.anims.set(AnimKey::Toast, false, now);
    }

    fn close_drawer(&mut self, now: Instant) {
        self.drawer_open = false;
        self.anims.set(AnimKey::Drawer, false, now);
    }

    fn send(&self, command: Command) {
        match &self.library {
            Some(library) => {
                if let Err(err) = library.send(command) {
                    tracing::error!(error = %err, "library command was not delivered");
                }
            }
            None => tracing::warn!("library is not ready yet"),
        }
    }

    fn change(&mut self, f: impl FnOnce(&mut Settings)) {
        f(&mut self.settings);
        self.settings.sanitize();
        self.dirty = true;
    }

    fn apply_custom_minutes(&mut self) {
        if let Ok(minutes) = self.custom_minutes.parse::<u32>() {
            let minutes = minutes.clamp(1, 60);
            self.change(|s| s.capture.buffer_seconds = minutes * 60);
        }
    }

    fn page_to_library(&mut self, now: Instant) {
        if self.page != Page::Library {
            self.anims.set(AnimKey::Nav(self.page), false, now);
            self.anims.set(AnimKey::Nav(Page::Library), true, now);
            self.page = Page::Library;
        }
    }

    fn set_hover(&mut self, id: Option<ItemId>, now: Instant) {
        if self.hover == id {
            return;
        }
        if let Some(old) = self.hover {
            self.anims.set(AnimKey::Card(old), false, now);
        }
        if let Some(new) = id {
            self.anims.set(AnimKey::Card(new), true, now);
            if let Some(colors) = feed::find(&self.items, new).and_then(feed::glow) {
                self.glow_from = self.glow_colors();
                self.glow_to = colors;
                self.glow = anim::transition(false).duration(Duration::from_millis(1200));
                self.glow.go_mut(true, now);
                self.ambient.clear();
            }
        }
        self.hover = id;
    }

    fn glow_colors(&self) -> [Color; 2] {
        let t = self.glow.interpolate(0.0, 1.0, self.now);
        [
            theme::mix(self.glow_from[0], self.glow_to[0], t),
            theme::mix(self.glow_from[1], self.glow_to[1], t),
        ]
    }

    fn capture_hotkey(&mut self, event: keyboard::Event, now: Instant) {
        let Some(target) = self.listening else { return };
        let keyboard::Event::KeyPressed { key, modifiers, .. } = event else {
            return;
        };
        if key == Key::Named(Named::Escape) {
            self.listening = None;
            self.anims.set(AnimKey::Hotkey(target), false, now);
            return;
        }
        if let Some(combo) = hotkey_text(&key, modifiers) {
            self.listening = None;
            self.anims.set(AnimKey::Hotkey(target), false, now);
            self.change(|s| *target.field(s) = combo);
        }
    }

    // ---- read access for views ----

    fn switch_t(&self, toggle: Toggle) -> f32 {
        self.anims.t(
            AnimKey::Switch(toggle),
            toggle.get(&self.settings),
            self.now,
        )
    }

    fn hotkey(&self, key: Hotkey) -> &str {
        let keys = &self.settings.hotkeys;
        match key {
            Hotkey::SaveClip => &keys.save_clip,
            Hotkey::Record => &keys.toggle_recording,
            Hotkey::Screenshot => &keys.screenshot,
        }
    }

    fn folder(&self, folder: Folder) -> &std::path::Path {
        let storage = &self.settings.storage;
        match folder {
            Folder::Clips => &storage.clips_dir,
            Folder::Screenshots => &storage.screenshots_dir,
            Folder::Discord => &storage.discord_dir,
            Folder::Buffer => &storage.buffer_dir,
        }
    }
}

fn escape_key(event: iced::Event, _: iced::event::Status, _: window::Id) -> Option<Message> {
    match event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(Named::Escape),
            ..
        }) => Some(Message::Escape),
        _ => None,
    }
}

/// Text like "Ctrl+Shift+F10" for a key press, or `None` for a lone modifier.
fn hotkey_text(key: &Key, modifiers: keyboard::Modifiers) -> Option<String> {
    let name = match key {
        Key::Named(Named::Control | Named::Alt | Named::Shift | Named::Super | Named::Meta) => {
            return None;
        }
        Key::Named(named) => format!("{named:?}"),
        Key::Character(c) => c.to_uppercase(),
        Key::Unidentified => return None,
    };
    let mut parts = Vec::new();
    if modifiers.control() {
        parts.push("Ctrl".to_owned());
    }
    if modifiers.alt() {
        parts.push("Alt".to_owned());
    }
    if modifiers.shift() {
        parts.push("Shift".to_owned());
    }
    if modifiers.logo() {
        parts.push("Win".to_owned());
    }
    parts.push(name);
    Some(parts.join("+"))
}

/// Invisible strips around the window edge that resize the undecorated window.
fn resize_frame(content: Element<'_, Message>) -> Element<'_, Message> {
    const EDGE: f32 = 6.0;
    let grip =
        |w: Length, h: Length, dir: Direction, cursor: Interaction| -> Element<'_, Message> {
            mouse_area(space().width(w).height(h))
                .on_press(Message::ResizeWindow(dir))
                .interaction(cursor)
                .into()
        };
    let corner = |dir, cursor| grip(Length::Fixed(EDGE), Length::Fixed(EDGE), dir, cursor);
    column![
        row![
            corner(Direction::NorthWest, Interaction::ResizingDiagonallyDown),
            grip(
                Length::Fill,
                Length::Fixed(EDGE),
                Direction::North,
                Interaction::ResizingVertically
            ),
            corner(Direction::NorthEast, Interaction::ResizingDiagonallyUp),
        ],
        row![
            grip(
                Length::Fixed(EDGE),
                Length::Fill,
                Direction::West,
                Interaction::ResizingHorizontally
            ),
            content,
            grip(
                Length::Fixed(EDGE),
                Length::Fill,
                Direction::East,
                Interaction::ResizingHorizontally
            ),
        ]
        .height(Length::Fill),
        row![
            corner(Direction::SouthWest, Interaction::ResizingDiagonallyUp),
            grip(
                Length::Fill,
                Length::Fixed(EDGE),
                Direction::South,
                Interaction::ResizingVertically
            ),
            corner(Direction::SouthEast, Interaction::ResizingDiagonallyDown),
        ],
    ]
    .into()
}

async fn save_settings(settings: Settings, path: PathBuf) -> Result<(), String> {
    settings.save(&path).map_err(|err| format!("{err:#}"))
}

async fn pick_folder(start: PathBuf) -> Option<PathBuf> {
    rfd::AsyncFileDialog::new()
        .set_directory(start)
        .pick_folder()
        .await
        .map(|handle| handle.path().to_path_buf())
}

/// Explorer only understands backslashes; paths typed into config.toml may use `/`.
pub fn shell_path(path: &std::path::Path) -> PathBuf {
    PathBuf::from(path.to_string_lossy().replace('/', "\\"))
}

/// Opens a file with its default program (the system video player for clips).
async fn open_file(path: PathBuf) {
    if let Err(err) = std::process::Command::new("explorer")
        .arg(shell_path(&path))
        .spawn()
    {
        tracing::error!(error = %err, "cannot open file");
    }
}

async fn open_folder(dir: PathBuf) {
    if let Err(err) = std::fs::create_dir_all(&dir) {
        tracing::warn!(error = %err, path = %dir.display(), "cannot create clips folder");
    }
    if let Err(err) = std::process::Command::new("explorer")
        .arg(shell_path(&dir))
        .spawn()
    {
        tracing::error!(error = %err, "cannot open explorer");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::keyboard::Modifiers;

    #[test]
    fn shell_path_uses_backslashes() {
        assert_eq!(
            shell_path(std::path::Path::new(
                "C:/Users/me/Videos/Capture\\Night raid.mp4"
            )),
            PathBuf::from(r"C:\Users\me\Videos\Capture\Night raid.mp4")
        );
    }

    #[test]
    fn hotkey_text_joins_modifiers() {
        let key = Key::Named(Named::F10);
        assert_eq!(
            hotkey_text(&key, Modifiers::ALT).as_deref(),
            Some("Alt+F10")
        );
        let key = Key::Character("s".into());
        let mods = Modifiers::CTRL | Modifiers::SHIFT;
        assert_eq!(hotkey_text(&key, mods).as_deref(), Some("Ctrl+Shift+S"));
    }

    #[test]
    fn lone_modifier_is_ignored() {
        assert_eq!(hotkey_text(&Key::Named(Named::Alt), Modifiers::ALT), None);
    }
}
