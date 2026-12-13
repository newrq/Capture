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
pub const NOTHING_FOUND: &str = "Ничего не найдено";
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

/// Size in megabytes as text: "4,1 МБ", "105 МБ", "1,2 ГБ".
pub fn size(mb: f32) -> String {
    if mb >= 1000.0 {
        format!("{:.1} ГБ", mb / 1000.0).replace('.', ",")
    } else if mb < 10.0 {
        format!("{mb:.1} МБ").replace('.', ",")
    } else {
        format!("{} МБ", mb.round())
    }
}

pub fn disk_usage(used_mb: f32, limit_gb: u32) -> String {
    format!("Клипы занимают {} из {limit_gb} ГБ", size(used_mb))
}

pub fn storage_usage(used_mb: f32, limit_gb: u32) -> String {
    format!("Занято {} из {limit_gb} ГБ", size(used_mb))
}

pub fn buffer_estimate(mb: u32) -> String {
    format!("Около {} на диске", size(mb as f32))
}

pub fn buffer_length(seconds: u32) -> String {
    if seconds < 60 {
        format!("{seconds} с")
    } else {
        format!("{} мин", seconds / 60)
    }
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
        assert_eq!(size(4.1), "4,1 МБ");
        assert_eq!(size(105.0), "105 МБ");
        assert_eq!(size(1600.0), "1,6 ГБ");
    }

    #[test]
    fn buffer_lengths() {
        assert_eq!(buffer_length(30), "30 с");
        assert_eq!(buffer_length(120), "2 мин");
    }
}
