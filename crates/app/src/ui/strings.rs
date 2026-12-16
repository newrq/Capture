//! Every user-facing text, in English and Russian.
//!
//! [`set_language`] picks the language for the whole app. Views ask for their texts each
//! time they are drawn, so a switch in the settings shows at once.

use std::sync::atomic::{AtomicU8, Ordering};

use kuroclip_core::settings::Language;

/// A language the interface is written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    English,
    Russian,
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

/// Switches every text of the app to `lang`.
pub fn set_language(lang: Lang) {
    CURRENT.store(lang as u8, Ordering::Relaxed);
}

/// The language the texts are in now.
pub fn language() -> Lang {
    // Tests run in parallel and some of them boot the app, which sets the language from
    // Windows: each test sees English unless it asks for another language itself.
    #[cfg(test)]
    return TEST_LANG
        .with(std::cell::Cell::get)
        .unwrap_or(Lang::English);
    #[cfg(not(test))]
    if CURRENT.load(Ordering::Relaxed) == Lang::Russian as u8 {
        Lang::Russian
    } else {
        Lang::English
    }
}

/// The language for a setting; "as in Windows" is Russian only on a Russian Windows.
pub fn resolve(setting: Language, windows_is_russian: bool) -> Lang {
    match setting {
        Language::English => Lang::English,
        Language::Russian => Lang::Russian,
        Language::System if windows_is_russian => Lang::Russian,
        Language::System => Lang::English,
    }
}

#[cfg(test)]
thread_local! {
    static TEST_LANG: std::cell::Cell<Option<Lang>> = const { std::cell::Cell::new(None) };
}

/// Runs `f` with the texts in `lang` on this thread only, so tests do not race.
#[cfg(test)]
pub fn with_lang<T>(lang: Lang, f: impl FnOnce() -> T) -> T {
    TEST_LANG.with(|cell| cell.set(Some(lang)));
    let out = f();
    TEST_LANG.with(|cell| cell.set(None));
    out
}

fn ru() -> bool {
    language() == Lang::Russian
}

fn pick(en: &'static str, ru_text: &'static str) -> &'static str {
    if ru() { ru_text } else { en }
}

/// `name: "English", "Russian";` becomes `pub fn name() -> &'static str`.
macro_rules! texts {
    ($($name:ident: $en:expr, $ru:expr;)*) => {
        $(
            pub fn $name() -> &'static str {
                pick($en, $ru)
            }
        )*
    };
}

pub const APP_NAME: &str = "Kuroclip";
/// The project page (source code, releases, issues).
pub const SOURCE_URL: &str = "https://github.com/newrq/Kuroclip";

// ---- Sidebar ----
texts! {
    nav_library: "Library", "Библиотека";
    nav_settings: "Settings", "Настройки";
    nav_tags: "Tags", "Теги";
    disk_title: "Disk space", "Место на диске";
    open_clips_folder: "Open clips folder", "Открыть папку клипов";
    saved_instantly: "Changes are saved right away.", "Изменения сохраняются сразу.";
}

// ---- Library ----
texts! {
    library_title: "Library", "Библиотека";
    search_placeholder: "Search by name", "Поиск по названию";
    preview_sound_on: "Previews with sound", "Превью со звуком";
    preview_sound_off: "Previews muted", "Превью без звука";
    record_start: "Start recording", "Начать запись";
    record_stop: "Stop", "Остановить";
    save_clip: "Save clip", "Сохранить клип";
    filter_all: "All", "Все";
    filter_video: "Videos", "Видео";
    filter_shots: "Screenshots", "Скриншоты";
    filter_fav: "Favorites", "Избранное";
    tag_chip: "Tag:", "Тег:";
    sort_new: "Newest first", "Сначала новые";
    sort_old: "Oldest first", "Сначала старые";
    sort_size: "By size", "По размеру";
    sort_duration: "By length", "По длительности";
    screenshot_badge: "Screenshot", "Скриншот";
    clip_settings: "Clip settings", "Настройки клипа";
    field_title: "Title", "Название";
    field_description: "Description", "Описание";
    description_placeholder: "What happened in this moment", "Что произошло в этом моменте";
    field_tags: "Tags", "Теги";
    new_tag_placeholder: "New tag, then Enter", "Новый тег и Enter";
    in_favorites: "In favorites", "В избранном";
    save: "Save", "Сохранить";
    cancel: "Cancel", "Отмена";
    ask_trash: "Move the clip to the Recycle Bin?", "Переместить клип в корзину?";
    to_trash: "Move to Recycle Bin", "В корзину";
    undo: "Undo", "Вернуть";
    restore_failed: "Could not restore the clip: it is no longer in the Recycle Bin",
        "Не удалось вернуть клип: его уже нет в корзине";
    trash_failed: "Could not move the clip to the Recycle Bin",
        "Не удалось переместить клип в корзину";
    back: "Back", "Назад";
    copy: "Copy", "Копировать";
    show_in_explorer: "Show in Explorer", "Открыть в проводнике";
    delete: "Delete", "Удалить";
    copied: "Copied, ready to paste into Discord", "Скопировано — можно вставить в Discord";
    copy_failed: "Could not copy the file", "Не удалось скопировать файл";
    empty_title: "No clips yet", "Клипов пока нет";
    library_loading: "Loading the library…", "Загружаем библиотеку…";
    library_loading_hint: "Clips appear as soon as the folder is read.",
        "Клипы появятся, как только папка будет прочитана.";
    nothing_found: "Nothing found", "Ничего не нашлось";
    nothing_found_hint: "Try another name or reset the filters.",
        "Попробуйте другое название или сбросьте фильтры.";
    reset_filters: "Reset filters", "Сбросить фильтры";
    today: "Today", "Сегодня";
    yesterday: "Yesterday", "Вчера";
}

pub fn trashed(title: &str) -> String {
    if ru() {
        format!("«{title}» в корзине")
    } else {
        format!("“{title}” moved to the Recycle Bin")
    }
}

