//! The video thread: keeps a capture session on the chosen target and encodes at a fixed rate.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::time::{Duration, Instant};

use audio::now_100ns;
use capture::{
    CaptureError, Frame, Gpu, Session, Target, active_game, find_window, game_window, init_thread,
    read_bgra,
};
use encoder::{EncoderConfig, VideoEncoder};

use crate::clip::StreamInfo;
use crate::engine::Msg;
use crate::ring::VIDEO_STREAM;
use crate::{CaptureChoice, CaptureMethod, ReplayError};

/// How often the target is checked (active game changed, window closed or reopened).
const CHECK_EVERY: Duration = Duration::from_secs(1);
const STATS_EVERY: Duration = Duration::from_secs(30);

pub(crate) enum VideoCmd {
    Screenshot,
}

pub(crate) struct VideoJob {
    pub source: CaptureChoice,
    pub method: CaptureMethod,
    pub game_hint: Option<isize>,
    pub encoder: String,
    pub fps: u32,
    pub bitrate: u64,
    /// The shared clock's zero, 100 ns units.
    pub origin: i64,
    pub stop: Arc<AtomicBool>,
    pub commands: Receiver<VideoCmd>,
    pub out: Sender<Msg>,
}

/// Where to start: `None` while the chosen window is not open.
pub(crate) fn initial_target(choice: &CaptureChoice, game_hint: Option<isize>) -> Option<Target> {
    match choice {
        CaptureChoice::Monitor(id) => Some(Target::Monitor(id.clone())),
        CaptureChoice::Window { exe, title } => find_window(exe, title).map(Target::Window),
        CaptureChoice::ActiveGame => Some(
            active_game()
                .or_else(|| game_hint.and_then(game_window))
                .map(Target::Window)
                .unwrap_or_else(monitor_fallback),
        ),
    }
}

pub(crate) fn monitor_fallback() -> Target {
    Target::Monitor(None)
}

/// How a capture is started: the method and whether a game window means its monitor.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Opener {
    pub method: CaptureMethod,
    /// With DXGI and "active game": the game's monitor is duplicated, since DXGI cannot
    /// capture a single window. A chosen window keeps WGC.
    pub game_monitor: bool,
}

impl Opener {
    pub fn new(method: CaptureMethod, source: &CaptureChoice) -> Self {
        Self {
            method,
            game_monitor: *source == CaptureChoice::ActiveGame,
        }
    }

    /// What is actually captured for `target`: with DXGI a game window becomes its monitor.
    fn captured(&self, target: &Target) -> Target {
        match target {
            Target::Window(hwnd) if self.method == CaptureMethod::Dxgi && self.game_monitor => {
                Target::Monitor(capture::window_monitor(*hwnd))
            }
            other => other.clone(),
        }
    }

    /// Starts capturing `target`; an unplugged monitor falls back to the primary one.
    /// The flag tells that DXGI was asked for but did not work, so WGC runs instead.
    pub fn open(&self, gpu: &Arc<Gpu>, target: &Target) -> Result<(Session, bool), CaptureError> {
        match self.open_exactly(gpu, target) {
            Err(CaptureError::NoMonitor) => {
                tracing::warn!(?target, "monitor not found, recording the primary one");
                self.open_exactly(gpu, &monitor_fallback())
            }
            other => other,
        }
    }

    fn open_exactly(
        &self,
        gpu: &Arc<Gpu>,
        target: &Target,
    ) -> Result<(Session, bool), CaptureError> {
        let mut fell_back = false;
        if self.method == CaptureMethod::Dxgi
            && let Target::Monitor(id) = self.captured(target)
        {
            match Session::start_duplication(Arc::clone(gpu), id.as_deref()) {
                Ok(session) => return Ok((session, false)),
                Err(CaptureError::NoMonitor) => return Err(CaptureError::NoMonitor),
                Err(err) => {
                    tracing::warn!(error = %err, "graphics card capture is not available, using Windows capture");
                    fell_back = true;
                }
            }
        }
        Session::start(Arc::clone(gpu), target).map(|session| (session, fell_back))
    }
}

pub(crate) fn run(job: VideoJob) {
    let out = job.out.clone();
    if let Err(err) = run_inner(job) {
        tracing::error!(error = %err, "video capture stopped");
        let _ = out.send(Msg::VideoFailed(err));
    }
}

struct Capture {
    gpu: Arc<Gpu>,
    opener: Opener,
    session: Option<Session>,
    target: Option<Target>,
    /// The UI was told that DXGI does not work here; once per engine is enough.
    told_fallback: bool,
    out: Sender<Msg>,
}

impl Capture {
    /// Starts capturing `target`; an unplugged monitor falls back to the primary one.
    fn switch(&mut self, target: Target) {
        // Another game on the same monitor: the running duplication already shows it.
        if let (Some(session), Some(current)) = (&self.session, &self.target)
            && session.is_duplication()
            && !session.is_closed()
            && self.opener.captured(current) == self.opener.captured(&target)
        {
            self.target = Some(target);
            return;
        }
        self.session = None;
        match self.opener.open(&self.gpu, &target) {
            Ok((session, fell_back)) => {
                if fell_back && !self.told_fallback {
                    self.told_fallback = true;
                    let _ = self.out.send(Msg::DuplicationUnavailable);
                }
                self.session = Some(session);
                self.target = Some(target);
            }
            Err(err) => {
                tracing::warn!(?target, error = %err, "cannot capture the target");
                self.target = None;
            }
        }
    }

    fn closed(&self) -> bool {
        self.session.as_ref().is_none_or(Session::is_closed)
    }

