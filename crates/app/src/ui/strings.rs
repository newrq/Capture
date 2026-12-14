//! Every user-facing text in one place, so a second language can be added later.

pub const APP_NAME: &str = "Capture";

// Sidebar
pub const NAV_LIBRARY: &str = "Библиотека";
pub const NAV_SETTINGS: &str = "Настройки";
pub const NAV_TAGS: &str = "Теги";
pub const DISK_TITLE: &str = "Место на диске";
pub const OPEN_CLIPS_FOLDER: &str = "Открыть папку клипов";
pub const SAVED_INSTANTLY: &str = "Изменения сохраняются сразу.";

// Library
pub const LIBRARY_TITLE: &str = "Библиотека";
pub const SEARCH_PLACEHOLDER: &str = "Поиск по названию";
pub const PREVIEW_SOUND_ON: &str = "Превью со звуком";
pub const PREVIEW_SOUND_OFF: &str = "Превью без звука";
pub const RECORD_START: &str = "Начать запись";
pub const RECORD_STOP: &str = "Остановить";
pub const SAVE_CLIP: &str = "Сохранить клип";
pub const FILTER_ALL: &str = "Все";
pub const FILTER_VIDEO: &str = "Видео";
pub const FILTER_SHOTS: &str = "Скриншоты";
pub const FILTER_FAV: &str = "Избранное";
pub const TAG_CHIP: &str = "Тег:";
pub const SORT_NEW: &str = "Сначала новые";
pub const SORT_OLD: &str = "Сначала старые";
pub const SORT_SIZE: &str = "По размеру";
pub const SORT_DURATION: &str = "По длительности";
pub const SCREENSHOT_BADGE: &str = "Скриншот";
pub const CLIP_SETTINGS: &str = "Настройки клипа";
pub const FIELD_TITLE: &str = "Название";
pub const FIELD_DESCRIPTION: &str = "Описание";
pub const DESCRIPTION_PLACEHOLDER: &str = "Что произошло в этом моменте";
pub const FIELD_TAGS: &str = "Теги";
pub const NEW_TAG_PLACEHOLDER: &str = "Новый тег и Enter";
pub const IN_FAVORITES: &str = "В избранном";
pub const SAVE: &str = "Сохранить";
pub const CANCEL: &str = "Отмена";
pub const ASK_TRASH: &str = "Переместить клип в корзину?";
pub const TO_TRASH: &str = "В корзину";
pub const UNDO: &str = "Вернуть";
pub const RESTORE_FAILED: &str = "Не удалось вернуть клип: его уже нет в корзине";
pub const TRASH_FAILED: &str = "Не удалось переместить клип в корзину";

pub fn trashed(title: &str) -> String {
    format!("«{title}» в корзине")
}

pub const BACK: &str = "Назад";
pub const COPY: &str = "Копировать";
pub const SHOW_IN_EXPLORER: &str = "Открыть в проводнике";
pub const DELETE: &str = "Удалить";
pub const COPIED: &str = "Скопировано — можно вставить в Discord";
pub const COPY_FAILED: &str = "Не удалось скопировать файл";

pub const EMPTY_TITLE: &str = "Клипов пока нет";

pub fn empty_hint(hotkey: &str) -> String {
    format!("Нажмите {hotkey} в игре, чтобы сохранить последние минуты")
}

pub const NOTHING_FOUND: &str = "Ничего не нашлось";
pub const NOTHING_FOUND_HINT: &str = "Попробуйте другое название или сбросьте фильтры.";
pub const RESET_FILTERS: &str = "Сбросить фильтры";

// Settings
pub const SETTINGS_TITLE: &str = "Настройки";
pub const TAB_SOUND: &str = "Звук";
pub const TAB_RECORDING: &str = "Запись";
pub const TAB_STORAGE: &str = "Хранилище";
pub const TAB_KEYS: &str = "Клавиши";
pub const TAB_GENERAL: &str = "Общие";

