//! iced application: state, messages and the window frame. Screens live in submodules.

mod ambient;
mod anim;
mod backdrop;
mod cleanup;
mod devices;
mod drawer;
mod dropdown;
mod fade;
mod feed;
mod icons;
mod keys;
mod library;
mod modal;
mod overlay;
mod playback;
mod recorder;
mod settings;
mod shift;
mod sidebar;
mod smooth_scroll;
mod strings;
mod targets;
mod theme;
mod toast;
mod transition;
mod updates;
mod veil;
mod video;
mod viewer;
mod widgets;

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use iced::keyboard::{self, Key, key::Named};
use iced::mouse::Interaction;
use iced::time::{self, Instant};
use iced::widget::canvas::{self, Cache};
use iced::widget::{column, container, mouse_area, row, space, stack};
use iced::window::{self, Direction};
use iced::{Animation, Color, Element, Length, Padding, Size, Subscription, Task, Vector};
pub use kuroclip_core::settings::Hotkey;
use kuroclip_core::settings::{
    CaptureMethod, CaptureSource, Codec, Container, ImageFormat, Language, Quality, StorageSettings,
};
use kuroclip_core::{AppPaths, Settings};

use ::library::{Command, Item, ItemId, LibraryHandle};

use platform::TrayEvent;

use self::anim::Anims;
use self::dropdown::MenuId;
use self::transition::Transition;

/// Screen to open first. Set from the command line, e.g. `--page=settings --tab=keys`, or
/// `--open=<video>` to start in the player. `--minimized` (autostart) starts in the tray.
#[derive(Debug, Clone)]
pub struct StartView {
    pub page: Page,
    pub tab: Tab,
    pub open: Option<PathBuf>,
    pub hidden: bool,
}

impl StartView {
    pub fn from_args(args: impl Iterator<Item = String>) -> Self {
        let mut view = Self {
            page: Page::Library,
            tab: Tab::Sound,
            open: None,
            hidden: false,
        };
        for arg in args {
            if let Some(path) = arg.strip_prefix("--open=") {
                view.open = Some(PathBuf::from(path));
                continue;
            }
            match arg.as_str() {
                "--page=settings" => view.page = Page::Settings,
                "--tab=recording" => view.tab = Tab::Recording,
                "--tab=storage" => view.tab = Tab::Storage,
                "--tab=keys" => view.tab = Tab::Keys,
                "--tab=general" => view.tab = Tab::General,
                MINIMIZED_ARG => view.hidden = true,
                _ => {}
            }
        }
        view
    }
}

/// Command-line switch for starting in the tray (the autostart command uses it).
pub const MINIMIZED_ARG: &str = "--minimized";

/// The autostart entry name from before the app was renamed to Kuroclip.
const LEGACY_AUTOSTART: &str = "Capture";

/// Removes the autostart entry the app wrote under its old name, if it still points at it.
fn drop_legacy_autostart() {
    let Ok(Some(command)) = platform::autostart_command(LEGACY_AUTOSTART) else {
        return;
    };
    if !command.to_lowercase().contains("capture.exe") {
        return;
    }
    match platform::set_autostart(LEGACY_AUTOSTART, None) {
        Ok(()) => tracing::info!("removed the autostart entry of the old app name"),
        Err(err) => tracing::warn!(error = %err, "old autostart entry not removed"),
    }
}

/// How this copy of the app was started.
#[derive(Debug, Clone)]
pub struct Launch {
    /// Names this instance: the tray window carries it so a second launch can wake us.
    pub instance_key: String,
    /// Whether the app keeps the Windows autostart entry in line with the setting.
    /// Off for debug builds and test data folders: they must not register themselves.
    pub manage_autostart: bool,
}

pub fn run(paths: AppPaths, settings: Settings, start: StartView, launch: Launch) -> iced::Result {
    // A daemon: the main window plus the overlay windows. It does not end when a window
    // closes; `App::quit` ends it.
    let app = iced::daemon(
        move || {
            App::boot(
                paths.clone(),
                settings.clone(),
                start.clone(),
                launch.clone(),
            )
        },
        App::update,
        App::view,
    );
    theme::FONT_FILES
        .into_iter()
        .fold(app, |app, bytes| app.font(bytes))
        .title(|_: &App, _| strings::APP_NAME.to_owned())
        .theme(|app: &App, id| {
            if app.is_main(id) {
                theme::app_theme()
            } else {
                theme::overlay_theme()
            }
        })
        .style(|_: &App, theme: &iced::Theme| iced::theme::Style {
            background_color: theme.palette().background,
            text_color: theme.palette().text,
        })
        .subscription(App::subscription)
        .default_font(theme::FONT)
        .antialiasing(true)
        .run()
}

/// The main window as it opens: hidden when the app starts minimized to the tray.
fn main_window_settings(hidden: bool) -> window::Settings {
    let icon = crate::icon_art::render(64, false)
        .map_err(|err| tracing::warn!(error = %err, "window icon picture is broken"))
        .ok()
        .and_then(|rgba| {
            window::icon::from_rgba(rgba, 64, 64)
                .map_err(|err| tracing::warn!(error = %err, "window icon not accepted"))
                .ok()
        });
    window::Settings {
        size: Size::new(1440.0, 920.0),
        visible: !hidden,
        icon,
        // Closing goes through `Message::Close`: to the tray or a clean exit.
        exit_on_close_request: false,
        min_size: Some(Size::new(1040.0, 680.0)),
        decorations: false,
        platform_specific: window::settings::PlatformSpecific {
            undecorated_shadow: true,
            corner_preference: window::settings::platform::CornerPreference::Round,
            ..Default::default()
        },
        ..window::Settings::default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Page {
    Library,
    Settings,
}

/// What fills the window: one of the pages, a screenshot or the clip player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scene {
    Library,
    Settings,
    Viewer,
    Player,
}

/// The player covers everything; a screenshot opens only over the library page.
pub fn scene_for(player_open: bool, viewer_open: bool, page: Page) -> Scene {
    match (player_open, viewer_open, page) {
        (true, _, _) => Scene::Player,
        (false, true, Page::Library) => Scene::Viewer,
        (false, _, Page::Library) => Scene::Library,
        (false, _, Page::Settings) => Scene::Settings,
    }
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
            Self::Newest => strings::sort_new(),
            Self::Oldest => strings::sort_old(),
            Self::Size => strings::sort_size(),
            Self::Duration => strings::sort_duration(),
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
    OverlayRec,
    OverlayToasts,
    Background,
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
            Self::OverlayRec => &mut s.general.overlay_rec,
            Self::OverlayToasts => &mut s.general.overlay_toasts,
            Self::Background => &mut s.general.background,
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
            Self::OverlayRec => s.general.overlay_rec,
            Self::OverlayToasts => s.general.overlay_toasts,
            Self::Background => s.general.background,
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

    /// The folder this setting has out of the box, taken from `defaults`.
    pub fn default_in(self, defaults: &StorageSettings) -> &std::path::Path {
        match self {
            Self::Clips => &defaults.clips_dir,
            Self::Screenshots => &defaults.screenshots_dir,
            Self::Discord => &defaults.discord_dir,
            Self::Buffer => &defaults.buffer_dir,
        }
    }
}

/// Whether two folder paths point to the same place, ignoring case, slashes and a
/// trailing separator (config files may spell paths either way).
pub fn same_folder(a: &std::path::Path, b: &std::path::Path) -> bool {
    let key = |p: &std::path::Path| {
        shell_path(p)
            .to_string_lossy()
            .trim_end_matches('\\')
            .to_lowercase()
    };
    key(a) == key(b)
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
    /// The player's modal window.
    Modal,
    /// A card fading in (new) or out (deleted).
    Appear(ItemId),
    /// The list of a select box.
    Menu(MenuId),
    /// The "move to the recycle bin?" question on a card.
    Confirm(ItemId),
    /// The cleanup window.
    Cleanup,
}

#[derive(Debug, Clone)]
pub enum Message {
    UpdateApp(updates::Event),
    /// Something that happened in one window: the main window handles it as before,
    /// overlay windows have their own handling (an Esc there never closes the player).
    InWindow(window::Id, Box<Message>),
    /// The overlay panel and HUD.
    Overlay(overlay::Msg),
    /// A screenshot asked for from the overlay panel.
    Screenshot,
    /// "What to record" picked in the overlay panel.
    SetTarget(targets::Target),
    WindowResized(Size),
    Frame(Instant),
    DragWindow,
    ResizeWindow(Direction),
    Minimize,
    ToggleMaximize,
    Close,

    Navigate(Page),
    /// Opens a select box, or closes it when it is the open one.
    ToggleMenu(MenuId),
    CloseMenu,
    /// A line picked in a select box: the list closes, then the message runs.
    MenuPick(Box<Message>),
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
    /// The clip grid scrolled to this offset from the top.
    GridScrolled(f32),
    ToggleFavorite(ItemId),
    AskDelete(ItemId),
    CancelDelete,
    ConfirmDelete(ItemId),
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
    CaptureMethod(CaptureMethod),
    Quality(Quality),
    Container(Container),
    LimitGb(u32),
    ShotFormat(ImageFormat),
    PickFolder(Folder),
    FolderPicked(Folder, Option<PathBuf>),
    FolderChecked(Folder, PathBuf, Result<(), String>),
    PickBackground,
    BackgroundPicked(Option<PathBuf>),
    /// A picked file decoded (or not); only then it becomes the setting.
    BackgroundChecked(PathBuf, Result<backdrop::Backdrop, String>),
    ResetBackground,
    BackgroundOpacity(u8),
    Language(Language),
    /// The picture the settings ask for, decoded.
    BackgroundLoaded(Option<PathBuf>, Result<backdrop::Backdrop, String>),
    BufferDisk(Option<platform::DiskInfo>),
    Devices(audio::Devices),
    MicDevice(devices::Choice),
    OutputDevice(devices::Choice),
    Encoders(Option<media::EncoderSupport>),
    ListenHotkey(Hotkey),
    Key(keyboard::Event),
    SwapHotkeys(Hotkey, Hotkey),
    ResetHotkeys,
    OpenCleanup,
    CleanupToggle(ItemId),
    CleanupConfirm,
    CleanupCancel,
    ToastAction,
    FlushSettings,
    SettingsSaved(Result<(), String>),
    RecorderReady(recorder::Bridge),
    Engine(replay::EngineEvent),
    EngineStopped,
    /// A tick while a failed engine waits to be started again.
    EngineRetry,
    HotkeyPressed(i32),
    HotkeysRegistered(Vec<(i32, bool)>),
    ScreenshotDone(Result<PathBuf, String>),
    RefreshTargets,
    Targets(Vec<capture::MonitorInfo>, Vec<capture::WindowInfo>),
    Monitor(targets::MonitorChoice),
    PickWindow(kuroclip_core::settings::WindowChoice),
    MicLevels,
    Playback(playback::Msg),
    /// Hover preview: start it after a short wait, then show its new pictures.
    PreviewTick,
    ListenSelf,
    OpenSourcePage,
    OpenLicenses,
    OpenLogs,
    /// Focus and close requests of the main window.
    WindowEvent(window::Event),
    Tray(TrayEvent),
    /// Recordings a crash left unfinished, now under their real names.
    RecordingsRecovered(Vec<PathBuf>),
    /// For controls that have nothing to change yet.
    Ignore,
}

/// A regular recording as the UI sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordingState {
    /// When the button was pressed: the timer counts from here.
    since: Instant,
    /// The file, once the engine has opened it.
    path: Option<PathBuf>,
}

