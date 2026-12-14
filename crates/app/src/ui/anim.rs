//! Small helper around `iced::Animation<bool>` for many keyed transitions.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use iced::Animation;
use iced::animation::Easing;
use iced::time::Instant;

/// Windows asked for no animations: every duration becomes zero.
static REDUCED: AtomicBool = AtomicBool::new(false);

pub fn set_reduced_motion(on: bool) {
    REDUCED.store(on, Ordering::Relaxed);
}

pub fn reduced_motion() -> bool {
    REDUCED.load(Ordering::Relaxed)
}

/// A duration in milliseconds; zero when motion is reduced.
pub fn ms(millis: u64) -> Duration {
    if reduced_motion() {
        Duration::ZERO
    } else {
        Duration::from_millis(millis)
    }
}

/// Starts slow, ends fast: for things leaving.
pub fn ease_in_cubic(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * t
}

/// Starts fast, settles slowly: for things arriving.
pub fn ease_out_cubic(t: f32) -> f32 {
    let t = 1.0 - t.clamp(0.0, 1.0);
    1.0 - t * t * t
}

/// Default transition: 380 ms, ease-out, close to the mockups' cubic-bezier(.2,.8,.2,1).
pub fn transition(state: bool) -> Animation<bool> {
    timed(state, ms(380))
}

fn timed(state: bool, duration: Duration) -> Animation<bool> {
    Animation::new(state)
        .duration(duration)
        .easing(Easing::EaseOutCubic)
}

pub struct Anims<K> {
    map: HashMap<K, Animation<bool>>,
}

impl<K: Hash + Eq + Copy> Anims<K> {
    pub fn new() -> Self {
        Self {
            map: HashMap::new(),
        }
    }

    /// Moves `key` towards `on`, starting from wherever it is now.
    pub fn set(&mut self, key: K, on: bool, now: Instant) {
        let anim = self.map.entry(key).or_insert_with(|| transition(!on));
        if anim.value() != on {
            anim.go_mut(on, now);
        }
    }

    /// Plays `key` from the opposite state to `on`, whatever it was before.
    pub fn play(&mut self, key: K, on: bool, now: Instant, duration: Duration) {
        let mut anim = timed(!on, duration);
        anim.go_mut(on, now);
        self.map.insert(key, anim);
    }

    /// Like `set`, but this key now takes `duration` (already passed through `ms`).
    pub fn set_timed(&mut self, key: K, on: bool, now: Instant, duration: Duration) {
        let anim = self.map.entry(key).or_insert_with(|| timed(!on, duration));
        // A new duration rescales a running animation and makes it jump: an interrupted
        // one reverses with the duration it has.
        if !anim.is_animating(now) {
            *anim = anim.clone().duration(duration);
        }
        if anim.value() != on {
            anim.go_mut(on, now);
        }
    }

    /// Progress of `key` from 0 (off) to 1 (on). Keys never set report `fallback`.
    pub fn t(&self, key: K, fallback: bool, now: Instant) -> f32 {
        match self.map.get(&key) {
            Some(anim) => anim.interpolate(0.0, 1.0, now),
            None => f32::from(u8::from(fallback)),
        }
    }

    pub fn is_animating(&self, now: Instant) -> bool {
        self.map.values().any(|anim| anim.is_animating(now))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unset_key_uses_fallback() {
        let anims: Anims<u8> = Anims::new();
        let now = Instant::now();
        assert_eq!(anims.t(1, true, now), 1.0);
        assert_eq!(anims.t(1, false, now), 0.0);
    }

    #[test]
    fn ms_is_zero_when_reduced() {
        assert_eq!(ms(260), Duration::from_millis(260));
        set_reduced_motion(true);
        let reduced = ms(260);
        set_reduced_motion(false);
        assert_eq!(reduced, Duration::ZERO);
    }

    #[test]
    fn easing_ends() {
        assert_eq!(ease_in_cubic(0.0), 0.0);
        assert_eq!(ease_in_cubic(1.0), 1.0);
        assert_eq!(ease_out_cubic(0.0), 0.0);
        assert_eq!(ease_out_cubic(1.0), 1.0);
        assert!(ease_out_cubic(0.5) > 0.5);
        assert!(ease_in_cubic(0.5) < 0.5);
        assert_eq!(ease_out_cubic(2.0), 1.0);
        assert_eq!(ease_in_cubic(-1.0), 0.0);
    }

    #[test]
    fn set_timed_uses_duration() {
        let mut anims = Anims::new();
        let start = Instant::now();
        anims.set_timed(3u8, true, start, Duration::from_millis(300));
        assert!(anims.is_animating(start + Duration::from_millis(200)));
        assert!(!anims.is_animating(start + Duration::from_millis(301)));
        assert_eq!(anims.t(3, false, start + Duration::from_millis(301)), 1.0);
    }

    #[test]
    fn close_mid_open_starts_from_current_t() {
        let mut anims = Anims::new();
        let start = Instant::now();
        anims.set_timed(5u8, true, start, Duration::from_millis(300));
        let mid = start + Duration::from_millis(100);
        let before = anims.t(5, false, mid);
        anims.set_timed(5, false, mid, Duration::from_millis(200));
        assert!((anims.t(5, false, mid) - before).abs() < 0.02);
        // An interrupted opening reverses at the opening speed, so it is done within 300 ms.
        assert_eq!(anims.t(5, true, mid + Duration::from_millis(301)), 0.0);
    }

    #[test]
    fn transition_ends_at_target() {
        let mut anims = Anims::new();
        let start = Instant::now();
        anims.set(7u8, true, start);
        assert!(anims.is_animating(start));
        let later = start + Duration::from_secs(1);
        assert!(!anims.is_animating(later));
        assert_eq!(anims.t(7, false, later), 1.0);
    }
}