pub const MICROPHONE: &str = "Микрофон";
pub const DEVICE: &str = "Устройство";
pub const OUTPUT_DEVICE: &str = "Устройство вывода";
pub const DEFAULT_DEVICE: &str = "Стандартное устройство Windows";
pub const RECORD_VOLUME: &str = "Громкость записи";
pub const SIGNAL_LEVEL: &str = "Уровень сигнала";
pub const SYSTEM_SOUND: &str = "Звук игры и системы";

pub const NOISE: &str = "Шумоподавление микрофона";
pub const NOISE_TIP: &str = "Нейросеть RNNoise убирает из микрофона шум клавиатуры, вентилятора и гул. Обработка идёт до записи, поэтому убранный шум в клип не попадает.";
pub const NOISE_STRENGTH: &str = "Сила подавления";
pub const NOISE_STRENGTH_TIP: &str = "Насколько сильно убирать фоновый шум. Меньше: голос звучит естественнее, но часть шума остаётся. Смотрите на полосу «После шумоподавления» в паузах между словами.";
pub const NOISE_GATE: &str = "Порог голоса";
pub const NOISE_GATE_TIP: &str = "Если вероятность речи ниже порога, микрофон полностью молчит. Чем выше порог, тем строже. 0% выключает эту функцию. Порог отмечен белой чертой на полосе «Вероятность речи».";
pub const NOISE_RELEASE: &str = "Задержка отключения";
pub const NOISE_RELEASE_TIP: &str = "Сколько микрофон остаётся открытым после того, как вы замолчали. Нужна, чтобы не обрезались окончания слов.";
pub const LISTEN_SELF: &str = "Послушать себя";
pub const LIVE_RESULT: &str = "Результат вживую";
pub const BEFORE_PROCESSING: &str = "Без обработки";
pub const AFTER_PROCESSING: &str = "После шумоподавления";
pub const VOICE_PROBABILITY: &str = "Вероятность речи";
pub const THRESHOLD: &str = "порог";
pub const OFF: &str = "выкл.";

pub const BUFFER: &str = "Буфер повтора";
pub const BUFFER_TIP: &str = "Программа постоянно хранит последние минуты экрана. По горячей клавише они сохраняются в клип. Если выключить, сохранить момент задним числом не получится.";
pub const BUFFER_LENGTH: &str = "Сколько сохранять";
pub const BUFFER_CUSTOM: &str = "Своё";
pub const CUSTOM_VALUE: &str = "Своё значение";
pub const MINUTES_UP_TO_60: &str = "минут, до 60";
pub const WHAT_TO_RECORD: &str = "Что записывать";
pub const WHOLE_MONITOR: &str = "Весь монитор";
pub const ONE_WINDOW: &str = "Одно окно";
pub const MONITOR: &str = "Монитор";
pub const WINDOW: &str = "Окно";
pub const PRIMARY_MONITOR: &str = "Основной монитор";
pub const ACTIVE_GAME: &str = "Активная игра";
pub const ACTIVE_GAME_HINT: &str = "Игра на весь экран, которая сейчас открыта";
pub const REFRESH_WINDOWS: &str = "Обновить список";
pub const NO_WINDOWS: &str = "Открытых окон не найдено";

/// "Монитор 1, 1920×1080, основной".
pub fn monitor_label(index: usize, width: u32, height: u32, primary: bool) -> String {
    let main = if primary { ", основной" } else { "" };
    format!("Монитор {}, {width}×{height}{main}", index + 1)
}

pub fn window_not_running(title: &str) -> String {
    format!("{title} (не запущено)")
}
pub const VIDEO: &str = "Видео";
pub const CODEC: &str = "Кодек";
pub const CODEC_TIP: &str = "H.264 открывается везде. HEVC даёт ту же картинку при меньшем размере, но не все плееры его понимают. AV1 доступен не на всех видеокартах. Кодирует видеокарта, поэтому игра почти не теряет FPS.";
pub const FPS: &str = "Кадров в секунду";
pub const FPS_TIP: &str =
    "Для большинства игр хватает 60. 120 и 144 нужны для быстрых шутеров, но файлы будут больше.";
