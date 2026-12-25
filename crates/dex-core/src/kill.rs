//! The kill switch: one call cancels everything queued or running.

use std::collections::VecDeque;
use std::hash::{BuildHasher as _, RandomState};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tokio::sync::watch;

/// Cancels every action issued before the moment it is triggered.
///
/// Every request carries the current [`Generation`], and every action carries that of the
/// request that caused it. Triggering starts a new generation, which makes all earlier
/// actions stale at once: those waiting in a channel, and those the agent sent before it
/// learned that it was cancelled.
///
/// The first generation is random. A remote agent may still be working on a request from
/// before the app was restarted, and must not hit a number that is in use again.
#[derive(Debug, Clone)]
pub struct KillSwitch {
    current: watch::Sender<u64>,
}

/// The period between two kill-switch triggers.
///
/// Later ones are greater, as long as they come from the same switch.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Generation(u64);

impl Default for KillSwitch {
    fn default() -> Self {
        // Half the range is left for counting up.
        Self { current: watch::Sender::new(RandomState::new().hash_one(()) >> 1) }
    }
}

impl KillSwitch {
    /// Returns the generation to stamp on a new request.
    #[must_use]
    pub fn generation(&self) -> Generation {
        Generation(*self.current.borrow())
    }

    /// Cancels all work from the current and earlier generations, and returns the new one.
    #[expect(clippy::must_use_candidate, reason = "most callers only want the effect")]
    pub fn trigger(&self) -> Generation {
        self.current.send_modify(|generation| *generation += 1);
        self.generation()
    }

    /// Does the same, but only if nothing was cancelled since `generation`.
    ///
    /// Whoever asks to stop may have been overtaken. What the new generation is used for must not
    /// outlive a stop that came first.
    #[must_use]
    pub fn renew(&self, generation: Generation) -> Option<Generation> {
        let mut renewed = None;
        self.current.send_if_modified(|now| {
            if *now == generation.0 {
                *now += 1;
                renewed = Some(Generation(*now));
            }
            renewed.is_some()
        });
        renewed
    }

    /// Returns whether work stamped with `generation` must no longer run.
    #[must_use]
    pub fn is_stale(&self, generation: Generation) -> bool {
        self.generation() != generation
    }

    /// Completes once `generation` has been cancelled.
    ///
    /// Cancel safe: it holds no state between polls.
    pub async fn cancelled(&self, generation: Generation) {
        // The sender lives in `self`, so the channel cannot close while we wait.
        let _ = self.current.subscribe().wait_for(|now| *now != generation.0).await;
    }
}

/// Two Escape presses this close together trigger the kill switch.
const DOUBLE_PRESS: Duration = Duration::from_millis(400);

/// Pointer travel, in points, that counts as the user taking over rather than jitter.
const OVERRIDE_DISTANCE: f64 = 24.0;

/// Recognises the user's "stop" gestures from raw input samples.
#[derive(Debug, Default)]
pub struct OverrideDetector {
    escape_down: bool,
    last_escape: Option<Instant>,
}

impl OverrideDetector {
    /// Feeds the current state of the Escape key. Returns `true` on a double press.
    pub fn escape(&mut self, down: bool, now: Instant) -> bool {
        let pressed = down && !self.escape_down;
        self.escape_down = down;
        if !pressed {
            return false;
        }
        let double = self.last_escape.is_some_and(|last| now.duration_since(last) <= DOUBLE_PRESS);
        // Reset after a hit so that a third press does not count as another double.
        self.last_escape = (!double).then_some(now);
        double
    }

    /// Returns whether the pointer is far from where Dex last put it.
    #[must_use]
    pub fn pointer_moved(expected: (i32, i32), actual: (i32, i32)) -> bool {
        let dx = f64::from(actual.0) - f64::from(expected.0);
        let dy = f64::from(actual.1) - f64::from(expected.1);
        dx.hypot(dy) > OVERRIDE_DISTANCE
    }
}