    /// Follows the target: the game in front, a reopened window, a replugged monitor.
    fn check(&mut self, choice: &CaptureChoice) {
        match choice {
            CaptureChoice::ActiveGame => {
                if let Some(game) = active_game().map(Target::Window) {
                    if self.target.as_ref() != Some(&game) || self.closed() {
                        tracing::info!("recording the game in front");
                        self.switch(game);
                    }
                } else if self.closed() {
                    self.switch(monitor_fallback());
                }
            }
            CaptureChoice::Window { exe, title } => {
                if self.closed()
                    && let Some(hwnd) = find_window(exe, title)
                {
                    self.switch(Target::Window(hwnd));
                }
            }
            CaptureChoice::Monitor(id) => {
                if self.closed() {
                    self.switch(Target::Monitor(id.clone()));
                }
            }
        }
    }
}

fn run_inner(job: VideoJob) -> Result<(), ReplayError> {
    init_thread();
    let gpu = Arc::new(Gpu::new()?);
    let mut cap = Capture {
        gpu: Arc::clone(&gpu),
        opener: Opener::new(job.method, &job.source),
        session: None,
        target: None,
        told_fallback: false,
        out: job.out.clone(),
    };

    // A chosen window that is not open yet: wait for it.
    let mut waited = false;
    while cap.session.is_none() {
        if job.stop.load(Ordering::Relaxed) {
            return Ok(());
        }
        match initial_target(&job.source, job.game_hint) {
            Some(target) => cap.switch(target),
            None if !waited => {
                waited = true;
                let _ = job.out.send(Msg::WaitingForWindow);
            }
            None => {}
        }
        if cap.session.is_none() {
            answer_screenshots(&job, None, &gpu);
            std::thread::sleep(Duration::from_millis(500));
        }
    }

    let (width, height) = match (&job.source, &cap.session) {
        (CaptureChoice::Window { .. }, Some(session)) => session.size(),
        _ => capture::monitors()
            .first()
            .map(|m| (m.width, m.height))
            .or_else(|| cap.session.as_ref().map(Session::size))
            .unwrap_or((1920, 1080)),
    };
    let mut encoder = VideoEncoder::new(
        Arc::clone(&gpu),
        &EncoderConfig {
            name: job.encoder.clone(),
            width,
            height,
            fps: job.fps,
            bitrate: job.bitrate,
        },
    )?;
    let _ = job.out.send(Msg::VideoReady {
        stream: StreamInfo {
            parameters: encoder.parameters(),
            time_base: encoder.time_base(),
            title: "Video",
            default: true,
        },
        width,
        height,
        gpu_frames: encoder.is_gpu(),
    });

    let fps = i64::from(job.fps.max(1));
    let mut last_pts = -1i64;
    let mut last_frame: Option<Frame> = None;
    let mut last_check = Instant::now();
    let mut stats = Stats::new();
    let mut send = |packet| {
        let _ = job.out.send(Msg::Packet(VIDEO_STREAM, packet));
    };
    while !job.stop.load(Ordering::Relaxed) {
        if last_check.elapsed() >= CHECK_EVERY {
            last_check = Instant::now();
            cap.check(&job.source);
        }
        if let Some(frame) = cap.session.as_ref().and_then(Session::latest) {
            last_frame = Some(frame);
        }
        answer_screenshots(&job, last_frame.as_ref(), &gpu);

        let now = now_100ns() - job.origin;
        let pts = now * fps / 10_000_000;
        if pts <= last_pts {
            let next = (last_pts + 1) * 10_000_000 / fps;
            let wait = (next - now).clamp(0, 10_000_000);
            std::thread::sleep(Duration::from_nanos(wait as u64 * 100));
            continue;
        }
        if last_pts >= 0 && pts > last_pts + 1 {
            stats.dropped += (pts - last_pts - 1) as u64;
        }
        last_pts = pts;
        let Some(frame) = &last_frame else { continue };
        let started = Instant::now();
        encoder.encode(frame, pts)?;
        encoder.receive(&mut send);
        stats.frame(started.elapsed(), &job.encoder);
    }
    encoder.finish(&mut send)?;
    Ok(())
}

fn answer_screenshots(job: &VideoJob, frame: Option<&Frame>, gpu: &Gpu) {
    loop {
        match job.commands.try_recv() {
            Ok(VideoCmd::Screenshot) => {
                let msg = match frame.map(|f| read_bgra(gpu, f)) {
                    Some(Ok(picture)) => Msg::Shot(picture),
                    Some(Err(err)) => Msg::ShotFailed(err.into()),
                    None => Msg::ShotFailed(ReplayError::NoWindow),
                };
                let _ = job.out.send(msg);
            }
            Err(TryRecvError::Empty | TryRecvError::Disconnected) => return,
        }
    }
}

/// Encoder timing, logged now and then (the load measurement of phase 4).
struct Stats {
    since: Instant,
    frames: u64,
    dropped: u64,
    busy: Duration,
    worst: Duration,
}

impl Stats {
    fn new() -> Self {
        Self {
            since: Instant::now(),
            frames: 0,
            dropped: 0,
            busy: Duration::ZERO,
            worst: Duration::ZERO,
        }
    }

    fn frame(&mut self, took: Duration, encoder: &str) {
        self.frames += 1;
        self.busy += took;
        self.worst = self.worst.max(took);
        let elapsed = self.since.elapsed();
        if elapsed >= STATS_EVERY {
            tracing::info!(
                encoder,
                fps = format!("{:.1}", self.frames as f64 / elapsed.as_secs_f64()),
                dropped = self.dropped,
                avg_ms = format!(
                    "{:.2}",
                    self.busy.as_secs_f64() * 1000.0 / self.frames.max(1) as f64
                ),
                worst_ms = format!("{:.2}", self.worst.as_secs_f64() * 1000.0),
                "video encoding"
            );
            *self = Self::new();
        }
    }
}