pub const QUALITY: &str = "Качество";
pub const QUALITY_TIP: &str = "Высокое: около 20 Мбит/с в 1080p, две минуты займут примерно 300 МБ. Среднее в два раза меньше.";
pub const QUALITY_LOW: &str = "Низкое";
pub const QUALITY_MEDIUM: &str = "Среднее";
pub const QUALITY_HIGH: &str = "Высокое";
pub const CONTAINER: &str = "Контейнер";
pub const CONTAINER_TIP: &str =
    "MP4 открывается везде. MKV не испортится, если игра или компьютер упадут во время записи.";

pub const FOLDERS: &str = "Папки";
pub const FOLDER_CLIPS: &str = "Клипы";
pub const FOLDER_SHOTS: &str = "Скриншоты";
pub const FOLDER_DISCORD: &str = "Экспорт для Discord";
pub const FOLDER_BUFFER: &str = "Временный буфер";
pub const CHANGE: &str = "Изменить";

pub fn reset_folder(default: &str) -> String {
    format!("Вернуть папку по умолчанию:\n{default}")
}
pub const LIMIT: &str = "Лимит места под клипы";
pub const LIMIT_TIP: &str = "Когда клипы займут больше лимита, покажем предупреждение и список старых клипов, которые можно удалить. Сами мы ничего не удаляем, избранные клипы в список не попадают.";
pub const NOT_MORE_THAN: &str = "Не больше";
pub const SHOT_FORMAT: &str = "Формат скриншотов";

pub const HOTKEYS: &str = "Горячие клавиши";
pub const KEY_SAVE_CLIP: &str = "Сохранить клип";
pub const KEY_RECORD: &str = "Начать или остановить запись";
pub const KEY_SCREENSHOT: &str = "Скриншот";
pub const PRESS_KEYS: &str = "Нажмите сочетание";
pub const RESET_DEFAULTS: &str = "Вернуть по умолчанию";

pub const AUTOSTART: &str = "Запускать вместе с Windows";
pub const AUTOSTART_TIP: &str = "Буфер начнёт работать сразу после входа в систему.";
pub const CLOSE_TO_TRAY: &str = "Сворачивать в трей при закрытии окна";
pub const CLOSE_TO_TRAY_TIP: &str = "Окно закроется, а программа продолжит записывать буфер в фоне. Выйти можно через значок в трее.";
pub const SAVE_SOUND: &str = "Звук при сохранении клипа";
pub const SAVE_NOTIFY: &str = "Уведомление Windows при сохранении";
pub const COPY_DISCORD: &str = "Копировать экспорт для Discord в буфер обмена";
pub const COPY_DISCORD_TIP: &str =
    "После экспорта файл сразу попадёт в буфер обмена: в Discord останется нажать Ctrl+V.";
pub const PREVIEW_SOUND: &str = "Превью в библиотеке со звуком";
pub const PREVIEW_SOUND_TIP: &str = "То же, что переключатель в шапке библиотеки.";

