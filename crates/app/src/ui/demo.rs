//! Sample clips for the phase 0 grid prototype. Phase 1 replaces them with the real library index.

use iced::Color;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Video,
    Screenshot,
}

#[derive(Debug, Clone)]
pub struct Clip {
    pub id: usize,
    pub kind: Kind,
    pub title: &'static str,
    pub when: &'static str,
    pub duration: &'static str,
    pub seconds: u32,
    pub mb: f32,
    pub tags: &'static [&'static str],
    pub favorite: bool,
    /// Two colors of the clip, used for the background glow.
    pub glow: [Color; 2],
    /// Vertical gradient stops that stand in for the thumbnail.
    pub thumb: Vec<(f32, Color)>,
}

pub const TAGS: [&str; 5] = ["клатч", "рейтинг", "с друзьями", "смешное", "для монтажа"];

const fn hex(v: u32) -> Color {
    Color::from_rgb8((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

pub fn clips() -> Vec<Clip> {
    use Kind::{Screenshot, Video};
    let clip = |id, kind, title, when, duration, seconds, mb, tags, favorite, glow, thumb| Clip {
        id,
        kind,
        title,
        when,
        duration,
        seconds,
        mb,
        tags,
        favorite,
        glow,
        thumb,
    };
    vec![
        clip(
            1,
            Video,
            "Эйс на точке B",
            "Сегодня, 21:14",
            "0:42",
            42,
            105.0,
            &["клатч", "рейтинг"],
            true,
            [hex(0xd98a4e), hex(0x2f6f8f)],
            vec![
                (0.0, hex(0x16293a)),
                (0.4, hex(0x4b3d4f)),
                (0.56, hex(0xd98a4e)),
                (0.57, hex(0x2a1d17)),
                (1.0, hex(0x0f0b09)),
            ],
        ),
        clip(
            2,
            Video,
            "Клатч один против трёх",
            "Сегодня, 20:51",
            "1:58",
            118,
            295.0,
            &["клатч", "с друзьями"],
            false,
            [hex(0xc04ad8), hex(0x3a2a9e)],
            vec![
                (0.0, hex(0x0b0f2a)),
                (0.55, hex(0x2b1a5e)),
                (0.82, hex(0x7a2a8c)),
                (1.0, hex(0x1a0b24)),
            ],
        ),
        clip(
            3,
            Video,
            "Финальный круг",
            "Сегодня, 19:30",
            "2:00",
            120,
            300.0,
            &["рейтинг"],
            true,
            [hex(0x7fa84a), hex(0x5c9bb8)],
            vec![
                (0.0, hex(0x9cc7d9)),
                (0.44, hex(0xd7e6c8)),
                (0.45, hex(0x5f7f3a)),
                (0.7, hex(0x2f4a1e)),
                (1.0, hex(0x18240f)),
            ],
        ),
        clip(
            4,
            Screenshot,
            "Закат над картой",
            "Сегодня, 19:02",
            "",
            0,
            4.1,
            &["для монтажа"],
            false,
            [hex(0xf39a6b), hex(0xb2567a)],
            vec![
                (0.0, hex(0x2a1f4d)),
                (0.45, hex(0xb2567a)),
                (0.62, hex(0xf39a6b)),
                (0.63, hex(0x3b2230)),
                (1.0, hex(0x160d14)),
            ],
        ),
        clip(
            5,
            Video,
            "Баг с физикой",
            "Вчера, 23:47",
            "0:31",
            31,
            78.0,
            &["смешное", "с друзьями"],
            false,
            [hex(0xe8a95a), hex(0xa8682e)],
            vec![
                (0.0, hex(0xf0c77a)),
                (0.5, hex(0xe8a95a)),
                (0.51, hex(0xb9773c)),
                (0.75, hex(0x8a5226)),
                (1.0, hex(0x4a2a12)),
            ],
        ),
        clip(
            6,
            Video,
            "Ночной рейд",
            "Вчера, 22:10",
            "1:12",
            72,
            180.0,
            &["с друзьями"],
            false,
            [hex(0x4f74b8), hex(0x1b3359)],
            vec![
                (0.0, hex(0x050914)),
                (0.55, hex(0x0e1e3d)),
                (0.62, hex(0x1b3359)),
                (0.63, hex(0x070b14)),
                (1.0, hex(0x02040a)),
            ],
        ),
        clip(
            7,
            Video,
            "Последний патрон",
            "Вчера, 21:05",
            "0:54",
            54,
            135.0,
            &["клатч"],
            true,
            [hex(0xc2492b), hex(0x7a2a16)],
            vec![
                (0.0, hex(0x2a0f0b)),
                (0.45, hex(0x6e2416)),
                (0.6, hex(0xb2442a)),
                (1.0, hex(0x301410)),
            ],
        ),
        clip(
            8,
            Video,
            "Гонка без тормозов",
            "11 декабря, 18:20",
            "1:30",
            90,
            225.0,
            &["смешное"],
            false,
            [hex(0x5fd0ef), hex(0x24485a)],
            vec![
                (0.0, hex(0x0f1a22)),
                (0.48, hex(0x24485a)),
                (0.5, hex(0x3a4146)),
                (1.0, hex(0x1c1f22)),
            ],
        ),
        clip(
            9,
            Video,
            "Босс со второй попытки",
            "10 декабря, 22:41",
            "2:00",
            120,
            300.0,
            &["для монтажа"],
            false,
            [hex(0xe0407e), hex(0x5a0e36)],
            vec![
                (0.0, hex(0x12060d)),
                (0.5, hex(0x7a1648)),
                (1.0, hex(0x12060d)),
            ],
        ),
        clip(
            10,
            Screenshot,
            "Новый скин",
            "10 декабря, 20:13",
            "",
            0,
            3.8,
            &[],
            false,
            [hex(0xd2aa46), hex(0x57502a)],
            vec![
                (0.0, hex(0x1f1d12)),
                (0.5, hex(0x57502a)),
                (1.0, hex(0x1a180e)),
            ],
        ),
    ]
}
