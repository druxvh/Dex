//! Watches for the user's emergency stop.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use device_query::{DeviceQuery, DeviceState, Keycode};
use dex_core::kill::OverrideDetector;

use crate::has_permission;

/// Fast enough to catch a quick tap, slow enough to cost nothing.
const POLL: Duration = Duration::from_millis(15);

/// Keeps the watcher running until dropped.
#[derive(Debug)]
pub struct Watcher {
    stop: Arc<AtomicBool>,
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Calls `on_stop` whenever the user presses Escape twice in quick succession.
///
/// Reads the key state instead of registering a shortcut, so Escape keeps working in
/// every other application. Returns `None` without the accessibility permission.
#[must_use]
pub fn watch_overrides(on_stop: impl Fn() + Send + 'static) -> Option<Watcher> {
    if !has_permission() {
        return None;
    }
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = Arc::clone(&stop);
    thread::Builder::new()
        .name("dex-override".into())
        .spawn(move || {
            let keyboard = DeviceState::new();
            let mut detector = OverrideDetector::default();
            while !stopped.load(Ordering::Relaxed) {
                let escape = keyboard.get_keys().contains(&Keycode::Escape);
                if detector.escape(escape, Instant::now()) {
                    on_stop();
                }
                thread::sleep(POLL);
            }
        })
        .ok()?;
    Some(Watcher { stop })
}