/// Picks the Russian plural form: `forms` = ["клип", "клипа", "клипов"].
pub fn plural(n: usize, forms: [&str; 3]) -> String {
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

pub fn library_count(videos: usize, shots: usize) -> String {
    format!(
        "{} и {}",
        plural(videos, ["клип", "клипа", "клипов"]),
        plural(shots, ["скриншот", "скриншота", "скриншотов"])
    )
}

const MIB: f64 = 1024.0 * 1024.0;
const GIB: f64 = 1024.0 * MIB;

/// File size as text: "4,1 МБ", "105 МБ", "1,6 ГБ".
pub fn size(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1000.0 * MIB {
        format!("{:.1} ГБ", b / GIB).replace('.', ",")
    } else if b > 0.0 && b < 10.0 * MIB {
        format!("{:.1} МБ", b / MIB).replace('.', ",")
    } else {
        format!("{} МБ", (b / MIB).round())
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

const MONTHS: [&str; 12] = [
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

/// When a clip was made, relative to now: "Сегодня, 21:14", "Вчера, 23:47", "11 декабря, 18:20".
pub fn when(now: chrono::DateTime<chrono::Local>, at: chrono::DateTime<chrono::Local>) -> String {
    use chrono::Datelike;
    let time = at.format("%H:%M");
    let (today, day) = (now.date_naive(), at.date_naive());
    if day == today {
        format!("{TODAY}, {time}")
    } else if today.pred_opt() == Some(day) {
        format!("{YESTERDAY}, {time}")
    } else {
        let month = MONTHS[day.month0() as usize];
        if day.year() == today.year() {
            format!("{} {month}, {time}", day.day())
        } else {
            format!("{} {month} {}, {time}", day.day(), day.year())
        }
    }
}

pub const TODAY: &str = "Сегодня";
pub const YESTERDAY: &str = "Вчера";

pub fn disk_usage(used: u64, limit_gb: u32) -> String {
    format!("Клипы занимают {} из {limit_gb} ГБ", size(used))
}

pub fn storage_usage(used: u64, limit_gb: u32) -> String {
    format!("Занято {} из {limit_gb} ГБ", size(used))
}

pub fn buffer_estimate(mb: u32) -> String {
    format!("Около {} на диске", size(u64::from(mb) * 1_000_000))
}

pub fn buffer_length(seconds: u32) -> String {
    if seconds < 60 {
        format!("{seconds} с")
    } else {
        format!("{} мин", seconds / 60)
    }
}

// ---- Settings that read the system (phase 2) ----

pub fn default_device(name: Option<&str>) -> String {
    match name {
        Some(name) => format!("По умолчанию — {name}"),
        None => DEFAULT_DEVICE.to_owned(),
    }
}
pub const DEVICE_MISSING: &str = "Устройство не найдено";
pub const DEVICE_LOADING: &str = "Ищем устройства…";
pub const DEVICE_MISSING_HINT: &str =
    "Выбранное устройство отключено. Пока пишем с устройства по умолчанию.";

/// Codec help text; `unavailable` are codecs this graphics card cannot encode.
pub fn codec_tip(unavailable: &[&str], software: bool) -> String {
    let mut tip = String::from(
        "H.264 открывается везде. HEVC даёт ту же картинку при меньшем размере, но не все плееры его понимают.",
    );
    match unavailable {
        [] => {}
        [one] => tip.push_str(&format!(
            " {one} недоступен: ваша видеокарта его не поддерживает."
        )),
        [rest @ .., last] => tip.push_str(&format!(
            " {} и {last} недоступны: ваша видеокарта их не поддерживает.",
            rest.join(", ")
        )),
    }
    tip.push_str(if software {
        " Видеокарта не кодирует видео, поэтому запись идёт через процессор и игра может терять FPS."
    } else {
        " Кодирует видеокарта, поэтому игра почти не теряет FPS."
    });
    tip
}

pub fn codec_unavailable(name: &str) -> String {
    format!("{name} недоступен на этой видеокарте. Выберите другой кодек.")
}

pub const FOLDER_NOT_WRITABLE: &str = "Нет доступа к этой папке. Выберите другую.";

// ---- Capture engine ----

/// File names of saved clips and screenshots start with these words.
pub const CLIP_PREFIX: &str = "Клип";
pub const SCREENSHOT_PREFIX: &str = "Скриншот";
pub const CLIP_SAVED: &str = "Клип сохранён";
pub const SCREENSHOT_SAVED: &str = "Скриншот сохранён";
pub const BUFFER_OFF: &str = "Буфер выключен. Включите его в настройках, чтобы сохранять клипы";
pub const BUFFER_STARTING: &str = "Буфер только запускается. Подождите пару секунд";
pub const NOTHING_TO_SAVE: &str = "В буфере пока ничего нет. Подождите пару секунд";
pub const CLIP_FAILED: &str = "Не удалось сохранить клип";
pub const SCREENSHOT_FAILED: &str = "Не удалось сделать скриншот";
pub const CAPTURE_FAILED: &str = "Не удалось начать запись экрана";
pub const AUDIO_FAILED: &str = "Звук не записывается: устройство недоступно";
pub const BUFFER_DISK_FAILED: &str =
    "Буфер не пишется на диск. Проверьте свободное место и папку буфера";
pub const WAITING_WINDOW: &str = "Окно не открыто. Запись начнётся, когда оно появится";
pub const RECORDING_LATER: &str = "Обычная запись появится в следующей версии";
pub const LISTEN_STOP: &str = "Остановить";
pub const BUFFER_ON_HDD: &str =
    "Папка буфера на жёстком диске (HDD). Буфер пишет на диск постоянно, лучше выбрать SSD.";

pub fn buffer_low_space(free: u64) -> String {
    format!(
        "На диске с буфером свободно {}. Этого мало для буфера.",
        size(free)
    )
}

pub fn key_duplicate(combo: &str, action: &str) -> String {
    format!("{combo} уже назначено на «{action}»")
}
pub const SWAP: &str = "Поменять местами";

pub fn key_reserved(combo: &str) -> String {
    format!("{combo} использует Windows. Выберите другое сочетание.")
}

pub fn key_needs_modifier(combo: &str) -> String {
    format!("{combo} сработает при наборе текста. Добавьте Ctrl или Alt.")
}

pub fn key_taken(combo: &str) -> String {
    format!("{combo} занято другой программой. Выберите другое сочетание.")
}

pub const LIMIT_NEAR: &str = "Место почти закончилось.";
pub const LIMIT_OVER: &str = "Клипы заняли больше лимита.";
pub const CLEAN: &str = "Очистить";
pub const CLEAN_TITLE: &str = "Очистить место";
pub const CLEAN_HINT: &str =
    "Самые старые файлы уже отмечены. Избранные мы не отмечаем, но их можно выбрать вручную.";
pub const CLEAN_EMPTY: &str = "В библиотеке пока нет файлов.";

pub fn clean_summary(used: u64, limit_gb: u32, freed: u64) -> String {
    format!(
        "Занято {} из {limit_gb} ГБ. Отмеченные файлы уйдут в корзину, освободится {}.",
        size(used),
        size(freed)
    )
}

pub fn clean_confirm(n: usize) -> String {
    format!("В корзину ({n})")
}

pub fn cleaned(n: usize, freed: u64) -> String {
    format!(
        "В корзине {} · освободилось {}",
        plural(n, ["файл", "файла", "файлов"]),
        size(freed)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plural_forms() {
        let forms = ["клип", "клипа", "клипов"];
        assert_eq!(plural(1, forms), "1 клип");
        assert_eq!(plural(3, forms), "3 клипа");
        assert_eq!(plural(5, forms), "5 клипов");
        assert_eq!(plural(11, forms), "11 клипов");
        assert_eq!(plural(21, forms), "21 клип");
        assert_eq!(plural(112, forms), "112 клипов");
    }

    #[test]
    fn sizes() {
        assert_eq!(size(4_300_000), "4,1 МБ");
        assert_eq!(size(105 * 1024 * 1024), "105 МБ");
        assert_eq!(size(1_700_000_000), "1,6 ГБ");
        assert_eq!(size(0), "0 МБ");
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
        assert_eq!(when(now, at(2026, 12, 13, 21, 14)), "Сегодня, 21:14");
        assert_eq!(when(now, at(2026, 12, 12, 23, 47)), "Вчера, 23:47");
        assert_eq!(when(now, at(2026, 12, 11, 18, 20)), "11 декабря, 18:20");
        assert_eq!(
            when(now, at(2025, 12, 11, 18, 20)),
            "11 декабря 2025, 18:20"
        );
        assert_eq!(when(now, at(2026, 3, 1, 9, 5)), "1 марта, 09:05");
    }

    #[test]
    fn buffer_lengths() {
        assert_eq!(buffer_length(30), "30 с");
        assert_eq!(buffer_length(120), "2 мин");
    }

    #[test]
    fn codec_tips() {
        assert!(codec_tip(&["AV1"], false).contains("AV1 недоступен:"));
        assert!(codec_tip(&["HEVC", "AV1"], true).contains("HEVC и AV1 недоступны"));
        assert!(codec_tip(&[], true).contains("через процессор"));
    }

    #[test]
    fn cleaned_counts_files() {
        assert_eq!(cleaned(3, 0), "В корзине 3 файла · освободилось 0 МБ");
    }
}
