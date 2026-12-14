//! The playback thread: reads packets, decodes ahead, shows frames on time, feeds the speakers.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use audio::AudioPlayer;
use ffmpeg_next::format;
use ffmpeg_next::media::Type as Kind;

use crate::clock::Clock;
use crate::sound::{AudioTrack, RATE, Tempo, TrackBuf, mix};
use crate::tracks::Layout;
use crate::video::VideoTrack;
use crate::{Cmd, Info, Options, PlayerError, Shared, VideoFrame};

/// Decoded pictures kept ahead of the clock.
const FRAMES_AHEAD: usize = 6;
/// Audio decoded ahead of what was sent to the speakers.
const AUDIO_AHEAD: i64 = RATE / 2;
/// Sound queued in the device: 100 ms.
const DEVICE_LEAD: i64 = RATE / 10;
/// Audio this far behind the clock is skipped forward.
const RESYNC: i64 = RATE / 8;

pub(crate) fn run(path: &Path, options: Options, inbox: &Receiver<Cmd>, shared: &Shared) {
    match Engine::open(path, options) {
        Ok(mut engine) => {
            shared.status(|s| s.info = Some(engine.info.clone()));
            if let Err(err) = engine.run(inbox, shared) {
                tracing::warn!(error = %err, path = %path.display(), "playback stopped");
                shared.status(|s| s.error = Some(err.to_string()));
            }
        }
        Err(err) => {
            tracing::warn!(error = %err, path = %path.display(), "cannot open the clip");
            shared.status(|s| s.error = Some(err.to_string()));
        }
    }
}

struct Engine {
    input: format::context::Input,
    info: Info,
    options: Options,
    start: f64,
    video: VideoTrack,
    /// Game (or only) track first, then the microphone.
    audio: Vec<AudioTrack>,
    bufs: Vec<(TrackBuf, f32)>,
    frames: VecDeque<VideoFrame>,
    /// Time of the picture on screen.
    shown: Option<f64>,
    clock: Clock,
    eof: bool,
    /// After a seek: drop pictures before this time and show the first one after it.
    target: Option<f64>,
    autoplay: bool,
    speaker: Option<AudioPlayer>,
    /// Source position (samples) of the next sound sent to the speakers.
    out_pos: i64,
    tempo: Tempo,
    mixed: Vec<f32>,
    stretched: Vec<f32>,
    loop_range: Option<(f64, f64)>,
    ended: bool,
}

impl Engine {
    fn open(path: &Path, options: Options) -> Result<Self, PlayerError> {
        ::media::init()?;
        let input = format::input(path)?;
        let start = crate::file_start(&input);
        let stream = input
            .streams()
            .best(Kind::Video)
            .ok_or(PlayerError::NoVideo)?;
        let video = VideoTrack::new(&stream, start, options.max_width)?;
        let params = stream.parameters();
        // SAFETY: reading plain fields of valid codec parameters owned by the stream.
        let (width, height) = unsafe { ((*params.as_ptr()).width, (*params.as_ptr()).height) };
        // The real frame rate first: the average is skewed by the last frame of short files.
        let rate = Some(stream.rate())
            .filter(|r| r.numerator() > 0 && r.denominator() > 0 && f64::from(*r) <= 240.0)
            .unwrap_or_else(|| stream.avg_frame_rate());
        let fps = if rate.denominator() > 0 && rate.numerator() > 0 {
            f64::from(rate)
        } else {
            30.0
        };

        let layout = crate::tracks::layout_of(&input);
        let indices = match layout {
            Layout::NoAudio => vec![],
            Layout::Single(i) => vec![i],
            Layout::GameMic { game, mic } => vec![game, mic],
        };
        let mut audio = Vec::new();
        for index in indices {
            if let Some(stream) = input.stream(index) {
                match AudioTrack::new(&stream, start) {
                    Ok(track) => audio.push(track),
                    Err(err) => tracing::warn!(error = %err, "audio track cannot be decoded"),
                }
            }
        }
        let duration = if input.duration() > 0 {
            input.duration() as f64 / f64::from(ffmpeg_next::ffi::AV_TIME_BASE)
        } else {
            0.0
        };
        let gains = [options.game_gain, options.mic_gain];
        let bufs = audio
            .iter()
            .zip(gains)
            .map(|(_, gain)| (TrackBuf::new(0), gain))
            .collect();
        let speaker = if audio.is_empty() {
            None
        } else {
            AudioPlayer::open(None)
                .map_err(|err| tracing::warn!(error = %err, "no sound output"))
                .ok()
        };
        Ok(Self {
            info: Info {
                duration,
                width: width.max(0) as u32,
                height: height.max(0) as u32,
                fps,
                layout,
            },
            input,
            start,
            video,
            audio,
            bufs,
            frames: VecDeque::new(),
            shown: None,
            clock: Clock::new(0.0, Instant::now()),
            eof: false,
            target: Some(f64::MIN),
            autoplay: options.autoplay,
            options,
            speaker,
            out_pos: 0,
            tempo: Tempo::new(),
            mixed: Vec::new(),
            stretched: Vec::new(),
            loop_range: None,
            ended: false,
        })
    }

