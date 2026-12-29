//! Turns the mouse wheel evenly, in steps so small that a page glides.
//!
//! The steps go straight to one window. So the pointer stays free, and the page goes on while the
//! user does something in another window.

#[cfg(not(target_os = "macos"))]
pub(crate) use fallback::{Wheel, pointer};
#[cfg(target_os = "macos")]
pub(crate) use macos::{Wheel, pointer};

use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use dex_core::kill::{Generation, KillSwitch};

/// Where the steps go.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[cfg_attr(not(target_os = "macos"), expect(dead_code, reason = "nothing turns there"))]
pub(crate) struct Aim {
    pub(crate) process: i32,
    /// The number that the system has given to the window.
    pub(crate) window: i64,
    /// A place in the main column of the page, on the desktop.
    pub(crate) at: (f64, f64),
    /// The upper left corner of the window.
    pub(crate) corner: (f64, f64),
}

/// What can change while it turns.
#[derive(Debug, Clone)]
#[cfg_attr(not(target_os = "macos"), expect(dead_code, reason = "nothing turns there"))]
pub(crate) struct Controls {
    pub(crate) aim: Aim,
    /// Points per second. More than 0 goes to the end, and 0 stands still.
    pub(crate) speed: Arc<AtomicI32>,
    /// The steps go to whatever is under the pointer, because the window did not take them.
    pub(crate) at_pointer: Arc<AtomicBool>,
    pub(crate) kill: KillSwitch,
    /// The stamp of whoever wanted this last.
    pub(crate) generation: Arc<Mutex<Generation>>,
}

impl Controls {
    /// Returns the points to turn by now, if any. This is asked right before each of them, so nothing
    /// turns any more once Dex was stopped.
    #[cfg_attr(not(target_os = "macos"), expect(dead_code, reason = "nothing turns there"))]
    fn step(&self, carry: &mut i32) -> Option<i32> {
        let step = due(carry, self.speed.load(Ordering::Relaxed));
        let generation = *self.generation.lock().unwrap_or_else(PoisonError::into_inner);
        (step != 0 && !self.kill.is_stale(generation)).then_some(step)
    }
}

/// How often the user has touched the mouse and the keyboard, as far as the system has counted.
/// What Dex does itself is not part of it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Touches {
    pub(crate) scrolls: u32,
    pub(crate) presses: u32,
    pub(crate) keys: u32,
}

/// Points in a second are spread over that many looks at the clock.
const TICKS: i32 = 120;

/// Returns the whole points that are due now. The system takes no smaller steps, so the rest is
/// carried over to the next time.
const fn due(carry: &mut i32, speed: i32) -> i32 {
    *carry += speed;
    let step = *carry / TICKS;
    *carry %= TICKS;
    step
}

#[cfg(target_os = "macos")]
#[expect(unsafe_code, reason = "the event and timer APIs are C interfaces")]
mod macos {
    use std::cell::Cell;
    use std::ffi::c_void;
    use std::ptr;
    use std::sync::atomic::Ordering;

    use block2::RcBlock;
    use dispatch2::{
        _dispatch_source_type_timer, DispatchObject as _, DispatchQoS, DispatchQueue,
        DispatchQueueAttr, DispatchRetained, DispatchSource, DispatchTime,
        dispatch_source_timer_flags_t,
    };
    use objc2::rc::Retained;
    use objc2::runtime::{NSObjectProtocol, ProtocolObject};
    use objc2_core_foundation::CGPoint;
    use objc2_core_graphics::{
        CGEvent, CGEventField, CGEventFlags, CGEventSource, CGEventSourceStateID,
        CGEventTapLocation, CGEventType, CGScrollEventUnit,
    };
    use objc2_foundation::{NSActivityOptions, NSProcessInfo, ns_string};

    use super::{Aim, Controls, TICKS, Touches};

    /// The fields that say which window an event is for. Only the last two have a name.
    const WINDOW_FIELDS: [u32; 3] = [51, 91, 92];