pub fn empty_hint(hotkey: &str) -> String {
    if ru() {
        format!("Нажмите {hotkey} в игре, чтобы сохранить последние минуты")
    } else {
        format!("Press {hotkey} in a game to save the last few minutes")
    }
}

// ---- Player ----
texts! {
    for_discord: "For Discord", "Для Discord";
    loop_part: "Loop selection", "Повтор куска";
    sound: "Sound", "Звук";
    track_game: "Game and system", "Игра и система";
    track_mic: "Microphone", "Микрофон";
    track_only: "Volume", "Громкость";
    tracks_hint: "Track volumes apply to playback and export. The file itself does not change.",
        "Громкость дорожек влияет на прослушивание и экспорт. Сам файл не меняется.";
    muted: "off", "выкл.";
    speed: "Speed", "Скорость";
    about_clip: "About the clip", "О клипе";
    no_description: "No description", "Описания нет";
    trim: "Trim", "Обрезка";
    precise: "Frame-accurate", "Точно по кадру";
    precise_tip: "Unchecked, the clip is cut at the nearest keyframe: fast and lossless, accurate to about a second. Checked, the video is re-encoded exactly at the handles: slower.",
        "Без галочки клип режется по ближайшему ключевому кадру: быстро и без потери качества, точность до секунды. С галочкой видео перекодируется ровно по ручкам: дольше.";
    reset: "Reset", "Сбросить";
    cut: "Trim", "Обрезать";
    save_trimmed: "Save trimmed clip", "Сохранить обрезанный клип";
    save_copy: "Save a copy", "Сохранить копию";
    save_copy_hint: "The original stays in the library", "Оригинал останется в библиотеке";
    replace_original: "Replace the original", "Заменить оригинал";
    replace_original_hint: "The original goes to the Windows Recycle Bin",
        "Оригинал уйдёт в корзину Windows";
    trimming: "Trimming…", "Обрезаем…";
    trimmed: "Trimmed clip saved", "Обрезанный клип сохранён";
    trim_failed: "Could not trim the clip", "Не удалось обрезать клип";
    trim_suffix: "trimmed", "обрезка";
    ask_trash_hint: "You can restore it from the Windows Recycle Bin.",
        "Его можно будет восстановить из корзины Windows.";
    player_failed: "Could not open the clip", "Не удалось открыть клип";

    export_title: "Export for Discord", "Экспорт для Discord";
    size_limit: "Size limit", "Лимит размера";
    own_limit: "Custom", "Своё";
    megabytes: "MB", "МБ";
    what_to_export: "What to export", "Что экспортировать";
    export_part: "Selection", "Выбранный кусок";
    export_whole: "Whole clip", "Весь клип";
    export_mix_hint: "Game and microphone sound are mixed by the player sliders.",
        "Звук игры и микрофона сведём по ползункам плеера.";
    export: "Export", "Экспортировать";
    exporting: "Encoding…", "Перекодируем…";
    export_done_clipboard: "Done. The file is on the clipboard: open Discord and press Ctrl+V.",
        "Готово. Файл скопирован в буфер обмена: откройте Discord и нажмите Ctrl+V.";
    export_done: "Done. The file is saved to the export folder.",
        "Готово. Файл сохранён в папку экспорта.";
    export_failed: "Could not export the clip", "Не удалось экспортировать клип";
    show_in_folder: "Show in folder", "Показать в папке";
    close: "Close", "Закрыть";
    export_suffix: "Discord", "Discord";
}

fn gb() -> &'static str {
    pick("GB", "ГБ")
}

/// A number with one decimal: "4.1" or "4,1".
fn decimal(value: f64) -> String {
    let text = format!("{value:.1}");
    if ru() { text.replace('.', ",") } else { text }
}

pub fn limit_label(mb: u32) -> String {
    if mb >= 1000 {
        format!("{} {}", mb / 1000, gb())
    } else {
        format!("{mb} {}", megabytes())
    }
}

pub fn limit_hint(mb: u32) -> &'static str {
    match mb {
        20 => pick("Free Discord", "Бесплатный Discord"),
        50 => "Nitro Basic",
        1000 => "Nitro",
        _ => custom_value(),
    }
}

/// "720p, 60 fps" and the quality words.
pub fn export_forecast(height: u32, fps: f64, quality: editor::Quality) -> (String, &'static str) {
    let words = match quality {
        editor::Quality::Good => pick("good quality", "хорошее качество"),
        editor::Quality::Ok => pick("fair quality", "нормальное качество"),
        editor::Quality::Low => pick(
            "the clip is too long for this limit: quality will be low, better trim it",
            "клип слишком длинный для этого лимита: качество будет низким, лучше обрезать",
        ),
    };
    let fps = fps.round() as u32;
    let line = if ru() {
        format!("Будет {height}p, {fps} кадров/с")
    } else {
        format!("Result: {height}p, {fps} fps")
    };
    (line, words)
}

/// "1920×1080, 60 fps" in the clip details.
pub fn video_info(width: u32, height: u32, fps: impl std::fmt::Display) -> String {
    if ru() {
        format!("{width}×{height}, {fps} кадров/с")
    } else {
        format!("{width}×{height}, {fps} fps")
    }
}

/// "1:05" or "1:02:03".
pub fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0).floor() as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

/// "0:12.4": seconds with tenths, for the trim handles.
pub fn clock_tenths(seconds: f64) -> String {
    let tenths = (seconds.max(0.0) * 10.0).round() as u64;
    let mark = if ru() { ',' } else { '.' };
    format!(
        "{}:{:02}{mark}{}",
        tenths / 600,
        tenths / 10 % 60,
        tenths % 10
    )
}

pub fn selection_line(a: f64, b: f64) -> String {
    let (from, to, len) = (clock_tenths(a), clock_tenths(b), clock_tenths(b - a));
    if ru() {
        format!("С {from} до {to}, длина {len}")
    } else {
        format!("From {from} to {to}, length {len}")
    }
}

