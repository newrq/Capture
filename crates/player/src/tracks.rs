//! Which audio streams to play.

/// The audio of a file as the player uses it (stream indices in the file).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    NoAudio,
    /// One track for everything.
    Single(usize),
    /// Our clips: separate game and microphone tracks (the mix track is not played).
    GameMic {
        game: usize,
        mic: usize,
    },
}

impl Layout {
    pub fn has_mic(self) -> bool {
        matches!(self, Self::GameMic { .. })
    }
}

/// Picks tracks from `(stream index, name, is default)` of every audio stream.
pub fn pick_tracks(streams: &[(usize, String, bool)]) -> Layout {
    let named = |wanted: &str| {
        streams
            .iter()
            .find(|(_, name, _)| name.eq_ignore_ascii_case(wanted))
            .map(|(i, _, _)| *i)
    };
    if let (Some(game), Some(mic)) = (named("Game"), named("Microphone")) {
        return Layout::GameMic { game, mic };
    }
    streams
        .iter()
        .find(|(_, _, default)| *default)
        .or(streams.first())
        .map_or(Layout::NoAudio, |(i, _, _)| Layout::Single(*i))
}

/// The audio layout of an open file.
pub fn layout_of(input: &ffmpeg_next::format::context::Input) -> Layout {
    use ffmpeg_next::format::stream::Disposition;
    use ffmpeg_next::media::Type;

    let streams: Vec<(usize, String, bool)> = input
        .streams()
        .filter(|s| s.parameters().medium() == Type::Audio)
        .map(|s| {
            let meta = s.metadata();
            let name = meta
                .get("title")
                .or_else(|| meta.get("handler_name"))
                .unwrap_or("")
                .trim()
                .to_owned();
            (
                s.index(),
                name,
                s.disposition().contains(Disposition::DEFAULT),
            )
        })
        .collect();
    pick_tracks(&streams)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(i: usize, name: &str, default: bool) -> (usize, String, bool) {
        (i, name.into(), default)
    }

    #[test]
    fn our_clips_play_game_and_mic() {
        let streams = [
            s(1, "Mix", true),
            s(2, "Game", false),
            s(3, "Microphone", false),
        ];
        assert_eq!(pick_tracks(&streams), Layout::GameMic { game: 2, mic: 3 });
    }

    #[test]
    fn other_files_play_the_default_track() {
        let streams = [s(1, "English", false), s(2, "Commentary", true)];
        assert_eq!(pick_tracks(&streams), Layout::Single(2));
        assert_eq!(pick_tracks(&[s(4, "", false)]), Layout::Single(4));
        assert_eq!(pick_tracks(&[]), Layout::NoAudio);
    }
}
