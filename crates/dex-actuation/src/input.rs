//! Mouse and keyboard injection.

use std::thread;
use std::time::{Duration, Instant};

use device_query::{DeviceQuery, DeviceState, Keycode};
use dex_core::action::{Action, Key, Modifier, MouseButton};
use dex_core::geometry::Point;
use dex_core::kill::{Generation, KillSwitch, OverrideDetector};
use enigo::{Axis, Button, Coordinate, Direction, Enigo, Keyboard, Mouse, Settings};

use crate::ActuationError;

/// Time for an application to notice the pointer before the button goes down.
const SETTLE: Duration = Duration::from_millis(40);
/// How long the user may take to let go of the modifier keys, for example after approving
/// an action with a shortcut.
const RELEASE_PATIENCE: Duration = Duration::from_millis(1_500);
/// Characters typed between two looks at the kill switch.
const TYPING_BURST: usize = 8;
/// Pause between bursts. Some applications drop characters that arrive faster.
const TYPING_PAUSE: Duration = Duration::from_millis(12);
/// Most lines one scroll action may cover.
const MAX_SCROLL: i32 = 50;

pub(crate) struct Hands {
    enigo: Enigo,
    keyboard: DeviceState,
    kill: KillSwitch,
}

impl Hands {
    pub(crate) fn new(kill: KillSwitch) -> Result<Self, ActuationError> {
        // Dex explains the permission itself instead of surprising the user with a prompt.
        let settings = Settings { open_prompt_to_get_permissions: false, ..Settings::default() };
        let enigo = Enigo::new(&settings).map_err(|error| match error {
            enigo::NewConError::NoPermission => ActuationError::Denied,
            other => ActuationError::Input(other.to_string()),
        })?;
        Ok(Self { enigo, keyboard: DeviceState::new(), kill })
    }

    /// Size of the main display in the units the mouse moves in.
    pub(crate) fn display(&self) -> (u32, u32) {
        let (width, height) = self.enigo.main_display().unwrap_or_default();
        (width.unsigned_abs(), height.unsigned_abs())
    }

    pub(crate) fn locate(&self, point: Point) -> (i32, i32) {
        let (width, height) = self.display();
        point.to_pixels(width, height)
    }

    pub(crate) fn perform(
        &mut self,
        action: &Action,
        generation: Generation,
    ) -> Result<(), ActuationError> {
        self.check(generation)?;
        if !action.is_visual() {
            self.wait_for_modifiers()?;
            self.check(generation)?;
        }
        match action {
            // The overlay draws these.
            Action::Annotate { .. } | Action::ClearOverlay => Ok(()),
            Action::Click { at, button, double } => {
                let target = self.move_to(*at, generation)?;
                let button = match button {
                    MouseButton::Left => Button::Left,
                    MouseButton::Right => Button::Right,
                };
                for _ in 0..if *double { 2 } else { 1 } {
                    self.check_pointer(target)?;
                    self.enigo.button(button, Direction::Click).map_err(refused)?;
                }
                Ok(())
            }
            Action::Type { text } => self.type_text(text, generation),
            Action::Hotkey { modifiers, key } => self.press(modifiers, *key),
            Action::Scroll { at, lines } => {
                self.move_to(*at, generation)?;
                let lines = (*lines).clamp(-MAX_SCROLL, MAX_SCROLL);
                self.enigo.scroll(lines, Axis::Vertical).map_err(refused)
            }
        }
    }

    fn check(&self, generation: Generation) -> Result<(), ActuationError> {
        if self.kill.is_stale(generation) { Err(ActuationError::Cancelled) } else { Ok(()) }
    }

    /// Waits until the user holds no modifier, which would turn a click into another command.
    fn wait_for_modifiers(&self) -> Result<(), ActuationError> {
        const POLL: Duration = Duration::from_millis(20);
        let deadline = Instant::now() + RELEASE_PATIENCE;
        while self.keyboard.get_keys().into_iter().any(is_modifier) {
            if Instant::now() > deadline {
                return Err(ActuationError::Input("a modifier key is being held down".into()));
            }
            thread::sleep(POLL);
        }
        Ok(())
    }