pub fn speed_label(speed: f64) -> String {
    let text = if speed.fract() == 0.0 {
        format!("{speed:.0}")
    } else {
        format!("{speed}")
    };
    let text = if ru() { text.replace('.', ",") } else { text };
    format!("{text}×")
}

// ---- Settings ----
texts! {
    settings_title: "Settings", "Настройки";
    tab_sound: "Sound", "Звук";
    tab_recording: "Recording", "Запись";
    tab_storage: "Storage", "Хранилище";
    tab_keys: "Hotkeys", "Клавиши";
    tab_general: "General", "Общие";

    microphone: "Microphone", "Микрофон";
    device: "Device", "Устройство";
    output_device: "Output device", "Устройство вывода";
    default_device_name: "Windows default device", "Стандартное устройство Windows";
    record_volume: "Recording volume", "Громкость записи";
    signal_level: "Signal level", "Уровень сигнала";
    system_sound: "Game and system sound", "Звук игры и системы";

    noise: "Microphone noise suppression", "Шумоподавление микрофона";
    noise_tip: "The RNNoise neural network removes keyboard, fan and hum noise from the microphone. It works before recording, so the removed noise never gets into the clip.",
        "Нейросеть RNNoise убирает из микрофона шум клавиатуры, вентилятора и гул. Обработка идёт до записи, поэтому убранный шум в клип не попадает.";
    noise_strength: "Suppression strength", "Сила подавления";
    noise_strength_tip: "How hard to remove background noise. Lower sounds more natural, but some noise stays. Watch the “After noise suppression” bar in the pauses between words.",
        "Насколько сильно убирать фоновый шум. Меньше: голос звучит естественнее, но часть шума остаётся. Смотрите на полосу «После шумоподавления» в паузах между словами.";
    noise_gate: "Voice threshold", "Порог голоса";
    noise_gate_tip: "When the chance of speech is below the threshold, the microphone is fully silent. The higher, the stricter. 0% turns this off. The threshold is the white line on the “Speech probability” bar.",
        "Если вероятность речи ниже порога, микрофон полностью молчит. Чем выше порог, тем строже. 0% выключает эту функцию. Порог отмечен белой чертой на полосе «Вероятность речи».";
    noise_release: "Release delay", "Задержка отключения";
    noise_release_tip: "How long the microphone stays open after you stop talking, so word endings are not cut off.",
        "Сколько микрофон остаётся открытым после того, как вы замолчали. Нужна, чтобы не обрезались окончания слов.";
    listen_self: "Listen to yourself", "Послушать себя";
    live_result: "Live result", "Результат вживую";
    before_processing: "Unprocessed", "Без обработки";
    after_processing: "After noise suppression", "После шумоподавления";
    voice_probability: "Speech probability", "Вероятность речи";
    threshold: "threshold", "порог";
    off: "off", "выкл.";

    buffer: "Replay buffer", "Буфер повтора";
    buffer_tip: "The app always keeps the last minutes of your screen. A hotkey saves them as a clip. Turn it off and you can no longer save a moment after it happened.",
        "Программа постоянно хранит последние минуты экрана. По горячей клавише они сохраняются в клип. Если выключить, сохранить момент задним числом не получится.";
    buffer_length_title: "How much to keep", "Сколько сохранять";
    buffer_custom: "Custom", "Своё";
    custom_value: "Custom value", "Своё значение";
    minutes_up_to_60: "minutes, up to 60", "минут, до 60";
    what_to_record: "What to record", "Что записывать";
    whole_monitor: "Whole monitor", "Весь монитор";
    one_window: "One window", "Одно окно";
    monitor: "Monitor", "Монитор";
    window: "Window", "Окно";
    primary_monitor: "Primary monitor", "Основной монитор";
    active_game: "Active game", "Активная игра";
    active_game_hint: "The fullscreen game that is open right now",
        "Игра на весь экран, которая сейчас открыта";
    refresh_windows: "Refresh list", "Обновить список";
    capture_method: "Capture method", "Способ захвата";
    capture_method_tip: "Windows records a monitor or a single window, but on Windows 10 it puts a yellow frame around what is recorded. Graphics card records the whole monitor without the frame; with “Active game” it records the monitor the game is on.",
        "Windows записывает монитор или отдельное окно, но в Windows 10 обводит записываемое жёлтой рамкой. Видеокарта записывает монитор целиком и без рамки; при «Активной игре» записывается монитор, на котором открыта игра.";
    method_wgc: "Windows", "Windows";
    method_dxgi: "Graphics card", "Видеокарта";
    method_window_note: "A single program window is always recorded with the Windows method.",
        "Отдельное окно программы всегда записывается способом Windows.";
    dxgi_unavailable: "Graphics card capture does not work on this PC, recording with Windows capture",
        "Захват через видеокарту на этом компьютере не работает, записываем через Windows";
    no_windows: "No open windows found", "Открытых окон не найдено";

    video: "Video", "Видео";
    codec: "Codec", "Кодек";
    codec_tip_default: "H.264 plays everywhere. HEVC gives the same picture in a smaller file, but not every player supports it. AV1 is not available on every graphics card. The graphics card does the encoding, so the game loses almost no FPS.",
        "H.264 открывается везде. HEVC даёт ту же картинку при меньшем размере, но не все плееры его понимают. AV1 доступен не на всех видеокартах. Кодирует видеокарта, поэтому игра почти не теряет FPS.";
    fps: "Frames per second", "Кадров в секунду";
    fps_tip: "60 is enough for most games. 120 and 144 are for fast shooters, but files get bigger.",
        "Для большинства игр хватает 60. 120 и 144 нужны для быстрых шутеров, но файлы будут больше.";
    quality: "Quality", "Качество";
    quality_tip: "High: about 20 Mbit/s at 1080p, two minutes take about 300 MB. Medium is half that.",
        "Высокое: около 20 Мбит/с в 1080p, две минуты займут примерно 300 МБ. Среднее в два раза меньше.";
    quality_low: "Low", "Низкое";
    quality_medium: "Medium", "Среднее";
    quality_high: "High", "Высокое";
    container: "Container", "Контейнер";
    container_tip: "MP4 plays everywhere, MKV is handier for editing. Both survive a game or PC crash: at most the last second is lost.",
        "MP4 открывается везде, MKV удобнее для монтажа. Запись в обоих форматах переживёт падение игры или компьютера: потеряется не больше последней секунды.";

    folders: "Folders", "Папки";
    folder_clips: "Clips", "Клипы";
    folder_shots: "Screenshots", "Скриншоты";
    folder_discord: "Discord exports", "Экспорт для Discord";
    folder_buffer: "Temporary buffer", "Временный буфер";
    change: "Change", "Изменить";
    limit: "Space limit for clips", "Лимит места под клипы";
    limit_tip: "When clips take more than the limit, we show a warning and a list of old clips you can delete. We never delete anything ourselves, and favorite clips are left out of the list.",
        "Когда клипы займут больше лимита, покажем предупреждение и список старых клипов, которые можно удалить. Сами мы ничего не удаляем, избранные клипы в список не попадают.";
    not_more_than: "No more than", "Не больше";
    shot_format: "Screenshot format", "Формат скриншотов";

    hotkeys: "Hotkeys", "Горячие клавиши";
    key_save_clip: "Save clip", "Сохранить клип";
    key_record: "Start or stop recording", "Начать или остановить запись";
    key_screenshot: "Screenshot", "Скриншот";
    press_keys: "Press a combination", "Нажмите сочетание";
    reset_defaults: "Reset to defaults", "Вернуть по умолчанию";

    language_title: "Language", "Язык";
    language_tip: "The language of the whole app. “As in Windows” picks Russian on a Russian Windows and English otherwise.",
        "Язык всей программы. «Как в Windows» выбирает русский, если Windows на русском, иначе английский.";
    autostart: "Start with Windows", "Запускать вместе с Windows";
    autostart_tip: "The buffer starts working right after you sign in.",
        "Буфер начнёт работать сразу после входа в систему.";
    close_to_tray: "Minimize to tray when the window is closed",
        "Сворачивать в трей при закрытии окна";
    close_to_tray_tip: "The window closes, and the app keeps recording the buffer in the background. Quit from the tray icon.",
        "Окно закроется, а программа продолжит записывать буфер в фоне. Выйти можно через значок в трее.";
    save_sound: "Sound when a clip is saved", "Звук при сохранении клипа";
    save_notify: "Windows notification when saved", "Уведомление Windows при сохранении";
    copy_discord: "Copy Discord exports to the clipboard",
        "Копировать экспорт для Discord в буфер обмена";
    copy_discord_tip: "After export the file goes straight to the clipboard: just press Ctrl+V in Discord.",
        "После экспорта файл сразу попадёт в буфер обмена: в Discord останется нажать Ctrl+V.";
    preview_sound: "Library previews with sound", "Превью в библиотеке со звуком";
    preview_sound_tip: "Same as the switch in the library header.",
        "То же, что переключатель в шапке библиотеки.";
}

