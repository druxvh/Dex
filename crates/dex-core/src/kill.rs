//! The kill switch: one call cancels everything queued or running.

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
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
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

#[cfg(test)]
mod tests {
    use super::*;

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
