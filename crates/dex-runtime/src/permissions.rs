//! The operating system permissions Dex depends on.

pub use dex_perception::loopback::Access;

/// Returns whether Dex may record the screen.
#[must_use]
pub fn can_see_screen() -> bool {
    dex_perception::screen::has_permission()
}

/// Asks for permission to record the screen.
pub fn request_screen() {
    dex_perception::screen::request_permission();
}

/// Returns whether Dex may hear what the Mac plays.
#[must_use]
pub fn sound() -> Access {
    dex_perception::loopback::access()
}

/// Asks for permission to hear what the Mac plays, and waits for the answer. Blocks.
///
/// The application needs an `NSAudioCaptureUsageDescription`, or macOS ends it.
#[must_use]
pub fn request_sound() -> Access {
    dex_perception::loopback::request()
}

/// Returns whether Dex may use the mouse and keyboard.
#[must_use]
pub fn can_control() -> bool {
    dex_actuation::has_permission()
}

/// Asks for permission to use the mouse and keyboard.
pub fn request_control() {
    dex_actuation::request_permission();
}