    fn run(&mut self, inbox: &Receiver<Cmd>, shared: &Shared) -> Result<(), PlayerError> {
        loop {
            loop {
                match inbox.try_recv() {
                    Ok(Cmd::Stop) | Err(TryRecvError::Disconnected) => return Ok(()),
                    Ok(cmd) => self.command(cmd, shared),
                    Err(TryRecvError::Empty) => break,
                }
            }
            let worked = self.decode_ahead()?;
            let now = Instant::now();
            self.show_frames(now, shared);
            self.feed_speakers(now);
            self.handle_end(now, shared);
            let position = self
                .clock
                .position(now)
                .clamp(0.0, self.info.duration.max(0.0));
            let (playing, ended) = (self.clock.running(), self.ended);
            shared.status(|s| {
                s.position = position;
                s.playing = playing;
                s.ended = ended;
            });
            if !worked {
                std::thread::sleep(Duration::from_millis(3));
            }
        }
    }

    fn command(&mut self, cmd: Cmd, shared: &Shared) {
        let now = Instant::now();
        match cmd {
            Cmd::Play => self.play(now),
            Cmd::Pause => self.pause(now),
            Cmd::Seek(t) => self.seek(t),
            Cmd::Step(direction) => self.step(direction, shared),
            Cmd::Speed(speed) => {
                self.clock.set_speed(speed, now);
                self.tempo.set_speed(self.clock.speed());
                self.reset_speakers();
            }
            Cmd::Gains(game, mic) => {
                for ((_, gain), value) in self.bufs.iter_mut().zip([game, mic]) {
                    *gain = value;
                }
            }
            Cmd::Loop(range) => {
                self.loop_range = range.filter(|(a, b)| b > a);
                if let Some((a, b)) = self.loop_range {
                    let pos = self.clock.position(now);
                    if pos < a || pos > b {
                        self.seek(a);
                    }
                }
            }
            Cmd::Stop => {}
        }
    }

    fn play(&mut self, now: Instant) {
        if self.ended {
            let from = self.loop_range.map_or(0.0, |(a, _)| a);
            self.seek(from);
        }
        self.clock.start(now);
        self.resync_audio(now);
    }

    fn pause(&mut self, now: Instant) {
        self.clock.stop(now);
        self.reset_speakers();
    }

    /// Jumps to `t` seconds; the picture there shows as soon as it is decoded.
    fn seek(&mut self, t: f64) {
        let end = (self.info.duration - 0.001).max(0.0);
        let t = t.clamp(0.0, end);
        let ts = ((t + self.start) * f64::from(ffmpeg_next::ffi::AV_TIME_BASE)) as i64;
        if let Err(err) = self.input.seek(ts, ..ts) {
            tracing::debug!(error = %err, "seek failed, reading from the current place");
        }
        self.video.flush();
        for track in &mut self.audio {
            track.flush();
        }
        let pos = (t * RATE as f64) as i64;
        for (buf, _) in &mut self.bufs {
            *buf = TrackBuf::new(pos);
        }
        self.frames.clear();
        self.eof = false;
        self.ended = false;
        self.target = Some(t);
        self.clock.set(t, Instant::now());
        self.out_pos = pos;
        self.reset_speakers();
    }

    fn step(&mut self, direction: i32, shared: &Shared) {
        let now = Instant::now();
        self.pause(now);
        let current = self.shown.unwrap_or(0.0);
        let frame = 1.0 / self.info.fps.max(1.0);
        if direction < 0 {
            self.seek(current - frame);
            return;
        }
        // Decode until the next picture is there (a few packets at most).
        for _ in 0..200 {
            if self.frames.iter().any(|f| f.time > current + 1e-6) || self.eof {
                break;
            }
            if self.read_packet().is_err() {
                break;
            }
        }
        while let Some(f) = self.frames.pop_front() {
            if f.time > current + 1e-6 {
                self.clock.set(f.time, now);
                self.shown = Some(f.time);
                shared.publish(Arc::new(f));
                break;
            }
        }
    }

    fn audio_ahead(&self) -> i64 {
        self.bufs
            .iter()
            .filter(|(b, _)| !b.ended)
            .map(|(b, _)| b.buffered())
            .min()
            .unwrap_or(i64::MAX)
    }

    /// Reads one packet when pictures or sound run low. `true` when it did some work.
    fn decode_ahead(&mut self) -> Result<bool, PlayerError> {
        if self.eof {
            return Ok(false);
        }
        let need = self.frames.len() < FRAMES_AHEAD || self.audio_ahead() < AUDIO_AHEAD;
        let room = self.frames.len() < FRAMES_AHEAD * 8 && self.audio_ahead() < AUDIO_AHEAD * 8;
        if !(need && room) {
            return Ok(false);
        }
        self.read_packet()?;
        Ok(true)
    }