/// Names in the language list: each language in itself, "as in Windows" in the current one.
pub fn language_option(language: Language) -> String {
    match language {
        Language::System => pick("As in Windows", "Как в Windows").to_owned(),
        Language::English => "English".to_owned(),
        Language::Russian => "Русский".to_owned(),
    }
}

/// "Monitor 1, 1920×1080, primary".
pub fn monitor_label(index: usize, width: u32, height: u32, primary: bool) -> String {
    let main = if primary {
        pick(", primary", ", основной")
    } else {
        ""
    };
    format!("{} {}, {width}×{height}{main}", monitor(), index + 1)
}

pub fn window_not_running(title: &str) -> String {
    format!("{title} ({})", pick("not running", "не запущено"))
}

pub fn reset_folder(default: &str) -> String {
    format!(
        "{}:\n{default}",
        pick("Back to the default folder", "Вернуть папку по умолчанию")
    )
}

/// "250 ms".
pub fn milliseconds(ms: impl std::fmt::Display) -> String {
    format!("{ms} {}", pick("ms", "мс"))
}

/// "50 GB".
pub fn gigabytes(gb_count: impl std::fmt::Display) -> String {
    format!("{gb_count} {}", gb())
}

/// Picks the Russian plural form: `forms` = ["клип", "клипа", "клипов"].
fn plural_ru(n: usize, forms: [&str; 3]) -> String {
    let (m10, m100) = (n % 10, n % 100);
    let form = if m10 == 1 && m100 != 11 {
        forms[0]
    } else if (2..=4).contains(&m10) && !(12..=14).contains(&m100) {
        forms[1]
    } else {
        forms[2]
    };
    format!("{n} {form}")
}