pub struct App {
    updates: updates::State,
    paths: AppPaths,
    settings: Settings,
    dirty: bool,
    saving: bool,
    window: Option<window::Id>,
    /// Logical width of the window; the library header adapts to it.
    window_width: f32,
    window_height: f32,
    /// Screen changes dip through the background.
    scene: Transition<Scene>,
    /// The screenshot still drawn while the viewer fades out.
    last_viewer: Option<ItemId>,
    /// The closed player (file already released) drawn while it fades out.
    leaving_player: Option<playback::Screen>,
    /// Settings tab content changes dip through the background.
    tab_fx: Transition<Tab>,
    /// The grid dips through the background when its filter, sort or tag changes.
    grid_fx: Transition<library::GridKey>,
    /// Cards deleted from the grid, drawn while they fade out.
    leaving: library::Leaving,
    /// The first library snapshot arrived; later new items fade in.
    items_loaded: bool,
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
    /// How far the clip grid is scrolled; only the rows in sight are built.
    grid_scroll: f32,
    /// The regular recording in progress, as the UI sees it.
    recording: Option<RecordingState>,
    /// The recording ended by a failure: its end is reported as such.
    recording_broke: bool,

    glow_from: [Color; 2],
    glow_to: [Color; 2],
    glow: Animation<bool>,
    ambient: Cache,
    /// The decoded background picture; `None` while it loads or when it is off.
    backdrop: Option<backdrop::Backdrop>,

    custom_length: bool,
    custom_minutes: String,
    listening: Option<Hotkey>,
    /// Problems shown under hotkey rows: a refused new combo or a broken current one.
    key_issues: HashMap<Hotkey, keys::Issue>,
    /// Connected audio devices; `None` until the watcher reports.
    devices: Option<audio::Devices>,
    /// Encoders that work here; `None` while the probe runs.
    encoders: Option<media::EncoderSupport>,
    codec_tip: String,
    buffer_disk: Option<platform::DiskInfo>,
    /// Stays set while the window fades out; `cleanup_open` says whether it is wanted.
    cleanup: Option<cleanup::Cleanup>,
    cleanup_open: bool,
    /// Out-of-the-box folders; read once, the view compares against them every frame.
    default_storage: StorageSettings,
    batch: Option<cleanup::Batch>,
    /// The "over the limit" toast shows once per launch.
    limit_warned: bool,

    /// Card that shows "move to the recycle bin?".
    confirm: Option<ItemId>,
    /// The card whose question was last animated in; `sync_motion` follows `confirm`.
    confirm_shown: Option<ItemId>,
    open_menu: Option<MenuId>,
    /// The list last animated in; `sync_motion` follows `open_menu`.
    menu_shown: Option<MenuId>,
    toast: Option<toast::Toast>,
    toast_on: bool,
    drawer: Option<drawer::Draft>,
    drawer_open: bool,
    /// Screenshot shown full size instead of the grid.
    viewer: Option<ItemId>,

    recorder: recorder::Recorder,
    overlay: overlay::Overlay,
    /// Monitors and windows for the "what to record" lists; filled on the Recording tab.
    monitors: Vec<capture::MonitorInfo>,
    windows: Vec<targets::WindowRow>,
    /// The microphone check runs while the Sound tab is open.
    mic_test: Option<(MicTestKey, audio::MicTest)>,
    mic_levels: audio::Levels,
    listen_self: bool,

    /// The open clip player, over the whole window.
    playback: Option<playback::Screen>,
    /// The card preview playing under the mouse, and since when the mouse is there.
    preview: Option<Preview>,
    hover_since: Option<Instant>,

    launch: Launch,
    /// The window is hidden in the tray.
    hidden: bool,
    /// The window has keyboard focus; otherwise "saved" messages also go to Windows notifications.
    focused: bool,
}

impl App {
    fn boot(
        paths: AppPaths,
        settings: Settings,
        start: StartView,
        launch: Launch,
    ) -> (Self, Task<Message>) {
        anim::set_reduced_motion(!platform::animations_enabled());
        strings::set_language(strings::resolve(
            settings.general.language,
            platform::windows_is_russian(),
        ));
        let glow = [theme::MUTED, theme::SOFT];
        let seconds = settings.capture.buffer_seconds;
        let custom_length = !kuroclip_core::settings::BUFFER_PRESETS.contains(&seconds);
        let mut app = Self {
            updates: updates::State::default(),
            paths,
            dirty: false,
            saving: false,
            window: None,
            window_width: 1440.0,
            window_height: 900.0,
            scene: Transition::new(
                scene_for(false, false, start.page),
                anim::ms(140),
                anim::ms(260),
            ),
            last_viewer: None,
            leaving_player: None,
            tab_fx: Transition::new(start.tab, anim::ms(100), anim::ms(200)),
            grid_fx: Transition::new(
                library::GridKey {
                    filter: Filter::All,
                    sort: SortOrder::Newest,
                    tag: None,
                },
                anim::ms(100),
                anim::ms(200),
            ),
            leaving: library::Leaving::default(),
            items_loaded: false,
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
            grid_scroll: 0.0,
            recording: None,
            recording_broke: false,
            glow_from: glow,
            glow_to: glow,
            glow: anim::transition(true),
            ambient: Cache::new(),
            backdrop: None,
            custom_length,
            custom_minutes: (seconds / 60).max(1).to_string(),
            listening: None,
            key_issues: HashMap::new(),
            devices: None,
            encoders: None,
            codec_tip: strings::codec_tip_default().to_owned(),
            buffer_disk: None,
            cleanup: None,
            cleanup_open: false,
            default_storage: StorageSettings::default(),
            batch: None,
            limit_warned: false,
            confirm: None,
            confirm_shown: None,
            open_menu: None,
            menu_shown: None,
            toast: None,
            toast_on: false,
            drawer: None,
            drawer_open: false,
            viewer: None,
            recorder: recorder::Recorder::default(),
            overlay: overlay::Overlay::default(),
            monitors: Vec::new(),
            windows: Vec::new(),
            mic_test: None,
            mic_levels: audio::Levels::default(),
            listen_self: false,
            playback: None,
            preview: None,
            hover_since: None,
            hidden: start.hidden,
            focused: !start.hidden,
            launch,
            settings,
        };
        let (main, opened) = window::open(main_window_settings(start.hidden));
        app.window = Some(main);
        let buffer_disk = app.refresh_buffer_disk();
        let open = match start.open {
            // Not in the library yet as far as the UI knows: no item id.
            Some(path) => app.open_player_at(-1, path),
            None => Task::none(),
        };
        // Before any recording starts: files a crash left as `.rec` get their names back.
        let clips_dir = app.settings.storage.clips_dir.clone();
        let recover = Task::perform(
            background(move || replay::recover_recordings(&clips_dir)),
            |found| Message::RecordingsRecovered(found.unwrap_or_default()),
        );
        let boot = Task::batch([
            updates::check(),
            opened.then(window::size).map(Message::WindowResized),
            Task::perform(background(media::probe_encoders), Message::Encoders),
            buffer_disk,
            recover,
            app.sync_autostart(),
            app.load_backdrop(),
            open,
        ]);
        (app, boot)
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        // Frames and timers change no settings: the engine and hotkeys stay as they are.
        let quiet = matches!(
            message,
            Message::Frame(_)
                | Message::Tick(_)
                | Message::MicLevels
                | Message::Hover(_)
                | Message::GridScrolled(_)
                | Message::PreviewTick
                | Message::Playback(playback::Msg::Tick)
                | Message::Overlay(overlay::Msg::Level | overlay::Msg::SizeTick)
        );
        let task = self.handle(message);
        self.sync_motion();
        self.sync_tray();
        let overlay = self.sync_overlay(Instant::now());
        if quiet {
            return Task::batch([task, overlay]);
        }
        Task::batch([task, overlay, self.sync_capture()])
    }