/// Notices the user grabbing the mouse while Dex is moving it.
///
/// Dex puts the pointer somewhere else every few milliseconds, which undoes most of what the
/// user does. A single look therefore says little, and it is the sum that counts.
#[derive(Debug)]
pub struct GrabDetector {
    /// Where Dex put the pointer lately. The system may be a few steps behind.
    trail: VecDeque<(i32, i32)>,
    /// How far the user has pushed the pointer off its way in total.
    push: (f64, f64),
}

impl GrabDetector {
    /// Steps the system may lag behind.
    const LAG: usize = 4;

    /// Starts watching a movement from `position`.
    #[must_use]
    pub fn new(position: (i32, i32)) -> Self {
        Self { trail: VecDeque::from([position]), push: (0.0, 0.0) }
    }

    /// Records where Dex put the pointer.
    pub fn moved_to(&mut self, position: (i32, i32)) {
        if self.trail.len() == Self::LAG {
            self.trail.pop_front();
        }
        self.trail.push_back(position);
    }

    /// Feeds where the pointer really is. Returns whether the user has taken over.
    pub fn is_grabbed(&mut self, actual: (i32, i32)) -> bool {
        let offset = |from: &(i32, i32)| {
            (f64::from(actual.0) - f64::from(from.0), f64::from(actual.1) - f64::from(from.1))
        };
        let nearest = self
            .trail
            .iter()
            .map(offset)
            .min_by(|a, b| a.0.hypot(a.1).total_cmp(&b.0.hypot(b.1)))
            .unwrap_or_default();
        self.push = (self.push.0 + nearest.0, self.push.1 + nearest.1);
        self.push.0.hypot(self.push.1) > OVERRIDE_DISTANCE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hand_on_the_mouse_is_noticed_although_dex_keeps_moving_it() {
        let glide = |push: fn(i32) -> i32| {
            let mut grab = GrabDetector::new((0, 0));
            (1..30).any(|step| {
                grab.moved_to((step * 40, 0));
                // The system is two steps behind.
                grab.is_grabbed(((step - 2).max(0) * 40, push(step)))
            })
        };
        assert!(!glide(|_| 0), "lagging behind is not a grab");
        assert!(!glide(|step| step % 2 * 2 - 1), "neither is a trembling hand");
        assert!(glide(|_| 3), "3 points in every step are one");
    }

    #[tokio::test]
    async fn triggering_cancels_queued_work_but_not_later_work() {
        let kill = KillSwitch::default();
        let before = kill.generation();
        kill.trigger();
        assert!(kill.is_stale(before));
        assert!(!kill.is_stale(kill.generation()));
        // Must resolve immediately even though the trigger came first.
        kill.cancelled(before).await;
    }

    #[test]
    fn another_run_of_the_app_does_not_reuse_generations() {
        let [before, now] = [KillSwitch::default(), KillSwitch::default()];
        let old: Vec<_> = (0..100).map(|_| before.trigger()).collect();
        for _ in 0..100 {
            now.trigger();
            assert!(old.iter().all(|generation| now.is_stale(*generation)));
        }
    }

    #[test]
    fn only_a_quick_double_escape_counts() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut detector = OverrideDetector::default();

        assert!(!detector.escape(true, at(0)));
        assert!(!detector.escape(true, at(100)), "holding the key is one press");
        assert!(!detector.escape(false, at(150)));
        assert!(detector.escape(true, at(300)));
        assert!(!detector.escape(false, at(350)));
        assert!(!detector.escape(true, at(400)), "a third press starts over");
        assert!(!detector.escape(false, at(450)));
        assert!(!detector.escape(true, at(2_000)), "too slow");
    }

    #[test]
    fn pointer_jitter_is_not_an_override() {
        assert!(!OverrideDetector::pointer_moved((100, 100), (104, 97)));
        assert!(OverrideDetector::pointer_moved((100, 100), (160, 100)));
    }
}
