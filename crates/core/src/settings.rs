//! User settings stored as TOML. Every field has a default, so old or partial files still load.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::hotkey::Combo;
use crate::paths::default_media_root;

/// Shortest and longest replay buffer, in seconds.
pub const BUFFER_MIN_SECONDS: u32 = 10;
pub const BUFFER_MAX_SECONDS: u32 = 60 * 60;
/// Buffer lengths offered as quick choices, in seconds.
pub const BUFFER_PRESETS: [u32; 5] = [30, 60, 120, 240, 480];
/// Volume limits, in percent.
pub const VOLUME_MAX: u8 = 150;
/// Storage limit range, in gigabytes.
pub const LIMIT_MIN_GB: u32 = 5;
pub const LIMIT_MAX_GB: u32 = 500;
/// The faintest background picture, in percent; lower is the same as no picture.
pub const BACKGROUND_OPACITY_MIN: u8 = 10;

#[derive(Debug, Error)]
pub enum SettingsError {
    #[error("cannot read settings file {path}")]
    Read { path: PathBuf, source: io::Error },
    #[error("settings file {path} is not valid TOML")]
    Parse {
        path: PathBuf,
        source: toml::de::Error,
    },
    #[error("cannot encode settings")]
    Encode(#[from] toml::ser::Error),
    #[error("cannot write settings file {path}")]
    Write { path: PathBuf, source: io::Error },
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub audio: AudioSettings,
    pub capture: CaptureSettings,
    pub storage: StorageSettings,
    pub hotkeys: HotkeySettings,
    pub general: GeneralSettings,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioSettings {
    pub mic_enabled: bool,
    /// Audio endpoint ID (`mic_device` and `system_device`); `None` follows the Windows default.
    pub mic_device: Option<String>,
    pub mic_volume: u8,
    pub system_device: Option<String>,
    pub system_volume: u8,
    pub noise: NoiseSettings,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            mic_enabled: true,
            mic_device: None,
            mic_volume: 100,
            system_device: None,
            system_volume: 100,
            noise: NoiseSettings::default(),
        }
    }
}

/// RNNoise settings for the microphone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NoiseSettings {
    pub enabled: bool,
    /// Wet/dry mix, 0..=100 percent.
    pub strength: u8,
    /// Voice probability below which the mic is muted, 0..=95 percent. 0 turns the gate off.
    pub voice_threshold: u8,
    /// How long the gate stays open after speech ends, in milliseconds.
    pub release_ms: u16,
}

impl Default for NoiseSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            strength: 85,
            voice_threshold: 40,
            release_ms: 250,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureSource {
    Monitor,
    Window,
}

/// Which window "one window" records.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WindowChoice {
    /// The fullscreen window in front (a game); the primary monitor while there is none.
    #[default]
    ActiveGame,
    /// A program window, found again by its executable and title.
    Specific { exe: String, title: String },
}