    /// The tray icon and tooltip follow the recording (cheap: the tray skips equal states).
    fn sync_tray(&self) {
        let Some(tray) = self.recorder.tray() else {
            return;
        };
        let tooltip = self.recording.as_ref().map(|state| {
            strings::tray_recording(self.now.saturating_duration_since(state.since).as_secs())
        });
        tray.set_state(self.recording.is_some(), tooltip);
    }

    /// Keeps the Windows autostart entry in line with the setting, off the UI thread.
    fn sync_autostart(&self) -> Task<Message> {
        if !self.launch.manage_autostart {
            return Task::none();
        }
        let wanted = self.settings.general.autostart;
        Task::perform(
            background(move || {
                let command = if wanted {
                    match std::env::current_exe() {
                        Ok(exe) => Some(platform::autostart_line(&exe, MINIMIZED_ARG)),
                        Err(err) => {
                            tracing::warn!(error = %err, "cannot find the program file");
                            return;
                        }
                    }
                } else {
                    None
                };
                drop_legacy_autostart();
                match platform::autostart_command(strings::APP_NAME) {
                    Ok(current) if current == command => {}
                    Ok(_) | Err(_) => {
                        match platform::set_autostart(strings::APP_NAME, command.as_deref()) {
                            Ok(()) => tracing::info!(on = wanted, "autostart updated"),
                            Err(err) => tracing::warn!(error = %err, "autostart not updated"),
                        }
                    }
                }
            }),
            |_| Message::Ignore,
        )
    }

    /// Hides the window to the tray, or quits when that is off or there is no tray.
    fn close_window(&mut self, now: Instant) -> Task<Message> {
        if !self.settings.general.close_to_tray || self.recorder.tray().is_none() {
            return self.quit();
        }
        self.flush_settings_now();
        if let Some(screen) = &self.playback {
            screen.pause();
        }
        self.preview = None;
        self.hover_since = None;
        self.set_hover(None, now);
        if !self.hidden {
            tracing::info!("window hidden to the tray");
            self.hidden = true;
            self.focused = false;
            if let Some(tray) = self.recorder.tray()
                && !self.settings.general.tray_hint_shown
            {
                tray.notify(strings::APP_NAME, strings::tray_hidden());
                self.change(|s| s.general.tray_hint_shown = true);
                self.flush_settings_now();
            }
        }
        self.with_window(|id| window::set_mode(id, window::Mode::Hidden))
    }

    /// Brings the window back from the tray (or from the taskbar) and gives it focus.
    fn show_window(&mut self) -> Task<Message> {
        self.hidden = false;
        self.with_window(|id| {
            Task::batch([
                window::set_mode(id, window::Mode::Windowed),
                window::minimize(id, false),
                window::gain_focus(id),
            ])
        })
    }

    /// Saves the settings, closes a recording properly and exits.
    fn quit(&mut self) -> Task<Message> {
        self.flush_settings_now();
        if self.recording.is_some() {
            tracing::info!("quitting while recording: the recording is saved first");
        }
        self.recording = None;
        self.recorder.shutdown();
        tracing::info!("window closed");
        iced::exit()
    }

    fn flush_settings_now(&mut self) {
        if !self.dirty {
            return;
        }
        match self.settings.save(&self.paths.settings_file()) {
            Ok(()) => self.dirty = false,
            Err(err) => tracing::error!(error = %err, "could not save settings"),
        }
    }

