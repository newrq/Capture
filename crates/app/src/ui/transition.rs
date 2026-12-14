//! A veil that hides a region, lets its content change, then shows it again.

use std::time::Duration;

use iced::time::Instant;

use super::anim::{ease_in_cubic, ease_out_cubic};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Idle,
    /// The veil grows over the old content.
    Covering,
    /// The new content is in place; the veil fades away.
    Revealing,
}

pub struct Transition<T> {
    shown: T,
    target: T,
    phase: Phase,
    started: Instant,
    cover: Duration,
    reveal: Duration,
    /// The value replaced by the last swap, until `tick` reports it.
    swapped: Option<T>,
    /// The value being left behind, until the transition settles.
    from: Option<T>,
}

impl<T: Clone + PartialEq> Transition<T> {
    pub fn new(value: T, cover: Duration, reveal: Duration) -> Self {
        Self {
            shown: value.clone(),
            target: value,
            phase: Phase::Idle,
            started: Instant::now(),
            cover,
            reveal,
            swapped: None,
            from: None,
        }
    }

    /// Heads for `target`; a running transition changes course without starting over.
    pub fn go(&mut self, target: T, now: Instant) {
        if target == self.target {
            return;
        }
        self.target = target;
        match self.phase {
            Phase::Idle | Phase::Revealing => {
                let veil = self.veil(now);
                self.phase = Phase::Covering;
                // Start the cover where the veil is now: ease_in(q) == veil.
                self.started = now
                    .checked_sub(self.cover.mul_f32(veil.cbrt()))
                    .unwrap_or(now);
            }
            Phase::Covering if self.target == self.shown => {
                // Back to what is on screen: no swap needed, just lift the veil.
                let veil = self.veil(now);
                self.phase = Phase::Revealing;
                self.started = now
                    .checked_sub(self.reveal.mul_f32(1.0 - (1.0 - veil).cbrt()))
                    .unwrap_or(now);
            }
            Phase::Covering => {}
        }
        self.tick_phases(now);
    }

    /// Advances the phases; returns the value that stopped being shown, once, after a swap.
    pub fn tick(&mut self, now: Instant) -> Option<T> {
        self.tick_phases(now);
        self.swapped.take()
    }

    fn tick_phases(&mut self, now: Instant) {
        if self.phase == Phase::Covering
            && now.saturating_duration_since(self.started) >= self.cover
        {
            let old = std::mem::replace(&mut self.shown, self.target.clone());
            self.from = Some(old.clone());
            self.swapped = Some(old);
            self.started += self.cover;
            self.phase = Phase::Revealing;
        }
        if self.phase == Phase::Revealing
            && now.saturating_duration_since(self.started) >= self.reveal
        {
            self.phase = Phase::Idle;
            self.from = None;
        }
    }

    pub fn shown(&self) -> &T {
        &self.shown
    }

    pub fn target(&self) -> &T {
        &self.target
    }

    /// What the last swap replaced, while its veil is still lifting.
    pub fn from(&self) -> Option<&T> {
        self.from.as_ref()
    }

    #[cfg(test)]
    pub fn phase(&self) -> Phase {
        self.phase
    }

    /// Veil opacity from 0 (content visible) to 1 (content hidden).
    pub fn veil(&self, now: Instant) -> f32 {
        match self.phase {
            Phase::Idle => 0.0,
            Phase::Covering => ease_in_cubic(progress(self.started, self.cover, now)),
            Phase::Revealing => 1.0 - ease_out_cubic(progress(self.started, self.reveal, now)),
        }
    }

    /// 1 when the new content starts to show, 0 once it settles.
    pub fn rise(&self, now: Instant) -> f32 {
        match self.phase {
            Phase::Revealing => self.veil(now),
            Phase::Idle | Phase::Covering => 0.0,
        }
    }

    pub fn is_animating(&self) -> bool {
        self.phase != Phase::Idle || self.swapped.is_some()
    }
}

fn progress(started: Instant, length: Duration, now: Instant) -> f32 {
    if length.is_zero() {
        return 1.0;
    }
    now.saturating_duration_since(started).as_secs_f32() / length.as_secs_f32()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn fx(start: &str) -> Transition<String> {
        Transition::new(
            start.to_owned(),
            Duration::from_millis(140),
            Duration::from_millis(260),
        )
    }

    fn at(base: Instant, ms: u64) -> Instant {
        base + Duration::from_millis(ms)
    }

    #[test]
    fn idle_go_same_is_noop() {
        let mut t = fx("a");
        let now = Instant::now();
        t.go("a".to_owned(), now);
        assert_eq!(t.phase(), Phase::Idle);
        assert!(!t.is_animating());
        assert_eq!(t.veil(now), 0.0);
    }

    #[test]
    fn cover_then_swap_then_reveal() {
        let mut t = fx("a");
        let now = Instant::now();
        t.go("b".to_owned(), now);
        assert_eq!(t.phase(), Phase::Covering);
        assert_eq!(t.shown(), "a");
        assert_eq!(t.tick(at(now, 70)), None);
        assert!(t.veil(at(now, 70)) > 0.0);
        assert_eq!(t.tick(at(now, 140)), Some("a".to_owned()));
        assert_eq!(t.shown(), "b");
        assert_eq!(t.phase(), Phase::Revealing);
        assert_eq!(t.veil(at(now, 140)), 1.0);
        assert_eq!(t.rise(at(now, 140)), 1.0);
        assert_eq!(t.tick(at(now, 400)), None);
        assert_eq!(t.phase(), Phase::Idle);
        assert_eq!(t.veil(at(now, 400)), 0.0);
        assert_eq!(t.rise(at(now, 400)), 0.0);
    }

    #[test]
    fn retarget_while_covering_keeps_one_cycle() {
        let mut t = fx("a");
        let now = Instant::now();
        t.go("b".to_owned(), now);
        t.go("c".to_owned(), at(now, 50));
        assert_eq!(t.tick(at(now, 140)), Some("a".to_owned()));
        assert_eq!(t.shown(), "c");
        assert_eq!(t.target(), "c");
        assert_eq!(t.tick(at(now, 400)), None);
        assert_eq!(t.phase(), Phase::Idle);
    }

    #[test]
    fn go_while_revealing_is_continuous() {
        let mut t = fx("a");
        let now = Instant::now();
        t.go("b".to_owned(), now);
        t.tick(at(now, 140));
        let then = at(now, 250);
        let before = t.veil(then);
        t.go("c".to_owned(), then);
        assert_eq!(t.phase(), Phase::Covering);
        assert!((t.veil(then) - before).abs() < 0.05);
    }

    #[test]
    fn from_is_kept_while_revealing() {
        let mut t = fx("a");
        let now = Instant::now();
        assert_eq!(t.from(), None);
        t.go("b".to_owned(), now);
        t.tick(at(now, 140));
        assert_eq!(t.from().map(String::as_str), Some("a"));
        t.tick(at(now, 400));
        assert_eq!(t.from(), None);
    }

    #[test]
    fn zero_durations_swap_immediately() {
        let mut t = Transition::new("a".to_owned(), Duration::ZERO, Duration::ZERO);
        let now = Instant::now();
        t.go("b".to_owned(), now);
        assert_eq!(t.shown(), "b");
        assert_eq!(t.tick(now), Some("a".to_owned()));
        assert_eq!(t.phase(), Phase::Idle);
        assert_eq!(t.veil(now), 0.0);
    }
}
