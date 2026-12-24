//! The operating system permissions Dex depends on.

/// Returns whether Dex may record the screen.
#[must_use]
pub fn can_see_screen() -> bool {
    dex_perception::screen::has_permission()
}

/// Asks for permission to record the screen.
pub fn request_screen() {
    dex_perception::screen::request_permission();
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
