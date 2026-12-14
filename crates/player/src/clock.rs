//! The playback clock: position from wall time, speed and pauses.

use std::time::Instant;

/// Where playback is. Audio follows this clock, not the other way round.
#[derive(Debug, Clone, Copy)]
pub struct Clock {
    /// Position when `since` was taken.
    base: f64,
    since: Instant,
    speed: f64,
    running: bool,
}

impl Clock {
    pub fn new(position: f64, now: Instant) -> Self {
        Self {
            base: position,
            since: now,
            speed: 1.0,
            running: false,
        }
    }

    pub fn position(&self, now: Instant) -> f64 {
        if self.running {
            self.base + now.saturating_duration_since(self.since).as_secs_f64() * self.speed
        } else {
            self.base
        }
    }

    pub fn running(&self) -> bool {
        self.running
    }

    pub fn speed(&self) -> f64 {
        self.speed
    }

    pub fn set(&mut self, position: f64, now: Instant) {
        self.base = position;
        self.since = now;
    }

    pub fn start(&mut self, now: Instant) {
        if !self.running {
            self.since = now;
            self.running = true;
        }
    }

    pub fn stop(&mut self, now: Instant) {
        if self.running {
            self.base = self.position(now);
            self.running = false;
        }
    }

    pub fn set_speed(&mut self, speed: f64, now: Instant) {
        self.base = self.position(now);
        self.since = now;
        self.speed = speed.clamp(0.1, 4.0);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn runs_at_its_speed_and_stops() {
        let t0 = Instant::now();
        let mut clock = Clock::new(1.0, t0);
        assert_eq!(clock.position(t0 + Duration::from_secs(5)), 1.0);
        clock.start(t0);
        assert!((clock.position(t0 + Duration::from_secs(2)) - 3.0).abs() < 1e-9);
        clock.set_speed(0.5, t0 + Duration::from_secs(2));
        assert!((clock.position(t0 + Duration::from_secs(4)) - 4.0).abs() < 1e-9);
        clock.stop(t0 + Duration::from_secs(4));
        assert!((clock.position(t0 + Duration::from_secs(9)) - 4.0).abs() < 1e-9);
        clock.set(10.0, t0);
        clock.start(t0 + Duration::from_secs(9));
        assert!((clock.position(t0 + Duration::from_secs(10)) - 10.5).abs() < 1e-9);
    }
}