    impl Touches {
        /// Counts from when the computer was started.
        pub(crate) fn now() -> Self {
            let state = CGEventSourceStateID::HIDSystemState;
            let count = |kind| CGEventSource::counter_for_event_type(state, kind);
            Self {
                scrolls: count(CGEventType::ScrollWheel),
                presses: count(CGEventType::LeftMouseDown)
                    .wrapping_add(count(CGEventType::RightMouseDown)),
                keys: count(CGEventType::KeyDown),
            }
        }
    }

    /// Returns where the pointer is on the desktop.
    pub(crate) fn pointer() -> Option<(f64, f64)> {
        let event = CGEvent::new(None)?;
        let at = CGEvent::location(Some(&event));
        Some((at.x, at.y))
    }

    /// Tells an event where in its window it is.
    type SetWindowLocation = unsafe extern "C" fn(&CGEvent, CGPoint);

    /// Returns the function for that. It has no documentation, but `WebKit` tests with it and other
    /// applications scroll with it. An application drops an event for its window without that.
    fn set_window_location() -> Option<SetWindowLocation> {
        // SAFETY: the name ends with a zero, and the search looks at everything that is loaded.
        let found =
            unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"CGEventSetWindowLocation".as_ptr()) };
        // SAFETY: the function of that name takes an event and a point, and returns nothing.
        (!found.is_null())
            .then(|| unsafe { std::mem::transmute::<*mut c_void, SetWindowLocation>(found) })
    }

    /// Turns until it is dropped.
    #[derive(Debug)]
    pub(crate) struct Wheel {
        timer: DispatchRetained<DispatchSource>,
        queue: DispatchRetained<DispatchQueue>,
        /// Keeps the display on: nobody touches anything meanwhile.
        awake: Retained<ProtocolObject<dyn NSObjectProtocol>>,
    }

    // SAFETY: timers and queues can be used and released on any thread, and so can the token of an
    // activity, which nobody but `drop` touches.
    unsafe impl Send for Wheel {}

    impl Wheel {
        /// Begins to turn, as `controls` say at each moment. Returns `None` if the system refuses.
        pub(crate) fn start(controls: Controls) -> Option<Self> {
            let source = CGEventSource::new(CGEventSourceStateID::Private)?;
            // Otherwise the system ignores the user for a moment after each step.
            CGEventSource::set_local_events_suppression_interval(Some(&source), 0.0);
            let (locate, carry) = (set_window_location(), Cell::new(0));
            let tick = RcBlock::new(move || {
                let mut left = carry.get();
                let step = controls.step(&mut left);
                carry.set(left);
                let Some(step) = step else { return };
                let locate = locate.filter(|_| !controls.at_pointer.load(Ordering::Relaxed));
                turn(&source, step, controls.aim, locate);
            });

            let kind = DispatchQueueAttr::with_qos_class(
                DispatchQueueAttr::SERIAL,
                DispatchQoS::UserInteractive,
                0,
            );
            let queue = DispatchQueue::new("dex-scroll", Some(&kind));
            // Without this the system moves the ticks around to save power.
            let strict =
                usize::try_from(dispatch_source_timer_flags_t::DISPATCH_TIMER_STRICT.0).ok()?;
            // SAFETY: the type is that of a timer, which takes this flag and no handle.
            let timer = unsafe {
                let kind = ptr::from_ref(&_dispatch_source_type_timer).cast_mut();
                DispatchSource::new(kind, 0, strict, Some(&queue))
            };
            // SAFETY: the timer keeps a copy of the block, which only ever runs on one serial queue.
            // What is in it may move there: the source and the controls are used nowhere else.
            unsafe { timer.set_event_handler_with_block(RcBlock::as_ptr(&tick)) };
            timer.set_timer(
                DispatchTime::NOW,
                1_000_000_000 / u64::from(TICKS.unsigned_abs()),
                200_000,
            );
            timer.activate();
            let options =
                NSActivityOptions::UserInitiated | NSActivityOptions::IdleDisplaySleepDisabled;
            let awake = NSProcessInfo::processInfo()
                .beginActivityWithOptions_reason(options, ns_string!("Scrolling"));
            Some(Self { timer, queue, awake })
        }
    }

    impl Drop for Wheel {
        fn drop(&mut self) {
            self.timer.cancel();
            self.queue.exec_sync(|| {}); // a tick that has begun is over after this
            // SAFETY: the token comes from `start`.
            unsafe { NSProcessInfo::processInfo().endActivity(&self.awake) };
        }
    }

    /// Scrolls by some points. More than 0 goes to the end, whatever the user has chosen for their
    /// own mouse.
    fn turn(source: &CGEventSource, step: i32, aim: Aim, locate: Option<SetWindowLocation>) {
        let event = CGEvent::new_scroll_wheel_event2(
            Some(source),
            CGScrollEventUnit::Pixel,
            1,
            -step,
            0,
            0,
        );
        let Some(event) = event else { return };
        // A key that the user holds would make it zoom.
        CGEvent::set_flags(Some(&event), CGEventFlags(0));
        let Some(locate) = locate else {
            // Giving it a place would take the pointer there.
            return CGEvent::post(CGEventTapLocation::SessionEventTap, Some(&event));
        };
        let point = |(x, y)| CGPoint { x, y };
        CGEvent::set_location(Some(&event), point(aim.at));
        let inside = point((aim.at.0 - aim.corner.0, aim.at.1 - aim.corner.1));
        // SAFETY: the event is valid, and the point is a plain value.
        unsafe { locate(&event, inside) };
        for field in WINDOW_FIELDS {
            CGEvent::set_integer_value_field(Some(&event), CGEventField(field), aim.window);
        }
        CGEvent::post_to_pid(aim.process, Some(&event));
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_system_can_do_what_this_needs() {
            assert!(set_window_location().is_some());
            assert_eq!(Touches::now().keys, Touches::now().keys);
        }
    }
}

