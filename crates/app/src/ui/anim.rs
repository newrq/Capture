//! Small helper around `iced::Animation<bool>` for many keyed transitions.

use std::collections::HashMap;
use std::hash::Hash;
use std::time::Duration;

use iced::Animation;
use iced::animation::Easing;
use iced::time::Instant;

/// Default transition: 380 ms, ease-out, close to the mockups' cubic-bezier(.2,.8,.2,1).
pub fn transition(state: bool) -> Animation<bool> {
    Animation::new(state)
        .duration(Duration::from_millis(380))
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