/// "1 clip", "5 clips".
fn plural_en(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

pub fn library_count(videos: usize, shots: usize) -> String {
    if ru() {
        format!(
            "{} и {}",
            plural_ru(videos, ["клип", "клипа", "клипов"]),
            plural_ru(shots, ["скриншот", "скриншота", "скриншотов"])
        )
    } else {
        format!(
            "{} and {}",
            plural_en(videos, "clip", "clips"),
            plural_en(shots, "screenshot", "screenshots")
        )
    }
}

const MIB: f64 = 1024.0 * 1024.0;
const GIB: f64 = 1024.0 * MIB;

/// File size as text: "4.1 MB", "105 MB", "1.6 GB".
pub fn size(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1000.0 * MIB {
        format!("{} {}", decimal(b / GIB), gb())
    } else if b > 0.0 && b < 10.0 * MIB {
        format!("{} {}", decimal(b / MIB), megabytes())
    } else {
        format!("{} {}", (b / MIB).round(), megabytes())
    }
}

/// Clip length as text: "0:42", "1:02:03".
pub fn duration(ms: u64) -> String {
    let total = ms / 1000;
    let (h, m, s) = (total / 3600, total / 60 % 60, total % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

const MONTHS_RU: [&str; 12] = [
    "января",
    "февраля",
    "марта",
    "апреля",
    "мая",
    "июня",
    "июля",
    "августа",
    "сентября",
    "октября",
    "ноября",
    "декабря",
];

const MONTHS_EN: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// When a clip was made, relative to now: "Today, 21:14", "Yesterday, 23:47", "Dec 11, 18:20".
pub fn when(now: chrono::DateTime<chrono::Local>, at: chrono::DateTime<chrono::Local>) -> String {
    use chrono::Datelike;
    let time = at.format("%H:%M");
    let (today_date, day) = (now.date_naive(), at.date_naive());
    if day == today_date {
        return format!("{}, {time}", today());
    }
    if today_date.pred_opt() == Some(day) {
        return format!("{}, {time}", yesterday());
    }
    let month = day.month0() as usize;
    let same_year = day.year() == today_date.year();
    match (ru(), same_year) {
        (true, true) => format!("{} {}, {time}", day.day(), MONTHS_RU[month]),
        (true, false) => format!("{} {} {}, {time}", day.day(), MONTHS_RU[month], day.year()),
        (false, true) => format!("{} {}, {time}", MONTHS_EN[month], day.day()),
        (false, false) => format!("{} {}, {}, {time}", MONTHS_EN[month], day.day(), day.year()),
    }
}

pub fn disk_usage(used: u64, limit_gb: u32) -> String {
    if ru() {
        format!("Клипы занимают {} из {limit_gb} ГБ", size(used))
    } else {
        format!("Clips take {} of {limit_gb} GB", size(used))
    }
}

pub fn storage_usage(used: u64, limit_gb: u32) -> String {
    if ru() {
        format!("Занято {} из {limit_gb} ГБ", size(used))
    } else {
        format!("{} of {limit_gb} GB used", size(used))
    }
}

pub fn buffer_estimate(mb: u32) -> String {
    let size = size(u64::from(mb) * 1_000_000);
    if ru() {
        format!("Около {size} на диске")
    } else {
        format!("About {size} on disk")
    }
}

pub fn buffer_length(seconds: u32) -> String {
    if seconds < 60 {
        format!("{seconds} {}", pick("s", "с"))
    } else {
        format!("{} {}", seconds / 60, pick("min", "мин"))
    }
}

// ---- Settings that read the system ----
texts! {
    device_missing: "Device not found", "Устройство не найдено";
    device_loading: "Looking for devices…", "Ищем устройства…";
    device_missing_hint: "The chosen device is disconnected. Recording from the default device for now.",
        "Выбранное устройство отключено. Пока пишем с устройства по умолчанию.";
    folder_not_writable: "This folder cannot be written to. Choose another one.",
        "Нет доступа к этой папке. Выберите другую.";
}

pub fn default_device(name: Option<&str>) -> String {
    match name {
        Some(name) => format!("{} — {name}", pick("Default", "По умолчанию")),
        None => default_device_name().to_owned(),
    }
}

/// Codec help text; `unavailable` are codecs this graphics card cannot encode.
pub fn codec_tip(unavailable: &[&str], software: bool) -> String {
    let mut tip = String::from(pick(
        "H.264 plays everywhere. HEVC gives the same picture in a smaller file, but not every player supports it.",
        "H.264 открывается везде. HEVC даёт ту же картинку при меньшем размере, но не все плееры его понимают.",
    ));
    match (unavailable, ru()) {
        ([], _) => {}
        ([one], true) => tip.push_str(&format!(
            " {one} недоступен: ваша видеокарта его не поддерживает."
        )),
        ([one], false) => tip.push_str(&format!(
            " {one} is not available: your graphics card does not support it."
        )),
        ([rest @ .., last], true) => tip.push_str(&format!(
            " {} и {last} недоступны: ваша видеокарта их не поддерживает.",
            rest.join(", ")
        )),
        ([rest @ .., last], false) => tip.push_str(&format!(
            " {} and {last} are not available: your graphics card does not support them.",
            rest.join(", ")
        )),
    }
    tip.push_str(if software {
        pick(
            " The graphics card cannot encode video, so the processor records it and the game may lose FPS.",
            " Видеокарта не кодирует видео, поэтому запись идёт через процессор и игра может терять FPS.",
        )
    } else {
        pick(
            " The graphics card does the encoding, so the game loses almost no FPS.",
            " Кодирует видеокарта, поэтому игра почти не теряет FPS.",
        )
    });
    tip
}

pub fn codec_unavailable(name: &str) -> String {
    if ru() {
        format!("{name} недоступен на этой видеокарте. Выберите другой кодек.")
    } else {
        format!("{name} is not available on this graphics card. Choose another codec.")
    }
}

// ---- Capture engine ----
texts! {
    /* File names of saved clips, screenshots and recordings start with these words. */
    clip_prefix: "Clip", "Клип";
    screenshot_prefix: "Screenshot", "Скриншот";
    recording_prefix: "Recording", "Запись";
    clip_saved: "Clip saved", "Клип сохранён";
    screenshot_saved: "Screenshot saved", "Скриншот сохранён";
    buffer_off: "The buffer is off. Turn it on in the settings to save clips",
        "Буфер выключен. Включите его в настройках, чтобы сохранять клипы";
    buffer_starting: "The buffer is just starting. Wait a couple of seconds",
        "Буфер только запускается. Подождите пару секунд";
    nothing_to_save: "The buffer is still empty. Wait a couple of seconds",
        "В буфере пока ничего нет. Подождите пару секунд";
    clip_failed: "Could not save the clip", "Не удалось сохранить клип";
    screenshot_failed: "Could not take a screenshot", "Не удалось сделать скриншот";
    capture_failed: "Could not start capturing the screen", "Не удалось начать запись экрана";
    audio_failed: "Sound is not being recorded: the device is unavailable",
        "Звук не записывается: устройство недоступно";
    buffer_disk_failed: "The buffer is not being written to disk. Check free space and the buffer folder",
        "Буфер не пишется на диск. Проверьте свободное место и папку буфера";
    waiting_window: "The window is not open. Recording starts when it appears",
        "Окно не открыто. Запись начнётся, когда оно появится";
    about: "About", "О программе";
    about_license: "The app's code is free software under the GPL-3.0. The Yoru mascot, the icon and the logo are not covered by the GPL: all rights reserved. Video is encoded and decoded by FFmpeg (LGPL), included as separate DLLs.",
        "Код программы свободный, под лицензией GPL-3.0. Маскот Yoru, иконка и логотип под GPL не входят: все права защищены. Видео кодирует и декодирует FFmpeg (LGPL), подключённый отдельными DLL.";
    about_source: "Source code", "Исходный код";
    about_licenses: "Licenses", "Лицензии";
    about_logs: "Logs folder", "Папка логов";

    tray_open: "Open Kuroclip", "Открыть Kuroclip";
    tray_record_stop: "Stop recording", "Остановить запись";
    tray_screenshot: "Screenshot", "Скриншот";
    tray_quit: "Quit", "Выход";
    tray_hidden: "Kuroclip keeps running in the background. Open the window or quit from the tray icon",
        "Kuroclip работает в фоне. Открыть окно или выйти можно через значок в трее";

    recording_started: "Recording started", "Запись началась";
    recording_saved: "Recording saved to the library", "Запись сохранена в библиотеку";
    recording_failed: "Recording stopped. What was recorded is saved to the library",
        "Запись прервалась. То, что успело записаться, сохранено в библиотеку";
    recording_not_started: "Could not start recording", "Не удалось начать запись";
    recording_wait: "The app is still checking the graphics card. Try again in a second",
        "Программа ещё проверяет видеокарту. Попробуйте через секунду";
    listen_stop: "Stop", "Остановить";
    buffer_on_hdd: "The buffer folder is on a hard disk (HDD). The buffer writes to disk all the time, an SSD is better.",
        "Папка буфера на жёстком диске (HDD). Буфер пишет на диск постоянно, лучше выбрать SSD.";
    swap: "Swap", "Поменять местами";
}

pub fn about_version(version: &str) -> String {
    format!("{APP_NAME} {version}")
}

/// Tray tooltip while recording.
pub fn tray_recording(seconds: u64) -> String {
    let time = recording_time(seconds);
    if ru() {
        format!("{APP_NAME} — идёт запись {time}")
    } else {
        format!("{APP_NAME} — recording {time}")
    }
}

pub fn recordings_recovered(count: usize) -> String {
    match (count == 1, ru()) {
        (true, true) => {
            "Запись, прерванная сбоем, восстановлена и добавлена в библиотеку".to_owned()
        }
        (true, false) => {
            "A recording cut off by a crash was recovered and added to the library".to_owned()
        }
        (false, true) => format!("Восстановлено записей после сбоя: {count}"),
        (false, false) => format!("Recordings recovered after a crash: {count}"),
    }
}

/// Recording time on the record button: "0:42", "12:05", "1:02:09".
pub fn recording_time(seconds: u64) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

pub fn buffer_low_space(free: u64) -> String {
    if ru() {
        format!(
            "На диске с буфером свободно {}. Этого мало для буфера.",
            size(free)
        )
    } else {
        format!(
            "Only {} is free on the buffer's disk. That is not enough for the buffer.",
            size(free)
        )
    }
}

pub fn key_duplicate(combo: &str, action: &str) -> String {
    if ru() {
        format!("{combo} уже назначено на «{action}»")
    } else {
        format!("{combo} is already set for “{action}”")
    }
}

pub fn key_reserved(combo: &str) -> String {
    if ru() {
        format!("{combo} использует Windows. Выберите другое сочетание.")
    } else {
        format!("{combo} is used by Windows. Choose another combination.")
    }
}

pub fn key_needs_modifier(combo: &str) -> String {
    if ru() {
        format!("{combo} сработает при наборе текста. Добавьте Ctrl или Alt.")
    } else {
        format!("{combo} would fire while typing. Add Ctrl or Alt.")
    }
}

pub fn key_taken(combo: &str) -> String {
    if ru() {
        format!("{combo} занято другой программой. Выберите другое сочетание.")
    } else {
        format!("{combo} is taken by another program. Choose another combination.")
    }
}

texts! {
    limit_near: "Almost out of space.", "Место почти закончилось.";
    limit_over: "Clips take more than the limit.", "Клипы заняли больше лимита.";
    clean: "Clean up", "Очистить";
    clean_title: "Free up space", "Очистить место";
    clean_hint: "The oldest files are already checked. Favorites are never checked, but you can pick them by hand.",
        "Самые старые файлы уже отмечены. Избранные мы не отмечаем, но их можно выбрать вручную.";
    clean_empty: "The library has no files yet.", "В библиотеке пока нет файлов.";
}

pub fn clean_summary(used: u64, limit_gb: u32, freed: u64) -> String {
    if ru() {
        format!(
            "Занято {} из {limit_gb} ГБ. Отмеченные файлы уйдут в корзину, освободится {}.",
            size(used),
            size(freed)
        )
    } else {
        format!(
            "{} of {limit_gb} GB used. The checked files go to the Recycle Bin, freeing {}.",
            size(used),
            size(freed)
        )
    }
}

pub fn clean_confirm(n: usize) -> String {
    format!("{} ({n})", to_trash())
}

pub fn cleaned(n: usize, freed: u64) -> String {
    if ru() {
        format!(
            "В корзине {} · освободилось {}",
            plural_ru(n, ["файл", "файла", "файлов"]),
            size(freed)
        )
    } else {
        format!(
            "{} moved to the Recycle Bin · {} freed",
            plural_en(n, "file", "files"),
            size(freed)
        )
    }
}

// ---- In-game overlay ----
texts! {
    key_overlay: "Open or close the overlay", "Открыть или закрыть оверлей";
    overlay_idle: "Not recording", "Запись не идёт";
    overlay_recording: "Recording", "Идёт запись";
    overlay_buffer_off: "Buffer off", "Буфер выключен";
    overlay_start: "Start recording", "Начать запись";
    overlay_stop: "Stop recording", "Остановить запись";
    overlay_save_clip: "Save clip", "Сохранить клип";
    overlay_screenshot: "Screenshot", "Скриншот";
    overlay_saved: "Saved", "Сохранено";
    overlay_shot_saved: "Saved", "Сохранён";
    overlay_no_buffer: "buffer off", "буфер выключен";
    overlay_buffer_title: "Replay buffer", "Буфер повтора";
    overlay_source: "Recording source", "Что записываем";
    overlay_source_note: "Changing it restarts the buffer", "После смены буфер начнётся заново";
    overlay_source_locked: "Can be changed after recording stops",
        "Сменить можно после остановки записи";
    overlay_mic: "Microphone", "Микрофон";
    overlay_mic_off: "Microphone off: silence goes into the recording",
        "Микрофон выключен: в запись идёт тишина";
    overlay_mic_note: "Changing the microphone does not stop recording",
        "Смена микрофона не прерывает запись";
    overlay_clips: "Clips", "Клипы";
    overlay_open_app: "Open Kuroclip", "Открыть Kuroclip";
    overlay_show_rec: "Show “REC” while recording", "Показывать «REC» во время записи";
    overlay_show_toasts: "Show save notifications", "Показывать уведомления о сохранении";

    appearance: "Appearance", "Оформление";
    background: "Background picture", "Картинка на фоне";
    background_tip: "A picture behind the main window's panels. Without it the background stays dark.",
        "Картинка за панелями главного окна. Без неё фон остаётся тёмным.";
    background_picture: "Picture", "Картинка";
    background_built_in: "Default", "Стандартная";
    background_reset: "Back to the default picture", "Вернуть стандартную картинку";
    background_transparency: "Picture transparency", "Прозрачность картинки";
    background_failed: "Could not open the picture. PNG, JPG and WebP work",
        "Не удалось открыть картинку. Подойдут PNG, JPG и WebP";
    images: "Images", "Изображения";
    overlay_tip: "The overlay opens in a game with its own hotkey. Games in exclusive fullscreen do not show it: pick “Borderless window” in the game. The overlay never gets into recordings, clips or screenshots.",
        "Оверлей открывается в игре по своей клавише. В играх в эксклюзивном полноэкранном режиме его не видно — выберите в игре «Окно без рамки». В записи, клипах и скриншотах оверлея нет.";
    overlay_rec: "REC", "REC";
    overlay_clip_saved: "Clip saved", "Клип сохранён";
    overlay_shot_done: "Screenshot saved", "Скриншот сохранён";
    overlay_recording_saved: "Recording saved", "Запись сохранена";
}

/// "Window: Discord" in the overlay source list.
pub fn overlay_window(title: &str) -> String {
    format!("{}: {title}", window())
}

/// "Buffer: 2 min".
pub fn overlay_buffer(seconds: u32) -> String {
    format!("{}: {}", pick("Buffer", "Буфер"), buffer_length(seconds))
}

/// "last 2 min" under "Saved".
pub fn overlay_last(seconds: u32) -> String {
    format!("{} {}", pick("last", "последние"), buffer_length(seconds))
}

/// "34.2 of 50 GB" with a limit, "34.2 GB" without.
pub fn overlay_storage(used: u64, limit_gb: Option<u32>) -> String {
    let Some(limit) = limit_gb else {
        return size(used);
    };
    let of = pick("of", "из");
    let used = size(used);
    let gb_suffix = format!(" {}", gb());
    match used.strip_suffix(&gb_suffix) {
        Some(number) => format!("{number} {of} {limit} {}", gb()),
        None => format!("{used} {of} {limit} {}", gb()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ru_test<T>(f: impl FnOnce() -> T) -> T {
        with_lang(Lang::Russian, f)
    }

    fn en_test<T>(f: impl FnOnce() -> T) -> T {
        with_lang(Lang::English, f)
    }

    #[test]
    fn setting_resolves_to_a_language() {
        assert_eq!(resolve(Language::System, true), Lang::Russian);
        assert_eq!(resolve(Language::System, false), Lang::English);
        assert_eq!(resolve(Language::English, true), Lang::English);
        assert_eq!(resolve(Language::Russian, false), Lang::Russian);
    }

    #[test]
    fn texts_follow_the_language() {
        assert_eq!(en_test(nav_library), "Library");
        assert_eq!(ru_test(nav_library), "Библиотека");
        assert_eq!(en_test(|| language_option(Language::Russian)), "Русский");
        assert_eq!(ru_test(|| language_option(Language::English)), "English");
        assert_eq!(
            ru_test(|| language_option(Language::System)),
            "Как в Windows"
        );
    }

    #[test]
    fn buffer_label_uses_short_lengths() {
        ru_test(|| {
            assert_eq!(overlay_buffer(120), "Буфер: 2 мин");
            assert_eq!(overlay_buffer(30), "Буфер: 30 с");
            assert_eq!(overlay_buffer(900), "Буфер: 15 мин");
            assert_eq!(overlay_last(120), "последние 2 мин");
        });
        en_test(|| {
            assert_eq!(overlay_buffer(120), "Buffer: 2 min");
            assert_eq!(overlay_last(30), "last 30 s");
        });
    }

    #[test]
    fn storage_line_with_and_without_limit() {
        let used = (34.2 * 1024.0 * 1024.0 * 1024.0) as u64;
        ru_test(|| {
            assert_eq!(overlay_storage(used, Some(50)), "34,2 из 50 ГБ");
            assert_eq!(overlay_storage(used, None), "34,2 ГБ");
            assert_eq!(
                overlay_storage(7 * 1024 * 1024, Some(50)),
                "7,0 МБ из 50 ГБ"
            );
        });
        en_test(|| {
            assert_eq!(overlay_storage(used, Some(50)), "34.2 of 50 GB");
            assert_eq!(
                overlay_storage(7 * 1024 * 1024, Some(50)),
                "7.0 MB of 50 GB"
            );
        });
    }

    #[test]
    fn recording_time_format() {
        assert_eq!(recording_time(0), "0:00");
        assert_eq!(recording_time(42), "0:42");
        assert_eq!(recording_time(725), "12:05");
        assert_eq!(recording_time(3729), "1:02:09");
    }

    #[test]
    fn plural_forms() {
        let forms = ["клип", "клипа", "клипов"];
        assert_eq!(plural_ru(1, forms), "1 клип");
        assert_eq!(plural_ru(3, forms), "3 клипа");
        assert_eq!(plural_ru(5, forms), "5 клипов");
        assert_eq!(plural_ru(11, forms), "11 клипов");
        assert_eq!(plural_ru(21, forms), "21 клип");
        assert_eq!(plural_ru(112, forms), "112 клипов");
        assert_eq!(en_test(|| library_count(1, 2)), "1 clip and 2 screenshots");
    }

    #[test]
    fn sizes() {
        ru_test(|| {
            assert_eq!(size(4_300_000), "4,1 МБ");
            assert_eq!(size(105 * 1024 * 1024), "105 МБ");
            assert_eq!(size(1_700_000_000), "1,6 ГБ");
            assert_eq!(size(0), "0 МБ");
        });
        en_test(|| {
            assert_eq!(size(4_300_000), "4.1 MB");
            assert_eq!(size(1_700_000_000), "1.6 GB");
        });
    }

    #[test]
    fn durations() {
        assert_eq!(duration(42_000), "0:42");
        assert_eq!(duration(118_000), "1:58");
        assert_eq!(duration(3_723_000), "1:02:03");
    }

    fn at(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> chrono::DateTime<chrono::Local> {
        use chrono::TimeZone;
        chrono::Local.with_ymd_and_hms(y, mo, d, h, mi, 0).unwrap()
    }

    #[test]
    fn dates() {
        let now = at(2026, 12, 13, 22, 0);
        ru_test(|| {
            assert_eq!(when(now, at(2026, 12, 13, 21, 14)), "Сегодня, 21:14");
            assert_eq!(when(now, at(2026, 12, 12, 23, 47)), "Вчера, 23:47");
            assert_eq!(when(now, at(2026, 12, 11, 18, 20)), "11 декабря, 18:20");
            assert_eq!(
                when(now, at(2025, 12, 11, 18, 20)),
                "11 декабря 2025, 18:20"
            );
            assert_eq!(when(now, at(2026, 3, 1, 9, 5)), "1 марта, 09:05");
        });
        en_test(|| {
            assert_eq!(when(now, at(2026, 12, 13, 21, 14)), "Today, 21:14");
            assert_eq!(when(now, at(2026, 12, 11, 18, 20)), "Dec 11, 18:20");
            assert_eq!(when(now, at(2025, 12, 11, 18, 20)), "Dec 11, 2025, 18:20");
        });
    }

    #[test]
    fn buffer_lengths() {
        ru_test(|| {
            assert_eq!(buffer_length(30), "30 с");
            assert_eq!(buffer_length(120), "2 мин");
        });
        en_test(|| assert_eq!(buffer_length(120), "2 min"));
    }

    #[test]
    fn player_times() {
        assert_eq!(clock(65.9), "1:05");
        assert_eq!(clock(3723.0), "1:02:03");
        ru_test(|| {
            assert_eq!(clock_tenths(12.44), "0:12,4");
            assert_eq!(clock_tenths(75.0), "1:15,0");
            assert_eq!(speed_label(0.25), "0,25×");
            assert_eq!(speed_label(2.0), "2×");
            assert_eq!(limit_label(1000), "1 ГБ");
        });
        en_test(|| {
            assert_eq!(clock_tenths(12.44), "0:12.4");
            assert_eq!(speed_label(0.25), "0.25×");
            assert_eq!(limit_label(20), "20 MB");
        });
    }

    #[test]
    fn codec_tips() {
        ru_test(|| {
            assert!(codec_tip(&["AV1"], false).contains("AV1 недоступен:"));
            assert!(codec_tip(&["HEVC", "AV1"], true).contains("HEVC и AV1 недоступны"));
            assert!(codec_tip(&[], true).contains("через процессор"));
        });
        en_test(|| {
            assert!(codec_tip(&["HEVC", "AV1"], false).contains("HEVC and AV1 are not available"));
        });
    }

    #[test]
    fn cleaned_counts_files() {
        assert_eq!(
            ru_test(|| cleaned(3, 0)),
            "В корзине 3 файла · освободилось 0 МБ"
        );
        assert_eq!(
            en_test(|| cleaned(1, 0)),
            "1 file moved to the Recycle Bin · 0 MB freed"
        );
    }
}

texts! {
    update_title: "Update Kuroclip?", "Обновить Kuroclip?";
    update_start: "Update", "Обновить";
    update_no: "No", "Нет";
    update_hint: "Kuroclip will close and launch Setup after the download.", "После загрузки Kuroclip закроется и запустит установщик.";
    update_wait: "Stop recording to update.", "Чтобы обновить приложение, остановите запись.";
    update_progress: "Downloading installer", "Загрузка установщика";
    update_error: "Could not download, verify or launch Setup. Please try again.", "Не удалось скачать, проверить или запустить установщик. Попробуйте ещё раз.";
}