    fn handle(&mut self, message: Message) -> Task<Message> {
        let now = Instant::now();
        self.now = now;
        match message {
            Message::UpdateApp(event) => return self.update_app(event),
            Message::InWindow(id, inner) => {
                if self.is_main(id) {
                    if matches!(*inner, Message::Overlay(overlay::Msg::Escape)) {
                        return Task::none();
                    }
                    return self.handle(*inner);
                }
                return self.overlay_window_event(id, *inner);
            }
            Message::Overlay(msg) => return self.overlay_update(msg, now),
            Message::Screenshot => return self.screenshot(),
            Message::SetTarget(target) => {
                if self.recording.is_none() {
                    self.change(|s| targets::apply(s, target));
                }
            }
            Message::WindowResized(size) => {
                self.window_width = size.width;
                self.window_height = size.height;
            }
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
            Message::Close => return self.close_window(now),
            Message::OpenSourcePage => {
                return Task::perform(open_url(strings::SOURCE_URL.to_owned()), |_| {
                    Message::Ignore
                });
            }
            Message::OpenLicenses => {
                // The installer puts them next to the program; a build from source has none.
                let dir = std::env::current_exe()
                    .ok()
                    .and_then(|exe| exe.parent().map(|p| p.join("licenses")))
                    .filter(|dir| dir.is_dir());
                return match dir {
                    Some(dir) => Task::perform(open_folder(dir), |_| Message::Ignore),
                    None => Task::perform(
                        open_url(format!("{}/blob/main/LICENSE", strings::SOURCE_URL)),
                        |_| Message::Ignore,
                    ),
                };
            }
            Message::OpenLogs => {
                return Task::perform(open_folder(self.paths.logs_dir()), |_| Message::Ignore);
            }
            Message::WindowEvent(event) => match event {
                window::Event::CloseRequested => return self.close_window(now),
                window::Event::Focused => self.focused = true,
                window::Event::Unfocused => self.focused = false,
                _ => {}
            },
            Message::Tray(event) => match event {
                TrayEvent::Open => return self.show_window(),
                TrayEvent::SaveClip => self.save_clip(now),
                TrayEvent::ToggleRecording => self.toggle_recording(now),
                TrayEvent::Screenshot => return self.screenshot(),
                TrayEvent::Quit => return self.quit(),
            },

            Message::ToggleMenu(id) => {
                self.open_menu = (self.open_menu != Some(id)).then_some(id);
            }
            Message::CloseMenu => self.open_menu = None,
            Message::MenuPick(inner) => {
                self.open_menu = None;
                return self.handle(*inner);
            }
            Message::Navigate(page) => {
                self.open_menu = None;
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

            Message::Search(query) => {
                let before = library::visible_ids(self);
                self.search = query;
                for id in library::newly_visible(&before, &library::visible_ids(self)) {
                    self.anims
                        .play(AnimKey::Appear(id), true, now, anim::ms(300));
                }
            }
            Message::ToggleRecording => self.toggle_recording(now),
            Message::SaveClip => self.save_clip(now),
            Message::Filter(filter) => {
                self.anims.set(AnimKey::Filter(self.filter), false, now);
                self.anims.set(AnimKey::Filter(filter), true, now);
                self.filter = filter;
            }
            Message::Sort(sort) => self.sort = sort,
            Message::GridScrolled(offset) => self.grid_scroll = offset,
            Message::Hover(id) => {
                // A card on its way to the recycle bin no longer reacts.
                let leaving = id.is_some_and(|id| self.leaving.contains(id));
                if !leaving {
                    self.set_hover(id, now);
                }
            }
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
                self.preview = None;
                if self.playback.is_none() && *self.scene.shown() == Scene::Library {
                    // From the grid: the card fades out while the file goes to the bin.
                    let fade = anim::ms(200);
                    self.anims.set_timed(AnimKey::Appear(id), false, now, fade);
                    self.leaving.start(id, now + fade);
                }
                // The player holds the file open; it closes before the file moves to the bin.
                let close = if self.playback.as_ref().is_some_and(|p| p.id == id) {
                    self.close_player()
                } else {
                    Task::none()
                };
                self.send(Command::Trash(id));
                self.set_hover(None, now);
                return close;
            }
            Message::ToastAction => {
                match self.toast.as_ref().and_then(|t| t.action.clone()) {
                    Some(toast::Action::Undo(ids)) => {
                        for id in ids {
                            self.send(Command::Restore(id));
                        }
                    }
                    Some(toast::Action::Cleanup) => self.open_cleanup(now),
                    None => {}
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
            Message::OpenItem(id) if self.leaving.contains(id) => {}
            Message::OpenItem(id) => match feed::find(&self.items, id) {
                Some(item) if item.kind == ::library::Kind::Screenshot => {
                    self.viewer = Some(id);
                    self.confirm = None;
                    self.set_hover(None, now);
                }
                Some(item) => {
                    let item = item.clone();
                    self.confirm = None;
                    self.set_hover(None, now);
                    return self.open_player(&item);
                }
                None => {}
            },
            Message::Playback(msg) => return self.playback_update(msg),
            Message::PreviewTick => self.preview_tick(now),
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
                    Ok(()) => strings::copied(),
                    Err(err) => {
                        tracing::warn!(error = %err, "cannot copy file to the clipboard");
                        strings::copy_failed()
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
                        self.show_toast(strings::restore_failed().to_owned(), None, now);
                    }
                    ::library::Event::TrashFailed(id, _) => {
                        if self.leaving.failed(*id) {
                            self.anims
                                .play(AnimKey::Appear(*id), true, now, anim::ms(300));
                        }
                        let ours = self.batch.as_mut().is_some_and(|b| b.failed(*id));
                        if ours {
                            self.finish_batch(now);
                        } else {
                            self.show_toast(strings::trash_failed().to_owned(), None, now);
                        }
                    }
                    _ => {}
                }
                if let ::library::Event::Upserted(item) = &event
                    && self.items_loaded
                    && feed::find(&self.items, item.id).is_none()
                {
                    self.anims
                        .play(AnimKey::Appear(item.id), true, now, anim::ms(300));
                }
                if matches!(event, ::library::Event::Snapshot(_)) {
                    self.items_loaded = true;
                }
                // A card still fading out stays in the list; `sync_motion` removes it later.
                let trashed = match &event {
                    ::library::Event::Trashed(item) if self.leaving.trashed(item.id, now) => {
                        Some(item.clone())
                    }
                    _ => feed::apply(&mut self.items, &event),
                };
                if matches!(event, ::library::Event::Snapshot(_)) {
                    self.warn_about_limit(now);
                }
                if let Some(item) = trashed {
                    if self.batch.as_mut().is_some_and(|b| b.trashed(&item)) {
                        self.finish_batch(now);
                    } else {
                        let undo = Some(toast::Action::Undo(vec![item.id]));
                        self.show_toast(strings::trashed(&item.title), undo, now);
                    }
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
                self.open_menu = None;
                self.anims.set(AnimKey::Tab(self.tab), false, now);
                self.anims.set(AnimKey::Tab(tab), true, now);
                self.tab = tab;
                self.listening = None;
                match tab {
                    Tab::Keys => {
                        self.key_issues =
                            keys::audit(&self.settings.hotkeys, |c| self.taken_by_others(c));
                    }
                    // Free space changes while the app runs.
                    Tab::Recording => {
                        return Task::batch([self.refresh_buffer_disk(), refresh_targets()]);
                    }
                    Tab::Storage => return self.refresh_buffer_disk(),
                    Tab::Sound | Tab::General => {}
                }
            }
            Message::Toggle(toggle) => {
                let field = toggle.field(&mut self.settings);
                *field = !*field;
                let on = *field;
                self.anims.set(AnimKey::Switch(toggle), on, now);
                self.dirty = true;
                if toggle == Toggle::Autostart {
                    return self.sync_autostart();
                }
                if toggle == Toggle::Background {
                    return self.load_backdrop();
                }
                if toggle == Toggle::PreviewSound
                    && let Some(preview) = &self.preview
                {
                    let gain = if on { 1.0 } else { 0.0 };
                    preview.player.set_gains(gain, gain);
                }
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
            Message::CaptureMethod(v) => self.change(|s| s.capture.method = v),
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
                let probe = path.clone();
                return Task::perform(
                    background(move || {
                        kuroclip_core::paths::check_writable(&probe).map_err(|e| e.to_string())
                    }),
                    move |result| {
                        let result = result.unwrap_or_else(|| Err("check did not run".into()));
                        Message::FolderChecked(folder, path.clone(), result)
                    },
                );
            }
            Message::FolderPicked(_, None) | Message::Ignore => {}
            Message::PickBackground => {
                let current = self.settings.general.background_image.clone();
                return Task::perform(pick_image(current), Message::BackgroundPicked);
            }
            Message::BackgroundPicked(Some(path)) => {
                let probe = path.clone();
                return Task::perform(
                    background(move || backdrop::load(Some(&probe))),
                    move |result| {
                        let result = result.unwrap_or_else(|| Err("load did not run".into()));
                        Message::BackgroundChecked(path.clone(), result)
                    },
                );
            }
            Message::BackgroundPicked(None) => {}
            Message::BackgroundChecked(path, Ok(picture)) => {
                self.settings.general.background_image = Some(path);
                self.dirty = true;
                self.set_backdrop(Some(picture));
            }
            Message::BackgroundChecked(path, Err(err)) => {
                tracing::warn!(path = %path.display(), error = %err, "cannot open the picked background");
                self.show_toast(strings::background_failed().to_owned(), None, now);
            }
            Message::BackgroundOpacity(percent) => {
                self.settings.general.background_opacity = percent;
                self.dirty = true;
                self.ambient.clear();
            }
            Message::Language(language) => {
                self.change(|s| s.general.language = language);
                self.apply_language();
            }
            Message::ResetBackground => {
                self.settings.general.background_image = None;
                self.dirty = true;
                return self.load_backdrop();
            }
            Message::BackgroundLoaded(wanted, Ok(picture)) => {
                // A toggle or another pick may have changed the setting while it loaded.
                let general = &self.settings.general;
                if general.background && wanted == general.background_image {
                    self.set_backdrop(Some(picture));
                }
            }
            Message::BackgroundLoaded(_, Err(err)) => {
                tracing::error!(error = %err, "cannot load the background picture");
            }
            Message::FolderChecked(folder, path, Ok(())) => {
                self.change(|s| *folder.field(s) = path);
                self.send(Command::SetRoots(feed::roots(&self.settings)));
                if folder == Folder::Buffer {
                    self.buffer_disk = None;
                    return self.refresh_buffer_disk();
                }
            }
            Message::FolderChecked(_, path, Err(err)) => {
                tracing::warn!(error = %err, path = %path.display(), "folder is not writable");
                self.show_toast(strings::folder_not_writable().to_owned(), None, now);
            }
            Message::BufferDisk(info) => self.buffer_disk = info,
            Message::Devices(list) => self.devices = Some(list),
            Message::MicDevice(choice) => self.change(|s| s.audio.mic_device = choice.id),
            Message::OutputDevice(choice) => self.change(|s| s.audio.system_device = choice.id),
            Message::Encoders(support) => {
                let support = support.unwrap_or_default();
                self.codec_tip = settings::codec_tip(&support);
                self.encoders = Some(support);
            }
            Message::SwapHotkeys(target, other) => {
                self.change(|s| s.hotkeys.swap(target, other));
                self.key_issues = keys::audit(&self.settings.hotkeys, |c| self.taken_by_others(c));
            }
            Message::OpenCleanup => self.open_cleanup(now),

            Message::RecorderReady(bridge) => self.recorder.connect(bridge),
            Message::EngineStopped => self.recorder.stopped(),
            // Nothing to do here: `sync_capture` after this message starts the engine.
            Message::EngineRetry => {}
            Message::Engine(event) => return self.engine_event(event, now),
            Message::HotkeyPressed(id) => match recorder::hotkey_of(id) {
                Some(Hotkey::SaveClip) => self.save_clip(now),
                Some(Hotkey::Screenshot) => return self.screenshot(),
                Some(Hotkey::Record) => self.toggle_recording(now),
                Some(Hotkey::Overlay) => return self.overlay_update(overlay::Msg::Toggle, now),
                None => {}
            },
            Message::HotkeysRegistered(results) => {
                for id in self.recorder.registered(&results) {
                    let Some(key) = recorder::hotkey_of(id) else {
                        continue;
                    };
                    tracing::warn!(?key, "another program holds this hotkey");
                    let combo = self.settings.hotkeys.get(key).to_owned();
                    self.key_issues.insert(key, keys::Issue::Taken(combo));
                }
            }
            Message::ScreenshotDone(result) => match result {
                Ok(path) => {
                    self.overlay_notice(overlay::SavedKind::Screenshot, &path, now);
                    self.saved(strings::screenshot_saved(), &path, now);
                }
                Err(err) => {
                    tracing::warn!(error = %err, "screenshot failed");
                    self.show_toast(strings::screenshot_failed().to_owned(), None, now);
                }
            },
            Message::RefreshTargets => return refresh_targets(),
            Message::Targets(monitors, windows) => {
                self.monitors = monitors;
                self.windows = targets::rows(windows);
            }
            Message::Monitor(choice) => self.change(|s| s.capture.monitor = choice.id),
            Message::PickWindow(choice) => self.change(|s| s.capture.window = choice),
            Message::MicLevels => {
                if let Some((_, test)) = &self.mic_test {
                    self.mic_levels = test.levels();
                }
            }
            Message::ListenSelf => self.listen_self = !self.listen_self,
            Message::RecordingsRecovered(found) => {
                if !found.is_empty() {
                    let text = strings::recordings_recovered(found.len());
                    self.show_toast(text, None, now);
                }
            }
            Message::CleanupToggle(id) => {
                if self.cleanup_open
                    && let Some(c) = &mut self.cleanup
                {
                    c.toggle(id);
                }
            }
            Message::CleanupCancel => {
                tracing::debug!("cleanup window closed");
                self.close_cleanup(now);
            }
            Message::CleanupConfirm => {
                let chosen = self
                    .cleanup
                    .as_ref()
                    .filter(|_| self.cleanup_open)
                    .map(|c| c.chosen(&self.items).iter().map(|i| i.id).collect());
                if let Some(ids) = chosen {
                    let ids: Vec<ItemId> = ids;
                    self.close_cleanup(now);
                    for &id in &ids {
                        self.send(Command::Trash(id));
                    }
                    self.batch = Some(cleanup::Batch::new(ids));
                    self.set_hover(None, now);
                }
            }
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
                if self.updates.open {
                    return self.update_app(updates::Event::Dismiss);
                }
                if self.open_menu.is_some() {
                    self.open_menu = None;
                } else if self.cleanup_open {
                    self.close_cleanup(now);
                } else if self.drawer_open {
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
                self.key_issues = keys::audit(&self.settings.hotkeys, |c| self.taken_by_others(c));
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

    fn view(&self, id: window::Id) -> Element<'_, Message> {
        if self.is_main(id) {
            self.main_view()
        } else {
            self.overlay_view(id)
        }
    }

    fn main_view(&self) -> Element<'_, Message> {
        let colors = self.glow_colors();
        let window = self.window_size();
        let shown = *self.scene.shown();
        let veil = self.scene.veil(self.now);
        // The player has no sidebar: changes to or from it veil the whole window.
        let whole = shown == Scene::Player
            || *self.scene.target() == Scene::Player
            || self.scene.from() == Some(&Scene::Player);
        let player = self.playback.as_ref().or(self.leaving_player.as_ref());
        let body: Element<'_, Message> = match (shown, player) {
            (Scene::Player, Some(screen)) => {
                let rise = Vector::new(0.0, 8.0 * self.scene.rise(self.now));
                shift::shift(playback::view(self, screen), rise)
            }
            _ => {
                let page = if shown == Scene::Settings {
                    settings::view(self)
                } else {
                    library::view(self)
                };
                let page: Element<'_, Message> = if veil > 0.001 && !whole {
                    // Window buttons stay put: the veil starts under them.
                    let cover = container(veil::view(colors, window, self.backdrop(), veil))
                        .padding(Padding {
                            top: library::WINDOW_BAR_HEIGHT,
                            ..Padding::ZERO
                        });
                    stack![page, cover].into()
                } else {
                    page
                };
                row![sidebar::view(self), page]
                    .spacing(16)
                    .height(Length::Fill)
                    .into()
            }
        };
        let body: Element<'_, Message> = if veil > 0.001 && whole {
            stack![body, veil::view(colors, window, self.backdrop(), veil)].into()
        } else {
            body
        };
        let framed = resize_frame(container(body).padding(10).into());
        let background = canvas::Canvas::new(ambient::Ambient {
            cache: &self.ambient,
            colors,
            backdrop: self.backdrop(),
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
        let cleanup_t = self.anims.t(AnimKey::Cleanup, self.cleanup_open, self.now);
        if let Some(c) = &self.cleanup
            && cleanup_t > 0.01
        {
            layers = layers.push(cleanup::view(self, c, cleanup_t));
        }
        if let Some(screen) = &self.playback
            && let Some(which) = screen.modal
        {
            let t = self.anims.t(AnimKey::Modal, screen.modal_open, self.now);
            if t > 0.01 {
                layers = layers.push(playback::modal(screen, which, t));
            }
        }
        let toast_t = self.anims.t(AnimKey::Toast, self.toast_on, self.now);
        if let Some(toast) = &self.toast
            && toast_t > 0.01
        {
            layers = layers.push(toast::view(toast, toast_t));
        }
        if let Some(panel) = self.updates.panel(self.recording.is_some(), self.now) {
            layers = layers.push(panel);
        }
        smooth_scroll::wrap(layers.into())
    }

    fn subscription(&self) -> Subscription<Message> {
        let mut subs = Vec::new();
        if (!self.hidden
            && self.updates.animating()
            && self.playback.is_none()
            && self.viewer.is_none())
            || self.anims.is_animating(self.now)
            || self.glow.is_animating(self.now)
            || self.scene.is_animating()
            || self.tab_fx.is_animating()
            || self.grid_fx.is_animating()
            || !self.leaving.is_empty()
            || self.overlay_animating()
        {
            subs.push(window::frames().map(Message::Frame));
        }
        if self.overlay.is_open() {
            subs.push(
                time::every(Duration::from_millis(100))
                    .map(|_| Message::Overlay(overlay::Msg::Level)),
            );
            if self.recording.is_some() {
                subs.push(
                    time::every(Duration::from_secs(1))
                        .map(|_| Message::Overlay(overlay::Msg::SizeTick)),
                );
            }
        }
        if self.dirty {
            subs.push(time::every(Duration::from_millis(400)).map(|_| Message::FlushSettings));
        }
        if let Some(screen) = &self.playback {
            subs.push(iced::event::listen_with(playback_key));
            let tick = if screen.is_animating() {
                window::frames().map(|_| Message::Playback(playback::Msg::Tick))
            } else {
                time::every(Duration::from_millis(120))
                    .map(|_| Message::Playback(playback::Msg::Tick))
            };
            subs.push(tick);
        } else if self.listening.is_some() {
            subs.push(keyboard::listen().map(Message::Key));
        } else if self.updates.open
            || self.drawer_open
            || self.confirm.is_some()
            || self.viewer.is_some()
            || self.cleanup_open
            || self.open_menu.is_some()
        {
            subs.push(iced::event::listen_with(escape_key));
        }
        if self.overlay.is_open() {
            subs.push(iced::event::listen_with(panel_escape));
        }
        subs.push(Subscription::run(device_stream));
        subs.push(Subscription::run_with(
            self.launch.instance_key.clone(),
            recorder::bridge,
        ));
        subs.push(iced::event::listen_with(window_event));
        if self.preview.is_some() {
            subs.push(window::frames().map(|_| Message::PreviewTick));
        } else if self.hover_since.is_some() {
            subs.push(time::every(Duration::from_millis(100)).map(|_| Message::PreviewTick));
        }
        if self.mic_test.is_some() {
            subs.push(time::every(Duration::from_millis(50)).map(|_| Message::MicLevels));
        }
        if self.recorder.retry_pending() {
            subs.push(time::every(Duration::from_secs(1)).map(|_| Message::EngineRetry));
        }
        if self.toast_on || self.recording.is_some() || self.overlay.toast.is_some() {
            // Also moves the recording timer on the record button.
            subs.push(time::every(Duration::from_millis(250)).map(Message::Tick));
        }
        subs.push(
            window::resize_events()
                .map(|(id, size)| Message::InWindow(id, Box::new(Message::WindowResized(size)))),
        );
        subs.push(Subscription::run_with(
            feed::boot(&self.paths, &self.settings),
            feed::stream,
        ));
        Subscription::batch(subs)
    }

    // ---- helpers ----

    /// Whether `id` is the main window (not an overlay window).
    fn is_main(&self, id: window::Id) -> bool {
        self.window == Some(id)
    }

    fn with_window(&self, f: impl FnOnce(window::Id) -> Task<Message>) -> Task<Message> {
        self.window.map_or_else(Task::none, f)
    }

    fn show_toast(&mut self, text: String, action: Option<toast::Action>, now: Instant) {
        self.toast = Some(toast::Toast::new(text, action, now));
        self.toast_on = true;
        self.anims.set(AnimKey::Toast, true, now);
    }

    /// After every change: the engine, the hotkeys and the mic check follow the settings.
    fn sync_capture(&mut self) -> Task<Message> {
        let keys = if self.listening.is_some() {
            // While a new combo is typed, our own hotkeys must not swallow it.
            Vec::new()
        } else {
            Hotkey::ALL
                .into_iter()
                .filter_map(|key| {
                    kuroclip_core::hotkey::Combo::parse(self.settings.hotkeys.get(key))
                        .map(|combo| (recorder::hotkey_id(key), combo))
                })
                .collect()
        };
        self.recorder.set_hotkeys(keys);
        self.sync_mic_test();
        let game_hint = self.overlay.game_hint();
        let wanted = self.encoders.and_then(|support| {
            recorder::engine_config(&self.settings, &support, self.recording.is_some()).map(
                |mut config| {
                    config.game_hint = game_hint;
                    config
                },
            )
        });
        self.recorder.sync(wanted)
    }

    /// The mic check runs on the Sound tab; "listen to yourself" adds playback.
    fn sync_mic_test(&mut self) {
        let audio = &self.settings.audio;
        let wanted = (self.page == Page::Settings && self.tab == Tab::Sound && audio.mic_enabled)
            .then(|| MicTestKey {
                mic: audio.mic_device.clone(),
                output: self.listen_self.then(|| audio.system_device.clone()),
                gain: audio.mic_volume,
            });
        if self.mic_test.as_ref().map(|(key, _)| key) != wanted.as_ref() {
            self.mic_test = wanted.map(|key| {
                let test = audio::MicTest::start(
                    key.mic.clone(),
                    key.output.clone(),
                    recorder::noise_config(&self.settings),
                    f32::from(key.gain) / 100.0,
                );
                (key, test)
            });
            if self.mic_test.is_none() {
                self.mic_levels = audio::Levels::default();
                self.listen_self = false;
            }
        }
        if let Some((_, test)) = &self.mic_test {
            test.set_noise(recorder::noise_config(&self.settings));
        }
    }

    fn save_clip(&mut self, now: Instant) {
        if self.recorder.send(replay::Command::SaveClip) {
            return;
        }
        let text = if self.settings.capture.buffer_enabled {
            strings::buffer_starting()
        } else {
            strings::buffer_off()
        };
        self.show_toast(text.to_owned(), None, now);
    }

    /// From the running engine, or with a one-off capture when the buffer is off.
    fn screenshot(&mut self) -> Task<Message> {
        if self.recorder.send(replay::Command::Screenshot) {
            return Task::none();
        }
        let source = recorder::capture_choice(&self.settings);
        let method = self.settings.capture.method;
        let game_hint = self.overlay.game_hint();
        let storage = &self.settings.storage;
        let (dir, format) = (storage.screenshots_dir.clone(), storage.screenshot_format);
        Task::perform(
            background(move || {
                replay::screenshot_once(
                    &source,
                    method,
                    game_hint,
                    &dir,
                    format,
                    strings::screenshot_prefix(),
                )
                .map_err(|err| err.to_string())
            }),
            |result| {
                Message::ScreenshotDone(
                    result.unwrap_or_else(|| Err("the screenshot thread did not run".into())),
                )
            },
        )
    }

    fn engine_event(&mut self, event: replay::EngineEvent, now: Instant) -> Task<Message> {
        use replay::{EngineEvent, FailureKind};
        match event {
            EngineEvent::Started {
                width,
                height,
                encoder,
                gpu_frames,
            } => tracing::info!(width, height, encoder, gpu_frames, "buffer is recording"),
            EngineEvent::WaitingForWindow => {
                self.show_toast(strings::waiting_window().to_owned(), None, now);
            }
            EngineEvent::DuplicationUnavailable => {
                self.show_toast(strings::dxgi_unavailable().to_owned(), None, now);
            }
            EngineEvent::ClipSaved(path) => {
                self.overlay_notice(overlay::SavedKind::Clip, &path, now);
                self.saved(strings::clip_saved(), &path, now);
            }
            EngineEvent::ScreenshotSaved(path) => {
                self.overlay_notice(overlay::SavedKind::Screenshot, &path, now);
                self.saved(strings::screenshot_saved(), &path, now);
            }
            EngineEvent::RecordingStarted(path) => {
                tracing::info!(path = %path.display(), "recording file opened");
                if let Some(state) = &mut self.recording {
                    state.path = Some(path);
                }
                if self.settings.general.notify_on_save {
                    self.show_toast(strings::recording_started().to_owned(), None, now);
                    self.notify_windows(strings::recording_started());
                }
            }
            EngineEvent::RecordingSaved(saved) => {
                // A late report of an earlier recording leaves a newer one running.
                let current = self.recording.as_ref().is_none_or(|state| {
                    state.path.is_none() || state.path.as_ref() == saved.as_ref()
                });
                if current {
                    self.set_recording(None, now);
                }
                let broke = std::mem::take(&mut self.recording_broke);
                match saved {
                    Some(path) if broke => {
                        tracing::info!(path = %path.display(), "recording cut short");
                        self.send(Command::Rescan);
                        self.show_toast(strings::recording_failed().to_owned(), None, now);
                        self.notify_windows(strings::recording_failed());
                    }
                    Some(path) => {
                        self.overlay_notice(overlay::SavedKind::Recording, &path, now);
                        self.saved(strings::recording_saved(), &path, now);
                    }
                    None if broke => {
                        self.show_toast(strings::recording_not_started().to_owned(), None, now);
                    }
                    None => {}
                }
            }
            EngineEvent::Failed(failure) => {
                tracing::warn!(kind = ?failure.kind, detail = %failure.detail, "engine problem");
                // A dead video thread means a dead buffer: a new engine starts after a pause.
                let restart = if failure.kind == FailureKind::Video {
                    self.recorder.video_failed()
                } else {
                    Task::none()
                };
                if self.recording.is_some()
                    && matches!(failure.kind, FailureKind::Video | FailureKind::Recording)
                {
                    // The recording ends with it: one message when the engine reports that.
                    self.recording_broke = true;
                    return restart;
                }
                let text = match failure.kind {
                    FailureKind::Video => strings::capture_failed(),
                    FailureKind::Audio => strings::audio_failed(),
                    FailureKind::Disk => strings::buffer_disk_failed(),
                    FailureKind::NothingToSave => strings::nothing_to_save(),
                    FailureKind::SaveClip => strings::clip_failed(),
                    FailureKind::Screenshot => strings::screenshot_failed(),
                    FailureKind::Recording => strings::recording_failed(),
                };
                self.show_toast(text.to_owned(), None, now);
                return restart;
            }
        }
        Task::none()
    }

    /// The record button and its hotkey: start or stop a regular recording.
    fn toggle_recording(&mut self, now: Instant) {
        if self.updates.busy() {
            return;
        }
        if self.recording.is_some() {
            tracing::info!("recording stop asked");
            self.set_recording(None, now);
            return;
        }
        let Some(support) = self.encoders else {
            self.show_toast(strings::recording_wait().to_owned(), None, now);
            return;
        };
        if recorder::engine_config(&self.settings, &support, true).is_none() {
            // No encoder for the chosen codec: the codec setting already says so.
            self.show_toast(strings::recording_not_started().to_owned(), None, now);
            return;
        }
        tracing::info!("recording start asked");
        self.recording_broke = false;
        self.set_recording(
            Some(RecordingState {
                since: now,
                path: None,
            }),
            now,
        );
    }

    /// The one place the recording state changes: the button, its glow and the engine follow.
    /// The engine itself starts or stops in `sync_capture`, after every message.
    fn set_recording(&mut self, state: Option<RecordingState>, now: Instant) {
        let on = state.is_some();
        self.recording = state;
        self.anims.set(AnimKey::Recording, on, now);
        self.recorder.set_recording(on);
    }

    /// Sound and message after a clip or screenshot is saved, as the settings ask.
    fn saved(&mut self, text: &str, path: &std::path::Path, now: Instant) {
        tracing::info!(path = %path.display(), "saved");
        // The folder watcher may miss the file (the folder did not exist when it started,
        // or Windows dropped the change); ask the library to look again.
        self.send(Command::Rescan);
        let general = &self.settings.general;
        if general.sound_on_save {
            platform::play_chime();
        }
        if general.notify_on_save {
            self.show_toast(text.to_owned(), None, now);
            self.notify_windows(text);
        }
    }

    /// A Windows notification from the tray icon, when the window cannot show the toast
    /// (hidden, or a game has the focus).
    fn notify_windows(&self, text: &str) {
        if (self.hidden || !self.focused)
            && let Some(tray) = self.recorder.tray()
        {
            tray.notify(strings::APP_NAME, text);
        }
    }

    /// Whether another program holds `combo`; combos we registered ourselves do not count.
    fn taken_by_others(&self, combo: &kuroclip_core::hotkey::Combo) -> bool {
        !self.recorder.holds(combo) && keys::taken_by_others(combo)
    }

    /// Reads free space and drive type of the buffer folder in the background.
    fn refresh_buffer_disk(&self) -> Task<Message> {
        let dir = self.settings.storage.buffer_dir.clone();
        Task::perform(background(move || platform::disk_info(&dir)), |info| {
            Message::BufferDisk(info.flatten())
        })
    }

    fn limit_bytes(&self) -> u64 {
        cleanup::limit_bytes(self.settings.storage.limit_gb)
    }

    fn open_cleanup(&mut self, now: Instant) {
        self.listening = None;
        let window = cleanup::Cleanup::new(&self.items, self.limit_bytes());
        tracing::debug!(preselected = window.selected.len(), "cleanup window opened");
        self.cleanup = Some(window);
        self.cleanup_open = true;
        let open = anim::ms(modal::OPEN_MS);
        self.anims.set_timed(AnimKey::Cleanup, true, now, open);
        self.confirm = None;
        self.set_hover(None, now);
    }

    /// Shows the "over the limit" toast once per launch.
    fn warn_about_limit(&mut self, now: Instant) {
        let storage = &self.settings.storage;
        let used = ::library::query::total_size(&self.items);
        let over = ::library::query::usage_level(used, self.limit_bytes())
            == ::library::query::Usage::Over;
        if storage.limit_enabled && over && !self.limit_warned {
            self.limit_warned = true;
            let text = strings::limit_over().trim_end_matches('.').to_owned();
            self.notify_windows(&text);
            self.show_toast(text, Some(toast::Action::Cleanup), now);
        }
    }

    fn finish_batch(&mut self, now: Instant) {
        if let Some(batch) = self.batch.take_if(|b| b.finished()) {
            if batch.done.is_empty() {
                self.show_toast(strings::trash_failed().to_owned(), None, now);
            } else {
                let text = strings::cleaned(batch.done.len(), batch.freed);
                self.show_toast(text, Some(toast::Action::Undo(batch.done)), now);
            }
        }
    }

    fn hide_toast(&mut self, now: Instant) {
        self.toast_on = false;
        self.anims.set(AnimKey::Toast, false, now);
    }

    fn close_cleanup(&mut self, now: Instant) {
        self.cleanup_open = false;
        let close = anim::ms(modal::CLOSE_MS);
        self.anims.set_timed(AnimKey::Cleanup, false, now, close);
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

    /// Switches every text to the language in the settings. Views read their texts as
    /// they draw; only the texts kept outside the views are refreshed here. File name
    /// prefixes reach the engine with the next sync.
    fn apply_language(&mut self) {
        let lang = strings::resolve(
            self.settings.general.language,
            platform::windows_is_russian(),
        );
        if lang == strings::language() {
            return;
        }
        tracing::info!(?lang, "interface language changed");
        strings::set_language(lang);
        self.codec_tip = match &self.encoders {
            Some(support) => settings::codec_tip(support),
            None => strings::codec_tip_default().to_owned(),
        };
        if let Some(tray) = self.recorder.tray() {
            tray.set_texts(recorder::tray_texts());
        }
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
        self.hover_since = id.map(|_| now);
        if self.preview.as_ref().is_some_and(|p| Some(p.id) != id) {
            self.preview = None;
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

    /// Points every transition at the state `handle` left; runs after each message.
    fn sync_motion(&mut self) {
        let now = self.now;
        if let Some(id) = self.viewer {
            self.last_viewer = Some(id);
        }
        if self.open_menu != self.menu_shown {
            let fade = anim::ms(dropdown::MS);
            if let Some(old) = self.menu_shown {
                self.anims.set_timed(AnimKey::Menu(old), false, now, fade);
            }
            if let Some(new) = self.open_menu {
                self.anims.set_timed(AnimKey::Menu(new), true, now, fade);
            }
            self.menu_shown = self.open_menu;
        }
        if self.confirm != self.confirm_shown {
            let fade = anim::ms(250);
            if let Some(old) = self.confirm_shown {
                self.anims
                    .set_timed(AnimKey::Confirm(old), false, now, fade);
            }
            if let Some(new) = self.confirm {
                self.anims.set_timed(AnimKey::Confirm(new), true, now, fade);
            }
            self.confirm_shown = self.confirm;
        }
        // Closed windows leave the tree once they have faded out.
        if !self.cleanup_open && self.anims.t(AnimKey::Cleanup, false, now) <= 0.0 {
            self.cleanup = None;
        }
        let scene = scene_for(self.playback.is_some(), self.viewer.is_some(), self.page);
        let grid = library::GridKey {
            filter: self.filter,
            sort: self.sort,
            tag: self.tag.clone(),
        };
        self.grid_fx.go(grid, now);
        self.grid_fx.tick(now);
        for id in self.leaving.due(now) {
            self.items.retain(|i| i.id != id);
        }
        self.tab_fx.go(self.tab, now);
        self.tab_fx.tick(now);
        self.scene.go(scene, now);
        // A zero-length change swaps at once and reports it here.
        match self.scene.tick(now) {
            Some(Scene::Viewer) if self.viewer.is_none() => self.last_viewer = None,
            Some(Scene::Player) if self.playback.is_none() => self.leaving_player = None,
            _ => {}
        }
    }

    /// A select box wired to this app's open list and its animation.
    fn dropdown<'a, T>(
        &self,
        id: MenuId,
        options: Vec<T>,
        selected: T,
        on_select: impl Fn(T) -> Message + 'a,
        glass: bool,
    ) -> Element<'a, Message>
    where
        T: ToString + PartialEq + Clone + 'a,
    {
        let open = self.open_menu == Some(id);
        let t = self.anims.t(AnimKey::Menu(id), open, self.now);
        dropdown::view(id, options, selected, open, t, on_select, glass)
    }

    fn window_size(&self) -> Size {
        Size::new(self.window_width, self.window_height)
    }

    /// The screenshot the library page shows instead of the grid.
    fn shown_viewer(&self) -> Option<ItemId> {
        (*self.scene.shown() == Scene::Viewer)
            .then(|| self.viewer.or(self.last_viewer))
            .flatten()
    }

    /// The background picture to draw, if the background is on and loaded.
    fn backdrop(&self) -> Option<backdrop::Shown<'_>> {
        let general = &self.settings.general;
        self.backdrop
            .as_ref()
            .filter(|_| general.background)
            .map(|picture| backdrop::Shown {
                picture,
                opacity: f32::from(general.background_opacity) / 100.0,
            })
    }

    fn set_backdrop(&mut self, picture: Option<backdrop::Backdrop>) {
        self.backdrop = picture;
        self.ambient.clear();
    }

    /// Decodes the picture the settings ask for in the background, or drops it when the
    /// background is off.
    fn load_backdrop(&mut self) -> Task<Message> {
        if !self.settings.general.background {
            self.set_backdrop(None);
            return Task::none();
        }
        let path = self.settings.general.background_image.clone();
        let wanted = path.clone();
        Task::perform(
            background(move || backdrop::load_or_built_in(path.as_deref())),
            move |result| {
                let result = result.unwrap_or_else(|| Err("load did not run".into()));
                Message::BackgroundLoaded(wanted.clone(), result)
            },
        )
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
        let keyboard::Event::KeyPressed {
            key,
            physical_key,
            modifiers,
            ..
        } = event
        else {
            return;
        };
        if key == Key::Named(Named::Escape) {
            self.listening = None;
            self.anims.set(AnimKey::Hotkey(target), false, now);
            return;
        }
        if let Some(combo) = hotkey_text(&key, physical_key, modifiers) {
            self.listening = None;
            self.anims.set(AnimKey::Hotkey(target), false, now);
            let unchanged = self
                .settings
                .hotkeys
                .get(target)
                .eq_ignore_ascii_case(&combo);
            // Our own current combo is fine even if a probe would call it taken.
            let taken = |c: &kuroclip_core::hotkey::Combo| !unchanged && self.taken_by_others(c);
            match keys::check(&self.settings.hotkeys, target, &combo, taken) {
                Some(issue) => {
                    self.key_issues.insert(target, issue);
                }
                None => {
                    self.change(|s| s.hotkeys.set(target, combo));
                    // Re-check every row: fixing one can clear a duplicate shown on another.
                    self.key_issues =
                        keys::audit(&self.settings.hotkeys, |c| self.taken_by_others(c));
                }
            }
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
        self.settings.hotkeys.get(key)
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

fn in_window(id: window::Id, message: Message) -> Message {
    Message::InWindow(id, Box::new(message))
}

fn escape_key(event: iced::Event, _: iced::event::Status, id: window::Id) -> Option<Message> {
    match event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(Named::Escape),
            ..
        }) => Some(in_window(id, Message::Escape)),
        _ => None,
    }
}

/// Esc for the overlay panel; the main window ignores it (it has its own Esc handling).
fn panel_escape(event: iced::Event, _: iced::event::Status, id: window::Id) -> Option<Message> {
    match event {
        iced::Event::Keyboard(keyboard::Event::KeyPressed {
            key: Key::Named(Named::Escape),
            ..
        }) => Some(in_window(id, Message::Overlay(overlay::Msg::Escape))),
        _ => None,
    }
}

/// Player keys, only from the window they were pressed in.
fn playback_key(
    event: iced::Event,
    status: iced::event::Status,
    id: window::Id,
) -> Option<Message> {
    playback::key_event(event, status, id).map(|message| in_window(id, message))
}

/// Focus changes and close requests (Alt+F4, the taskbar's "Close window").
fn window_event(event: iced::Event, _: iced::event::Status, id: window::Id) -> Option<Message> {
    match event {
        iced::Event::Window(
            event @ (window::Event::CloseRequested
            | window::Event::Focused
            | window::Event::Unfocused),
        ) => Some(in_window(id, Message::WindowEvent(event))),
        _ => None,
    }
}

/// Text like "Ctrl+Shift+F10" for a key press, or `None` for a lone modifier.
/// Letters come from the physical key, so a Russian layout still gives "Alt+S".
fn hotkey_text(
    key: &Key,
    physical: keyboard::key::Physical,
    modifiers: keyboard::Modifiers,
) -> Option<String> {
    let name = match key {
        Key::Named(Named::Control | Named::Alt | Named::Shift | Named::Super | Named::Meta) => {
            return None;
        }
        Key::Named(named) => format!("{named:?}"),
        Key::Character(c) => match key.to_latin(physical) {
            Some(latin) => latin.to_uppercase().collect(),
            None => c.to_uppercase(),
        },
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

/// A clip playing silently or with sound inside its library card.
pub struct Preview {
    id: ItemId,
    player: player::Player,
    frame: Option<(std::sync::Arc<player::VideoFrame>, u64)>,
}

/// How long the mouse rests on a card before its preview starts.
const PREVIEW_DELAY: Duration = Duration::from_millis(400);
/// Preview pictures are no wider than this.
const PREVIEW_WIDTH: u32 = 640;

impl App {
    /// Starts the hovered card's preview after [`PREVIEW_DELAY`], or takes its new picture.
    fn preview_tick(&mut self, now: Instant) {
        if let Some(preview) = self.preview.as_mut() {
            let (frame, seq) = preview.player.frame();
            if let Some(frame) = frame
                && preview.frame.as_ref().is_none_or(|(_, s)| *s != seq)
            {
                preview.frame = Some((frame, seq));
            }
            return;
        }
        let (Some(id), Some(since)) = (self.hover, self.hover_since) else {
            return;
        };
        if now.saturating_duration_since(since) < PREVIEW_DELAY
            || self.playback.is_some()
            || self.page != Page::Library
        {
            return;
        }
        let Some(item) = feed::find(&self.items, id) else {
            return;
        };
        if item.kind != ::library::Kind::Video {
            return;
        }
        let gain = if self.settings.general.preview_sound {
            1.0
        } else {
            0.0
        };
        self.preview = Some(Preview {
            id,
            player: player::Player::open(
                item.path.clone(),
                player::Options {
                    max_width: PREVIEW_WIDTH,
                    autoplay: true,
                    repeat: true,
                    game_gain: gain,
                    mic_gain: gain,
                },
            ),
            frame: None,
        });
    }

    /// The preview picture for a card, if that card is playing.
    fn preview_frame(&self, id: ItemId) -> Option<(std::sync::Arc<player::VideoFrame>, u64)> {
        self.preview
            .as_ref()
            .filter(|p| p.id == id)
            .and_then(|p| p.frame.clone())
    }
}

/// What the running mic check was started with; a change starts it again.
#[derive(Debug, Clone, PartialEq, Eq)]
struct MicTestKey {
    mic: Option<String>,
    /// `Some` while "listen to yourself" plays to this output device.
    output: Option<Option<String>>,
    gain: u8,
}

/// Lists monitors and windows (with icons) in the background.
fn refresh_targets() -> Task<Message> {
    Task::perform(
        background(|| (capture::monitors(), capture::windows())),
        |lists| {
            let (monitors, windows) = lists.unwrap_or_default();
            Message::Targets(monitors, windows)
        },
    )
}

/// Runs blocking work (FFmpeg, disks, COM) on its own thread so the UI never waits.
/// `None` when the thread could not start.
async fn background<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = iced::futures::channel::oneshot::channel();
    let spawned = std::thread::Builder::new()
        .name("ui-background".into())
        .spawn(move || {
            let _ = tx.send(work());
        });
    if let Err(err) = spawned {
        tracing::error!(error = %err, "cannot start a background thread");
        return None;
    }
    rx.await.ok()
}

/// Audio device lists from the watcher thread, now and after every plug or unplug.
fn device_stream() -> impl iced::futures::Stream<Item = Message> {
    use iced::futures::{SinkExt, StreamExt};
    iced::stream::channel(8, async move |mut output| {
        let (tx, mut rx) = iced::futures::channel::mpsc::unbounded();
        if let Err(err) = audio::watch(move |devices| tx.unbounded_send(devices).is_ok()) {
            tracing::error!(error = %err, "cannot watch audio devices");
            return;
        }
        while let Some(devices) = rx.next().await {
            if output.send(Message::Devices(devices)).await.is_err() {
                break;
            }
        }
    })
}

async fn save_settings(settings: Settings, path: PathBuf) -> Result<(), String> {
    settings.save(&path).map_err(|err| format!("{err:#}"))
}

/// Folder the picker opens in: the current folder, or its nearest existing parent.
/// The Windows dialog falls back to "Documents" for a missing folder or a `/` path.
fn picker_start(current: &std::path::Path) -> PathBuf {
    let native = shell_path(current);
    native
        .ancestors()
        .find(|p| p.is_dir())
        .map_or(native.clone(), std::path::Path::to_path_buf)
}

/// File dialog for a background picture; it opens next to the current one, if any.
async fn pick_image(current: Option<PathBuf>) -> Option<PathBuf> {
    let mut dialog =
        rfd::AsyncFileDialog::new().add_filter(strings::images(), &["png", "jpg", "jpeg", "webp"]);
    if let Some(dir) = current.as_deref().and_then(std::path::Path::parent) {
        dialog = dialog.set_directory(picker_start(dir));
    }
    dialog
        .pick_file()
        .await
        .map(|handle| handle.path().to_path_buf())
}

async fn pick_folder(start: PathBuf) -> Option<PathBuf> {
    rfd::AsyncFileDialog::new()
        .set_directory(picker_start(&start))
        .pick_folder()
        .await
        .map(|handle| handle.path().to_path_buf())
}

/// Explorer only understands backslashes; paths typed into config.toml may use `/`.
pub fn shell_path(path: &std::path::Path) -> PathBuf {
    PathBuf::from(path.to_string_lossy().replace('/', "\\"))
}

/// Opens a web page in the default browser.
async fn open_url(url: String) {
    if let Err(err) = std::process::Command::new("explorer").arg(&url).spawn() {
        tracing::error!(error = %err, "cannot open the browser");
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
    use iced::keyboard::key::{Code, Physical};
    use std::path::Path;

    #[test]
    fn scene_prefers_player() {
        assert_eq!(scene_for(true, true, Page::Settings), Scene::Player);
        assert_eq!(scene_for(false, false, Page::Settings), Scene::Settings);
        assert_eq!(scene_for(false, false, Page::Library), Scene::Library);
    }

    #[test]
    fn scene_viewer_only_on_library() {
        assert_eq!(scene_for(false, true, Page::Library), Scene::Viewer);
        assert_eq!(scene_for(false, true, Page::Settings), Scene::Settings);
    }

    #[test]
    fn shell_path_uses_backslashes() {
        assert_eq!(
            shell_path(std::path::Path::new(
                "C:/Users/me/Videos/Kuroclip\\Night raid.mp4"
            )),
            PathBuf::from(r"C:\Users\me\Videos\Kuroclip\Night raid.mp4")
        );
    }

    fn code(code: Code) -> Physical {
        Physical::Code(code)
    }

    #[test]
    fn hotkey_text_joins_modifiers() {
        let key = Key::Named(Named::F10);
        assert_eq!(
            hotkey_text(&key, code(Code::F10), Modifiers::ALT).as_deref(),
            Some("Alt+F10")
        );
        let key = Key::Character("s".into());
        let mods = Modifiers::CTRL | Modifiers::SHIFT;
        assert_eq!(
            hotkey_text(&key, code(Code::KeyS), mods).as_deref(),
            Some("Ctrl+Shift+S")
        );
    }

    #[test]
    fn same_folder_ignores_case_and_slashes() {
        let a = Path::new("C:/Users/Me/Videos/Kuroclip");
        assert!(same_folder(a, Path::new(r"c:\users\me\videos\kuroclip\")));
        assert!(!same_folder(a, Path::new(r"D:\Projects")));
    }

    #[test]
    fn each_folder_has_its_own_default() {
        let defaults = StorageSettings::default();
        assert_eq!(Folder::Buffer.default_in(&defaults), defaults.buffer_dir);
        assert_eq!(Folder::Clips.default_in(&defaults), defaults.clips_dir);
        assert_eq!(
            Folder::Screenshots.default_in(&defaults),
            defaults.screenshots_dir
        );
        assert_eq!(Folder::Discord.default_in(&defaults), defaults.discord_dir);
    }

    #[test]
    fn picker_starts_in_nearest_existing_folder() {
        let dir = std::env::temp_dir();
        let missing = PathBuf::from(dir.to_string_lossy().replace('\\', "/"))
            .join("kuroclip-no-such-folder")
            .join(".buffer");
        assert_eq!(picker_start(&missing), shell_path(&dir));
    }

    #[test]
    fn russian_layout_gives_latin_letters() {
        let key = Key::Character("ы".into());
        assert_eq!(
            hotkey_text(&key, code(Code::KeyS), Modifiers::ALT).as_deref(),
            Some("Alt+S")
        );
    }

    #[test]
    fn lone_modifier_is_ignored() {
        let key = Key::Named(Named::Alt);
        assert_eq!(hotkey_text(&key, code(Code::AltLeft), Modifiers::ALT), None);
    }
}

#[cfg(test)]
mod window_tests {
    use super::*;

    pub(super) fn app(dir: &std::path::Path) -> App {
        let start = StartView {
            page: Page::Library,
            tab: Tab::Sound,
            open: None,
            hidden: true,
        };
        let launch = Launch {
            instance_key: "Kuroclip.test".into(),
            manage_autostart: false,
        };
        App::boot(
            AppPaths::in_root(&dir.join("data")),
            Settings::default(),
            start,
            launch,
        )
        .0
    }

    #[test]
    fn escape_in_another_window_leaves_the_main_window_alone() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let main = app.window.unwrap();
        app.open_menu = Some(dropdown::MenuId::Sort);
        let _ = app.update(in_window(window::Id::unique(), Message::Escape));
        assert_eq!(app.open_menu, Some(dropdown::MenuId::Sort));
        let _ = app.update(in_window(main, Message::Escape));
        assert_eq!(app.open_menu, None);
    }

    #[test]
    fn resize_of_another_window_keeps_the_main_size() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = app(dir.path());
        let main = app.window.unwrap();
        let _ = app.update(in_window(
            main,
            Message::WindowResized(Size::new(1200.0, 800.0)),
        ));
        let _ = app.update(in_window(
            window::Id::unique(),
            Message::WindowResized(Size::new(380.0, 700.0)),
        ));
        assert_eq!((app.window_width, app.window_height), (1200.0, 800.0));
    }
}

#[cfg(test)]
mod preview_tests {
    use super::*;

    #[test]
    fn hovering_a_video_card_starts_and_stops_its_preview() {
        let dir = tempfile::tempdir().unwrap();
        let clip = dir.path().join("clip.mp4");
        media::fixtures::write_clip(&clip, 2, 320, 180, 30, &[("Game", 440.0)]).unwrap();
        let start = StartView {
            page: Page::Library,
            tab: Tab::Sound,
            open: None,
            hidden: false,
        };
        let mut settings = Settings::default();
        settings.general.preview_sound = false;
        let launch = Launch {
            instance_key: "Kuroclip.test".into(),
            manage_autostart: false,
        };
        let (mut app, _) = App::boot(
            AppPaths::in_root(&dir.path().join("data")),
            settings,
            start,
            launch,
        );
        app.items.push(::library::Item {
            id: 7,
            path: clip,
            kind: ::library::Kind::Video,
            title: "clip".into(),
            description: String::new(),
            tags: vec![],
            favorite: false,
            duration_ms: Some(2000),
            width: 320,
            height: 180,
            size: 1,
            modified_ms: 0,
            created_ms: 0,
            thumb: None,
            glow: None,
        });
        let now = Instant::now();
        app.set_hover(Some(7), now);
        // Not yet: the mouse only just arrived.
        app.preview_tick(now + Duration::from_millis(100));
        assert!(app.preview.is_none());
        app.preview_tick(now + PREVIEW_DELAY);
        assert!(app.preview.is_some());
        let begun = std::time::Instant::now();
        while app.preview_frame(7).is_none() {
            assert!(
                begun.elapsed() < Duration::from_secs(10),
                "no preview picture"
            );
            app.preview_tick(Instant::now());
            std::thread::sleep(Duration::from_millis(10));
        }
        let frame = app.preview_frame(7).unwrap().0;
        assert!(frame.width <= PREVIEW_WIDTH);
        assert!(app.preview_frame(8).is_none());
        app.set_hover(None, Instant::now());
        assert!(app.preview.is_none());
    }
}
