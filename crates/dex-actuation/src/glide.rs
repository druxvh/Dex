//! Moves the pointer the way a hand does, so that the user can follow it.

use std::thread;
use std::time::{Duration, Instant};

use dex_core::kill::GrabDetector;
use dex_core::settings::PointerSpeed;
use enigo::{Coordinate, Mouse};

use crate::ActuationError;
use crate::input::refused;

/// Time between two steps. Displays show 60 to 120 of them a second.
const STEP: Duration = Duration::from_millis(8);
/// A shorter way than this, in points, is not worth an animation.
const SHORT: f64 = 3.0;

/// Returns how long the pointer takes from one place to another. At normal speed, even the longest
/// way and the click at the end of it take less than 0.4 seconds.
pub(crate) fn duration(from: (i32, i32), to: (i32, i32), speed: PointerSpeed) -> Duration {
    let distance = f64::from(to.0 - from.0).hypot(f64::from(to.1 - from.1));
    if distance < SHORT {
        return Duration::ZERO;
    }
    let normal = (0.11 + distance * 0.000_22).clamp(0.14, 0.34);
    Duration::from_secs_f64(match speed {
        PointerSpeed::Fast => normal / 2.0,
        PointerSpeed::Normal => normal,
        PointerSpeed::Slow => normal * 2.0,
    })
}

/// Moves the pointer. Calls `check` right before each step and stops at once if it fails, or if
/// the user takes the mouse.
pub(crate) fn glide<M: Mouse>(
    mouse: &mut M,
    from: (i32, i32),
    to: (i32, i32),
    duration: Duration,
    check: impl Fn() -> Result<(), ActuationError>,
) -> Result<(), ActuationError> {
    let mut grab = GrabDetector::new(from);
    let start = Instant::now();
    loop {
        // Goes by the clock, so that a slow step does not make the whole way longer.
        let time = if duration.is_zero() {
            1.0
        } else {
            (start.elapsed().as_secs_f64() / duration.as_secs_f64()).min(1.0)
        };
        let next = if time < 1.0 { between(from, to, ease(time)) } else { to };
        check()?;
        mouse.move_mouse(next.0, next.1, Coordinate::Abs).map_err(refused)?;
        if time >= 1.0 {
            return Ok(());
        }
        grab.moved_to(next);
        thread::sleep(STEP);
        if grab.is_grabbed(mouse.location().map_err(refused)?) {
            return Err(ActuationError::TakenOver);
        }
    }
}

/// The path of least jerk, which is how people move their hands. The overlay uses the same
/// formula, in `ui/src/overlay/Hands.tsx`.
fn ease(time: f64) -> f64 {
    time.powi(3) * (10.0 - 15.0 * time + 6.0 * time.powi(2))
}

fn between(from: (i32, i32), to: (i32, i32), progress: f64) -> (i32, i32) {
    let along = |from: i32, to: i32| {
        #[expect(clippy::cast_possible_truncation, reason = "stays between two i32 values")]
        let position = (f64::from(from) + f64::from(to - from) * progress).round() as i32;
        position
    };
    (along(from.0, to.0), along(from.1, to.1))
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use enigo::{Axis, Button, Direction, InputResult};

    use super::*;

    /// Remembers where it was put. A hand on it pushes it by `push` after every step.
    #[derive(Default)]
    struct FakeMouse {
        steps: Vec<(i32, i32)>,
        push: i32,
    }

    impl Mouse for FakeMouse {
        fn button(&mut self, _: Button, _: Direction) -> InputResult<()> {
            panic!("gliding never clicks")
        }

        fn move_mouse(&mut self, x: i32, y: i32, _: Coordinate) -> InputResult<()> {
            self.steps.push((x, y));
            Ok(())
        }

        fn scroll(&mut self, _: i32, _: Axis) -> InputResult<()> {
            panic!("gliding never scrolls")
        }

        fn main_display(&self) -> InputResult<(i32, i32)> {
            Ok((1440, 900))
        }

        fn location(&self) -> InputResult<(i32, i32)> {
            let (x, y) = self.steps.last().copied().unwrap_or_default();
            Ok((x, y + self.push))
        }
    }

    const FROM: (i32, i32) = (100, 100);
    const TO: (i32, i32) = (900, 500);

    fn duration(from: (i32, i32), to: (i32, i32)) -> Duration {
        super::duration(from, to, PointerSpeed::Normal)
    }

    #[test]
    fn the_longest_way_and_its_click_stay_under_the_limit_at_normal_speed() {
        let across = |speed| super::duration((0, 0), (5_120, 2_880), speed);
        let normal = across(PointerSpeed::Normal);
        assert!(normal + crate::input::SETTLE + STEP < Duration::from_millis(400), "{normal:?}");
        assert_eq!(across(PointerSpeed::Fast) * 2, normal);
        assert_eq!(across(PointerSpeed::Slow), normal * 2);
    }

    #[test]
    fn arrives_on_time_and_never_turns_back() {
        let mut mouse = FakeMouse::default();
        let start = Instant::now();
        glide(&mut mouse, FROM, TO, duration(FROM, TO), || Ok(())).unwrap();
        assert!(start.elapsed() < Duration::from_millis(600), "{:?}", start.elapsed());
        assert_eq!(mouse.steps.last(), Some(&TO));
        assert!(mouse.steps.len() > 5, "visible on the way: {:?}", mouse.steps);
        assert!(mouse.steps.is_sorted());
    }

    #[test]
    fn a_kill_switch_stops_it_halfway() {
        let mut mouse = FakeMouse::default();
        let looks = Cell::new(0);
        let check = || {
            looks.set(looks.get() + 1);
            if looks.get() > 3 { Err(ActuationError::Cancelled) } else { Ok(()) }
        };
        let result = glide(&mut mouse, FROM, TO, duration(FROM, TO), check);
        assert_eq!(result, Err(ActuationError::Cancelled));
        assert_eq!(mouse.steps.len(), 3, "nothing moves after the kill switch");
    }

    #[test]
    fn a_hand_on_the_mouse_stops_it_halfway() {
        let mut mouse = FakeMouse { push: 6, ..FakeMouse::default() };
        let result = glide(&mut mouse, FROM, TO, duration(FROM, TO), || Ok(()));
        assert_eq!(result, Err(ActuationError::TakenOver));
        assert_ne!(mouse.steps.last(), Some(&TO));
    }

    #[test]
    fn a_pointer_that_is_already_there_does_not_wait() {
        assert_eq!(duration(TO, TO), Duration::ZERO);
        assert!(duration((0, 0), (9_000, 9_000)) < Duration::from_millis(400));
    }
}