    fn read_packet(&mut self) -> Result<(), PlayerError> {
        let next = self.input.packets().next().map(|(s, p)| (s.index(), p));
        match next {
            Some((index, packet)) => {
                if index == self.video.index {
                    self.video.send(&packet);
                    while let Some(frame) = self.video.receive() {
                        self.frames.push_back(frame);
                    }
                } else if let Some(k) = self.audio.iter().position(|t| t.index == index) {
                    let buf = &mut self.bufs[k].0;
                    self.audio[k].send(&packet);
                    self.audio[k].receive(&mut |samples, pos| buf.push(samples, pos));
                }
            }
            None => {
                self.eof = true;
                self.video.send_eof();
                while let Some(frame) = self.video.receive() {
                    self.frames.push_back(frame);
                }
                for (k, track) in self.audio.iter_mut().enumerate() {
                    track.send_eof();
                    let buf = &mut self.bufs[k].0;
                    track.receive(&mut |samples, pos| buf.push(samples, pos));
                    buf.ended = true;
                }
            }
        }
        Ok(())
    }

    fn show_frames(&mut self, now: Instant, shared: &Shared) {
        if let Some(target) = self.target {
            let half = 0.5 / self.info.fps.max(1.0);
            while self
                .frames
                .front()
                .is_some_and(|f| f.time < target - half && self.frames.len() > 1)
            {
                self.frames.pop_front();
            }
            let ready = self
                .frames
                .front()
                .is_some_and(|f| f.time >= target - half || self.eof);
            if ready && let Some(f) = self.frames.pop_front() {
                self.target = None;
                self.shown = Some(f.time);
                if target > f64::MIN {
                    self.clock.set(target.max(0.0), now);
                }
                shared.publish(Arc::new(f));
                if self.autoplay {
                    self.autoplay = false;
                    self.clock.start(Instant::now());
                    self.resync_audio(Instant::now());
                }
            }
            return;
        }
        let pos = self.clock.position(now);
        let mut latest = None;
        while self.frames.front().is_some_and(|f| f.time <= pos) {
            latest = self.frames.pop_front();
        }
        if let Some(f) = latest {
            self.shown = Some(f.time);
            shared.publish(Arc::new(f));
        }
    }

    fn reset_speakers(&mut self) {
        if let Some(speaker) = self.speaker.as_mut()
            && let Err(err) = speaker.reset()
        {
            tracing::debug!(error = %err, "cannot reset the sound output");
        }
        self.tempo.reset();
    }

    /// Lines the sound up with the clock (after play, speed change or falling behind).
    fn resync_audio(&mut self, now: Instant) {
        let expected = (self.clock.position(now) * RATE as f64) as i64;
        if expected > self.out_pos {
            for (buf, _) in &mut self.bufs {
                buf.skip_to(expected);
            }
            self.out_pos = expected;
        }
        self.reset_speakers();
    }

    fn feed_speakers(&mut self, now: Instant) {
        let Some(speaker) = self.speaker.as_mut() else {
            return;
        };
        if !self.clock.running() || self.target.is_some() {
            return;
        }
        let speed = self.clock.speed();
        let expected = (self.clock.position(now) * RATE as f64) as i64;
        let lead = self.out_pos - expected;
        if lead < -RESYNC {
            self.resync_audio(now);
            return;
        }
        let max_lead = (DEVICE_LEAD as f64 * speed) as i64;
        if lead >= max_lead || speaker.queued().unwrap_or(0) as i64 >= DEVICE_LEAD * 2 {
            return;
        }
        let want = ((max_lead - lead).max(0) as usize).min(4096);
        let n = mix(&mut self.bufs, want, &mut self.mixed);
        if n == 0 {
            return;
        }
        self.out_pos += n as i64;
        self.tempo.process(&self.mixed, &mut self.stretched);
        if let Some(speaker) = self.speaker.as_mut()
            && let Err(err) = speaker.write(&self.stretched)
        {
            tracing::debug!(error = %err, "sound output failed");
        }
    }

    fn handle_end(&mut self, now: Instant, shared: &Shared) {
        let pos = self.clock.position(now);
        if let Some((a, b)) = self.loop_range
            && self.clock.running()
            && pos >= b
        {
            self.seek(a);
            self.clock.start(Instant::now());
            return;
        }
        let drained = self.eof && self.frames.is_empty() && self.target.is_none();
        if drained && self.clock.running() && pos >= self.info.duration - 0.05 {
            if self.options.repeat {
                self.seek(0.0);
                self.clock.start(Instant::now());
            } else {
                self.clock.stop(now);
                self.clock.set(self.info.duration, now);
                self.ended = true;
                self.reset_speakers();
                shared.status(|s| s.ended = true);
            }
        }
    }
}