#[cfg(not(target_os = "macos"))]
mod fallback {
    use super::{Controls, Touches};

    impl Touches {
        pub(crate) const fn now() -> Self {
            Self { scrolls: 0, presses: 0, keys: 0 }
        }
    }

    pub(crate) const fn pointer() -> Option<(f64, f64)> {
        None
    }

    #[derive(Debug)]
    pub(crate) struct Wheel;

    impl Wheel {
        pub(crate) fn start(_controls: Controls) -> Option<Self> {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_point_comes_and_all_at_the_same_distance() {
        for speed in [10, 15, 20, 30, 40, 60, 120, 240, -30, -240] {
            let mut carry = 0;
            let steps: Vec<i32> = (0..TICKS * 3).map(|_| due(&mut carry, speed)).collect();
            assert_eq!(steps.iter().sum::<i32>(), speed * 3, "{speed}");
            let at: Vec<usize> = steps
                .iter()
                .enumerate()
                .filter(|(_, step)| **step != 0)
                .map(|(at, _)| at)
                .collect();
            let gaps: Vec<usize> = at.windows(2).map(|pair| pair[1] - pair[0]).collect();
            assert!(gaps.windows(2).all(|pair| pair[0] == pair[1]), "{speed}: {gaps:?}");
        }
    }

    #[test]
    fn nothing_turns_after_the_kill_switch() {
        let kill = KillSwitch::default();
        let controls = Controls {
            aim: Aim::default(),
            speed: Arc::new(AtomicI32::new(TICKS)),
            at_pointer: Arc::default(),
            generation: Arc::new(Mutex::new(kill.generation())),
            kill: kill.clone(),
        };
        let mut carry = 0;
        assert_eq!(controls.step(&mut carry), Some(1));
        kill.trigger();
        assert_eq!(controls.step(&mut carry), None);
        // Whoever wants it again has a new stamp.
        *controls.generation.lock().unwrap() = kill.generation();
        assert_eq!(controls.step(&mut carry), Some(1));
        controls.speed.store(0, Ordering::Relaxed);
        assert_eq!(controls.step(&mut carry), None);
    }

    #[test]
    fn nothing_moves_at_no_speed() {
        let mut carry = 7;
        assert!((0..TICKS * 3).all(|_| due(&mut carry, 0) == 0));
    }
}