/// How the screen is captured.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaptureMethod {
    /// Windows Graphics Capture: monitors and windows. On Windows 10 it draws a yellow border
    /// around what is captured.
    #[default]
    Wgc,
    /// DXGI Desktop Duplication: whole monitors only, never a border.
    Dxgi,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Codec {
    H264,
    Hevc,
    Av1,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Quality {
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Container {
    Mp4,
    Mkv,
}

/// The interface language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    /// The Windows display language: Russian when Windows is in Russian, English otherwise.
    #[default]
    System,
    English,
    Russian,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageFormat {
    Png,
    Jpg,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CaptureSettings {
    pub buffer_enabled: bool,
    pub buffer_seconds: u32,
    pub source: CaptureSource,
    /// Monitor device name (`\\.\DISPLAY1`); `None` is the primary monitor.
    pub monitor: Option<String>,
    pub window: WindowChoice,
    pub method: CaptureMethod,
    pub codec: Codec,
    pub fps: u16,
    pub quality: Quality,
    pub container: Container,
}

impl Default for CaptureSettings {
    fn default() -> Self {
        Self {
            buffer_enabled: true,
            buffer_seconds: 120,
            source: CaptureSource::Monitor,
            monitor: None,
            window: WindowChoice::ActiveGame,
            method: CaptureMethod::Wgc,
            codec: Codec::H264,
            fps: 60,
            quality: Quality::High,
            container: Container::Mp4,
        }
    }
}

impl Quality {
    /// Video bitrate at 1080p and 60 fps, in megabits per second (see [`scaled_bitrate`]).
    pub fn bitrate_mbps(self) -> u32 {
        match self {
            Self::Low => 6,
            Self::Medium => 10,
            Self::High => 20,
        }
    }
}

/// Bits per second for `base` (the rate for 1080p at 60 fps) at another picture size and
/// frame rate. More pixels and frames need more bits, though fewer than in proportion
/// (1440p gets about 1.6×, 4K about 3.2×, 144 fps about 1.7×); smaller pictures and lower
/// frame rates keep the 1080p rate.
pub fn scaled_bitrate(base: u64, width: u32, height: u32, fps: u32) -> u64 {
    let pixels = f64::from(width.max(1)) * f64::from(height.max(1)) / (1920.0 * 1080.0);
    let frames = f64::from(fps.max(1)) / 60.0;
    let scale = (pixels.powf(0.85) * frames.powf(0.6)).clamp(1.0, 6.0);
    (base as f64 * scale).round() as u64
}

impl CaptureSettings {
    /// Rough disk size of the replay buffer for a `width`×`height` picture, in megabytes.
    pub fn buffer_size_mb(&self, width: u32, height: u32) -> u32 {
        let base = u64::from(self.quality.bitrate_mbps()) * 1_000_000;
        let bits = scaled_bitrate(base, width, height, u32::from(self.fps));
        let megabytes = u64::from(self.buffer_seconds) * bits / 8 / 1_000_000;
        u32::try_from(megabytes).unwrap_or(u32::MAX)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StorageSettings {
    pub clips_dir: PathBuf,
    pub screenshots_dir: PathBuf,
    pub discord_dir: PathBuf,
    pub buffer_dir: PathBuf,
    pub limit_enabled: bool,
    pub limit_gb: u32,
    pub screenshot_format: ImageFormat,
}

impl Default for StorageSettings {
    fn default() -> Self {
        let root = default_media_root();
        Self {
            screenshots_dir: root.join("Screenshots"),
            discord_dir: root.join("Discord"),
            buffer_dir: root.join(".buffer"),
            clips_dir: root,
            limit_enabled: true,
            limit_gb: 50,
            screenshot_format: ImageFormat::Png,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HotkeySettings {
    pub save_clip: String,
    pub toggle_recording: String,
    pub screenshot: String,
    /// Opens and closes the in-game overlay panel.
    pub overlay: String,
}

impl Default for HotkeySettings {
    fn default() -> Self {
        Self {
            save_clip: "Alt+F10".into(),
            toggle_recording: "Alt+F9".into(),
            screenshot: "Alt+F1".into(),
            overlay: "Alt+Z".into(),
        }
    }
}

/// An action that has a hotkey.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Hotkey {
    SaveClip,
    Record,
    Screenshot,
    Overlay,
}

impl Hotkey {
    /// New actions go last: the position is the id Windows registers the hotkey under.
    pub const ALL: [Self; 4] = [
        Self::SaveClip,
        Self::Record,
        Self::Screenshot,
        Self::Overlay,
    ];
}

impl HotkeySettings {
    pub fn get(&self, key: Hotkey) -> &str {
        match key {
            Hotkey::SaveClip => &self.save_clip,
            Hotkey::Record => &self.toggle_recording,
            Hotkey::Screenshot => &self.screenshot,
            Hotkey::Overlay => &self.overlay,
        }
    }

    pub fn set(&mut self, key: Hotkey, combo: String) {
        *self.field(key) = combo;
    }

    fn field(&mut self, key: Hotkey) -> &mut String {
        match key {
            Hotkey::SaveClip => &mut self.save_clip,
            Hotkey::Record => &mut self.toggle_recording,
            Hotkey::Screenshot => &mut self.screenshot,
            Hotkey::Overlay => &mut self.overlay,
        }
    }

    /// Another action that already uses `combo` (same keys, any spelling).
    pub fn find(&self, combo: &str, except: Hotkey) -> Option<Hotkey> {
        let wanted = canonical(combo);
        Hotkey::ALL
            .into_iter()
            .find(|&key| key != except && canonical(self.get(key)) == wanted)
    }

    /// Exchanges the combos of two actions.
    pub fn swap(&mut self, a: Hotkey, b: Hotkey) {
        let first = self.get(a).to_owned();
        let second = std::mem::replace(self.field(b), first);
        self.set(a, second);
    }
}

/// One spelling for a combo, so "alt+f1" and "Alt+F1" match.
fn canonical(combo: &str) -> String {
    Combo::parse(combo).map_or_else(|| combo.to_ascii_lowercase(), |c| c.to_string())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct GeneralSettings {
    pub language: Language,
    pub autostart: bool,
    pub close_to_tray: bool,
    pub sound_on_save: bool,
    pub notify_on_save: bool,
    pub copy_discord_export: bool,
    pub preview_sound: bool,
    /// The "Kuroclip keeps running in the tray" notification was shown once.
    pub tray_hint_shown: bool,
    /// The overlay shows "REC" over the game while recording.
    pub overlay_rec: bool,
    /// The overlay shows "Clip saved" and similar notices over the game.
    pub overlay_toasts: bool,
    /// A picture is shown behind the main window's panels.
    pub background: bool,
    /// The picture chosen by the user; `None` means the built-in one.
    pub background_image: Option<PathBuf>,
    /// How strongly the picture shows, in percent.
    pub background_opacity: u8,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        Self {
            language: Language::System,
            autostart: true,
            close_to_tray: true,
            sound_on_save: true,
            notify_on_save: false,
            copy_discord_export: true,
            preview_sound: true,
            tray_hint_shown: false,
            overlay_rec: true,
            overlay_toasts: true,
            background: true,
            background_image: None,
            // The slider shows 65 % transparency.
            background_opacity: 35,
        }
    }
}

impl Settings {
    /// Reads settings from `path`. A missing file gives the defaults.
    pub fn load(path: &Path) -> Result<Self, SettingsError> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(source) => {
                return Err(SettingsError::Read {
                    path: path.to_path_buf(),
                    source,
                });
            }
        };
        let mut settings: Self = toml::from_str(&text).map_err(|source| SettingsError::Parse {
            path: path.to_path_buf(),
            source,
        })?;
        settings.sanitize();
        Ok(settings)
    }

    /// Writes settings to `path` through a temporary file, so a crash never leaves half a file.
    pub fn save(&self, path: &Path) -> Result<(), SettingsError> {
        let text = toml::to_string_pretty(self)?;
        let write_err = |source| SettingsError::Write {
            path: path.to_path_buf(),
            source,
        };
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(write_err)?;
        }
        let tmp = path.with_extension("toml.tmp");
        fs::write(&tmp, text).map_err(write_err)?;
        fs::rename(&tmp, path).map_err(write_err)
    }

    /// Pulls out-of-range values back into their allowed range.
    pub fn sanitize(&mut self) {
        let audio = &mut self.audio;
        audio.mic_volume = audio.mic_volume.min(VOLUME_MAX);
        audio.system_volume = audio.system_volume.min(VOLUME_MAX);
        audio.noise.strength = audio.noise.strength.min(100);
        audio.noise.voice_threshold = audio.noise.voice_threshold.min(95);
        audio.noise.release_ms = audio.noise.release_ms.min(1000);

        let capture = &mut self.capture;
        capture.buffer_seconds = capture
            .buffer_seconds
            .clamp(BUFFER_MIN_SECONDS, BUFFER_MAX_SECONDS);
        capture.fps = capture.fps.clamp(24, 240);

        let storage = &mut self.storage;
        storage.limit_gb = storage.limit_gb.clamp(LIMIT_MIN_GB, LIMIT_MAX_GB);

        let general = &mut self.general;
        general.background_opacity = general
            .background_opacity
            .clamp(BACKGROUND_OPACITY_MIN, 100);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn background_opacity_stays_in_range() {
        let mut settings = Settings::default();
        assert_eq!(settings.general.background_opacity, 35);
        settings.general.background_opacity = 0;
        settings.sanitize();
        assert_eq!(settings.general.background_opacity, BACKGROUND_OPACITY_MIN);
        settings.general.background_opacity = 200;
        settings.sanitize();
        assert_eq!(settings.general.background_opacity, 100);
    }

    #[test]
    fn language_follows_system_by_default_and_round_trips() {
        assert_eq!(Settings::default().general.language, Language::System);
        let mut settings = Settings::default();
        settings.general.language = Language::Russian;
        let text = toml::to_string(&settings).unwrap();
        assert!(text.contains("language = \"russian\""));
        let back: Settings = toml::from_str(&text).unwrap();
        assert_eq!(back.general.language, Language::Russian);
    }

    #[test]
    fn overlay_is_fourth_hotkey() {
        assert_eq!(Hotkey::ALL[3], Hotkey::Overlay);
        assert_eq!(
            &Hotkey::ALL[..3],
            &[Hotkey::SaveClip, Hotkey::Record, Hotkey::Screenshot]
        );
        assert_eq!(HotkeySettings::default().get(Hotkey::Overlay), "Alt+Z");
    }

    #[test]
    fn overlay_conflict_is_reported() {
        let mut keys = HotkeySettings::default();
        keys.set(Hotkey::Overlay, "alt+f10".into());
        assert_eq!(
            keys.find("Alt+F10", Hotkey::Overlay),
            Some(Hotkey::SaveClip)
        );
        keys.swap(Hotkey::Overlay, Hotkey::SaveClip);
        assert_eq!(keys.get(Hotkey::SaveClip), "alt+f10");
        assert_eq!(keys.get(Hotkey::Overlay), "Alt+F10");
    }

    #[test]
    fn old_config_without_overlay_fields_loads_defaults() {
        let s: Settings =
            toml::from_str("[hotkeys]\nsave_clip = \"Alt+F10\"\n[general]\nautostart = false\n")
                .unwrap();
        assert_eq!(s.hotkeys.overlay, "Alt+Z");
        assert!(s.general.overlay_rec && s.general.overlay_toasts);
        assert!(!s.general.autostart);
    }

    #[test]
    fn capture_method_defaults_to_wgc_and_round_trips() {
        let old: Settings = toml::from_str("[capture]\nfps = 30\n").unwrap();
        assert_eq!(old.capture.method, CaptureMethod::Wgc);
        let mut s = Settings::default();
        s.capture.method = CaptureMethod::Dxgi;
        let text = toml::to_string(&s).unwrap();
        assert!(text.contains("method = \"dxgi\""));
        let back: Settings = toml::from_str(&text).unwrap();
        assert_eq!(back.capture.method, CaptureMethod::Dxgi);
    }

    #[test]
    fn missing_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let loaded = Settings::load(&dir.path().join("none.toml")).unwrap();
        assert_eq!(loaded, Settings::default());
    }

    #[test]
    fn save_then_load_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested").join("config.toml");
        let mut settings = Settings::default();
        settings.capture.buffer_seconds = 900;
        settings.hotkeys.save_clip = "Ctrl+Shift+S".into();
        settings.storage.screenshot_format = ImageFormat::Jpg;
        settings.capture.monitor = Some(r"\\.\DISPLAY2".into());
        settings.capture.window = WindowChoice::Specific {
            exe: "game.exe".into(),
            title: "Game".into(),
        };
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path).unwrap(), settings);
        assert!(!path.with_extension("toml.tmp").exists());
    }

    #[test]
    fn partial_file_keeps_other_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "[capture]\nfps = 144\n").unwrap();
        let loaded = Settings::load(&path).unwrap();
        assert_eq!(loaded.capture.fps, 144);
        assert_eq!(loaded.capture.buffer_seconds, 120);
        assert_eq!(loaded.capture.window, WindowChoice::ActiveGame);
        assert_eq!(loaded.capture.monitor, None);
        assert_eq!(loaded.audio, AudioSettings::default());
    }

    #[test]
    fn out_of_range_values_are_clamped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(
            &path,
            "[capture]\nbuffer_seconds = 99999\n[audio]\nmic_volume = 250\n[storage]\nlimit_gb = 1\n",
        )
        .unwrap();
        let loaded = Settings::load(&path).unwrap();
        assert_eq!(loaded.capture.buffer_seconds, BUFFER_MAX_SECONDS);
        assert_eq!(loaded.audio.mic_volume, VOLUME_MAX);
        assert_eq!(loaded.storage.limit_gb, LIMIT_MIN_GB);
    }

    #[test]
    fn broken_file_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "this is = = not toml").unwrap();
        assert!(matches!(
            Settings::load(&path),
            Err(SettingsError::Parse { .. })
        ));
    }

    #[test]
    fn buffer_size_follows_quality() {
        let mut capture = CaptureSettings::default();
        assert_eq!(capture.buffer_size_mb(1920, 1080), 300);
        capture.quality = Quality::Medium;
        assert_eq!(capture.buffer_size_mb(1920, 1080), 150);
        // A 4K monitor needs more bits for the same quality.
        assert!(capture.buffer_size_mb(3840, 2160) > 450);
    }

    #[test]
    fn bitrate_grows_with_pixels_and_frames_only() {
        let base = 20_000_000;
        assert_eq!(scaled_bitrate(base, 1920, 1080, 60), base);
        // Smaller pictures and fewer frames keep the 1080p rate.
        assert_eq!(scaled_bitrate(base, 1280, 720, 30), base);
        let qhd = scaled_bitrate(base, 2560, 1440, 60);
        let uhd = scaled_bitrate(base, 3840, 2160, 60);
        assert!(qhd > base * 3 / 2 && qhd < base * 2, "{qhd}");
        assert!(uhd > base * 3 && uhd < base * 4, "{uhd}");
        assert!(scaled_bitrate(base, 1920, 1080, 144) > base * 3 / 2);
        assert!(scaled_bitrate(base, 7680, 4320, 240) <= base * 6);
    }

    #[test]
    fn find_spots_the_same_combo_in_another_action() {
        let keys = HotkeySettings::default();
        assert_eq!(
            keys.find("alt+f1", Hotkey::SaveClip),
            Some(Hotkey::Screenshot)
        );
        assert_eq!(keys.find("Alt+F10", Hotkey::SaveClip), None);
        assert_eq!(keys.find("Ctrl+F12", Hotkey::Record), None);
    }

    #[test]
    fn swap_exchanges_combos() {
        let mut keys = HotkeySettings::default();
        keys.swap(Hotkey::SaveClip, Hotkey::Screenshot);
        assert_eq!(keys.get(Hotkey::SaveClip), "Alt+F1");
        assert_eq!(keys.get(Hotkey::Screenshot), "Alt+F10");
        keys.set(Hotkey::Record, "Ctrl+R".into());
        assert_eq!(keys.toggle_recording, "Ctrl+R");
    }
}