    /// Moves the pointer, then makes sure the user did not grab the mouse meanwhile.
    fn move_to(
        &mut self,
        point: Point,
        generation: Generation,
    ) -> Result<(i32, i32), ActuationError> {
        let target = self.locate(point);
        self.enigo.move_mouse(target.0, target.1, Coordinate::Abs).map_err(refused)?;
        thread::sleep(SETTLE);
        self.check(generation)?;
        self.check_pointer(target)?;
        Ok(target)
    }

    /// Treats a pointer that is no longer where Dex left it as the user taking over.
    fn check_pointer(&self, expected: (i32, i32)) -> Result<(), ActuationError> {
        let actual = self.enigo.location().map_err(refused)?;
        if OverrideDetector::pointer_moved(expected, actual) {
            return Err(ActuationError::TakenOver);
        }
        Ok(())
    }

    fn type_text(&mut self, text: &str, generation: Generation) -> Result<(), ActuationError> {
        let characters: Vec<char> = text.chars().collect();
        let pointer = self.enigo.location().map_err(refused)?;
        for burst in characters.chunks(TYPING_BURST) {
            self.check(generation)?;
            self.check_pointer(pointer)?;
            self.enigo.text(&burst.iter().collect::<String>()).map_err(refused)?;
            thread::sleep(TYPING_PAUSE);
        }
        Ok(())
    }

    fn press(&mut self, modifiers: &[Modifier], key: Key) -> Result<(), ActuationError> {
        let held: Vec<enigo::Key> =
            modifiers.iter().map(|modifier| modifier_key(*modifier)).collect();
        let mut result = Ok(());
        let mut down = 0;
        for modifier in &held {
            result = self.enigo.key(*modifier, Direction::Press);
            if result.is_err() {
                break;
            }
            down += 1;
        }
        if result.is_ok() {
            result = self.enigo.key(plain_key(key), Direction::Click);
        }
        // Release whatever went down even after an error: a stuck Command key would turn
        // the user's next keystroke into a shortcut.
        for modifier in held[..down].iter().rev() {
            result = self.enigo.key(*modifier, Direction::Release).and(result);
        }
        result.map_err(refused)
    }
}

const fn is_modifier(key: Keycode) -> bool {
    matches!(
        key,
        Keycode::LControl
            | Keycode::RControl
            | Keycode::LShift
            | Keycode::RShift
            | Keycode::LAlt
            | Keycode::RAlt
            | Keycode::LOption
            | Keycode::ROption
            | Keycode::Command
            | Keycode::RCommand
            | Keycode::LMeta
            | Keycode::RMeta
    )
}

#[expect(clippy::needless_pass_by_value, reason = "used as a `map_err` callback")]
fn refused(error: enigo::InputError) -> ActuationError {
    ActuationError::Input(error.to_string())
}

const fn modifier_key(modifier: Modifier) -> enigo::Key {
    match modifier {
        #[cfg(target_os = "macos")]
        Modifier::Primary => enigo::Key::Meta,
        #[cfg(not(target_os = "macos"))]
        Modifier::Primary => enigo::Key::Control,
        Modifier::Control => enigo::Key::Control,
        Modifier::Alt => enigo::Key::Alt,
        Modifier::Shift => enigo::Key::Shift,
    }
}

const fn plain_key(key: Key) -> enigo::Key {
    match key {
        Key::Enter => enigo::Key::Return,
        Key::Tab => enigo::Key::Tab,
        Key::Space => enigo::Key::Space,
        Key::Backspace => enigo::Key::Backspace,
        Key::Delete => enigo::Key::Delete,
        Key::Escape => enigo::Key::Escape,
        Key::Up => enigo::Key::UpArrow,
        Key::Down => enigo::Key::DownArrow,
        Key::Left => enigo::Key::LeftArrow,
        Key::Right => enigo::Key::RightArrow,
        Key::Home => enigo::Key::Home,
        Key::End => enigo::Key::End,
        Key::PageUp => enigo::Key::PageUp,
        Key::PageDown => enigo::Key::PageDown,
        Key::Char(c) => enigo::Key::Unicode(c),
    }
}
