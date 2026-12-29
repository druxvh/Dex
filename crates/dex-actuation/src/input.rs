//! Mouse and keyboard injection.

use std::thread;
use std::time::{Duration, Instant};

use device_query::{DeviceQuery, DeviceState, Keycode};
use dex_core::action::{Action, Key, Modifier, MouseButton, Playback};
use dex_core::event::Cue;
use dex_core::geometry::{Display, DisplayId, Point};
use dex_core::kill::{Generation, KillSwitch, OverrideDetector};
use dex_core::safety::{Target, is_unchanged};
use enigo::{Axis, Button, Direction, Enigo, Keyboard, Mouse, Settings};

use crate::apps::Catalog;
use crate::followed::Followed;
use crate::glide::{self, glide};
use crate::{ActuationError, Manner, accessibility, apps, displays, page, sound};

/// Time for an application to notice the pointer before the button goes down.
pub(crate) const SETTLE: Duration = Duration::from_millis(40);
/// How long the user may take to let go of the modifier keys, for example after approving
/// an action with a shortcut.
const RELEASE_PATIENCE: Duration = Duration::from_millis(1_500);
/// How long a field may take to get the cursor after a click.
const FOCUS_PATIENCE: Duration = Duration::from_millis(1_500);
/// Characters typed between two looks at the kill switch.
const TYPING_BURST: usize = 8;
/// Pause between bursts. Some applications drop characters that arrive faster.
const TYPING_PAUSE: Duration = Duration::from_millis(12);
/// Most lines one scroll action may cover.
const MAX_SCROLL: i32 = 50;
/// Most steps to scroll in. The user can follow it, and stop it halfway.
const SCROLL_STEPS: i32 = 12;
const SCROLL_PAUSE: Duration = Duration::from_millis(16);

pub(crate) struct Hands {
    enigo: Enigo,
    keyboard: DeviceState,
    kill: KillSwitch,
    last_click: Option<Instant>,
    /// Two clicks closer together than this are a double-click.
    double_click: Duration,
    /// Told what the hands are about to do.
    on_cue: OnCue,
    apps: Catalog,
    manner: Manner,
    /// The display that the positions of the current action are on.
    display: Display,
    /// Where the focused window was when there last was one.
    at_work: Display,
    /// What scrolls by itself.
    pub(crate) followed: Option<Followed>,
}

pub(crate) type OnCue = Box<dyn Fn(Cue) + Send>;

impl Hands {
    pub(crate) fn new(
        kill: KillSwitch,
        manner: Manner,
        on_cue: OnCue,
    ) -> Result<Self, ActuationError> {
        // Dex explains the permission itself instead of surprising the user with a prompt.
        let settings = Settings { open_prompt_to_get_permissions: false, ..Settings::default() };
        let enigo = Enigo::new(&settings).map_err(|error| match error {
            enigo::NewConError::NoPermission => ActuationError::Denied,
            other => ActuationError::Input(other.to_string()),
        })?;
        let main = displays::all(main_display(&enigo))[0];
        Ok(Self {
            enigo,
            keyboard: DeviceState::new(),
            kill,
            last_click: None,
            double_click: double_click(),
            on_cue,
            apps: Catalog::default(),
            manner,
            display: main,
            at_work: main,
            followed: None,
        })
    }

    pub(crate) const fn apps(&mut self) -> &mut Catalog {
        &mut self.apps
    }

    /// Turns to a display: from now on every position is on that one. `None` stands for the one
    /// with the focused window.
    ///
    /// Fails if it is gone. Then nobody knows what the positions on it mean now.
    pub(crate) fn face(&mut self, on: Option<DisplayId>) -> Result<Display, ActuationError> {
        self.display = match on {
            None => self.at_work(),
            Some(id) => {
                let mut displays = displays::all(main_display(&self.enigo)).into_iter();
                displays.find(|display| display.id == id).ok_or(ActuationError::Changed)?
            }
        };
        Ok(self.display)
    }

    /// Returns the display with the focused window, or where the last one was.
    pub(crate) fn at_work(&mut self) -> Display {
        let displays = displays::all(main_display(&self.enigo));
        if self.manner.only_main || displays.len() == 1 {
            self.at_work = displays[0];
            return self.at_work;
        }
        let window = accessibility::front_window();
        let before = self.at_work;
        self.at_work = window
            .and_then(|edges| displays::under(&displays, edges))
            .or_else(|| displays.iter().copied().find(|display| *display == before))
            .unwrap_or(displays[0]);
        self.at_work
    }

    pub(crate) fn locate(&self, point: Point) -> (i32, i32) {
        self.display.locate(point)
    }

    pub(crate) fn perform(
        &mut self,
        action: &Action,
        approved: Option<&Target>,
        generation: Generation,
    ) -> Result<(), ActuationError> {
        let result = self.carry_out(action, approved, generation);
        self.rest();
        result
    }

    /// Takes the marks off the screen, because the hands have nothing more to do.
    pub(crate) fn rest(&mut self) {
        (self.on_cue)(Cue::Rest);
    }

    fn carry_out(
        &mut self,
        action: &Action,
        approved: Option<&Target>,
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
            Action::Click { at, button, double, into, .. } => {
                let expected = self.move_to(*at, generation)?;
                if let Some(last) = self.last_click {
                    thread::sleep(self.double_click.saturating_sub(last.elapsed()));
                }
                // The pointer may have revealed a button that was not there before, or the
                // user may have nudged it. The click lands wherever it is now.
                let (x, y) = self.enigo.location().map_err(refused)?;
                if !is_unchanged(approved, accessibility::element_at(x, y).as_ref()) {
                    return Err(ActuationError::Changed);
                }
                self.check(generation)?;
                let button = match button {
                    MouseButton::Left => Button::Left,
                    MouseButton::Right => Button::Right,
                };
                (self.on_cue)(Cue::Press);
                for _ in 0..if *double { 2 } else { 1 } {
                    self.check_pointer(expected)?;
                    self.enigo.button(button, Direction::Click).map_err(refused)?;
                    self.last_click = Some(Instant::now());
                }
                if *into { self.wait_for_cursor((x, y), generation) } else { Ok(()) }
            }
            Action::OpenApp { name } => {
                let app = self.apps.find(name)?;
                if !is_unchanged(approved, Some(&app.target())) {
                    return Err(ActuationError::Changed);
                }
                apps::open(&app, || self.check(generation))
            }
            Action::QuitApp { name } => {
                let app = self.apps.find_running(name)?;
                if !is_unchanged(approved, Some(&app.target())) {
                    return Err(ActuationError::Changed);
                }
                app.quit(|| self.check(generation))
            }
            Action::OpenWebsite { address } => apps::visit(address, || self.check(generation)),
            Action::Type { text } => self.type_text(text, approved, generation),
            Action::Hotkey { modifiers, key } => {
                if !is_unchanged(approved, accessibility::focused().as_ref()) {
                    return Err(ActuationError::Changed);
                }
                self.press(modifiers, *key, generation)
            }
            Action::Volume { to } => sound::set_volume(*to),
            // They do more than one thing, so `Desktop::perform` never sends them here.
            Action::RunCommand { .. } | Action::PlayVideo { .. } | Action::AutoScroll { .. } => {
                Err(ActuationError::Closed)
            }
            Action::Playback { to } => {
                // The key can't reach a video that the browser has never let begin.
                if *to != Playback::Pause && page::press_play(self, generation)? {
                    return Ok(());
                }
                // Looking for that takes a while.
                self.check(generation)?;
                // It works for whatever played last, like the one on the keyboard.
                self.enigo.key(enigo::Key::MediaPlayPause, Direction::Click).map_err(refused)
            }
            Action::Scroll { at, lines } => {
                let at = at.unwrap_or_else(|| self.middle_of_window());
                let expected = self.move_to(at, generation)?;
                for lines in scroll_steps(*lines) {
                    self.check_pointer(expected)?;
                    self.check(generation)?;
                    self.enigo.scroll(lines, Axis::Vertical).map_err(refused)?;
                    thread::sleep(SCROLL_PAUSE);
                }
                Ok(())
            }
        }
    }

    /// Returns the middle of the window in front, or of the screen if there is none.
    fn middle_of_window(&self) -> Point {
        accessibility::front_window()
            .map_or(Point::CENTER, |edges| self.display.area(edges).center())
    }

    pub(crate) fn check(&self, generation: Generation) -> Result<(), ActuationError> {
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

    /// Waits until the field at a point is the one that gets what is typed.
    fn wait_for_cursor(
        &self,
        point: (i32, i32),
        generation: Generation,
    ) -> Result<(), ActuationError> {
        const POLL: Duration = Duration::from_millis(20);
        let deadline = Instant::now() + FOCUS_PATIENCE;
        while !accessibility::focused().is_some_and(|field| takes_text_at(&field, point)) {
            self.check(generation)?;
            if Instant::now() > deadline {
                return Err(ActuationError::NoFocus);
            }
            thread::sleep(POLL);
        }
        self.check(generation)
    }

    /// Moves the pointer, then makes sure the user did not grab the mouse meanwhile.
    pub(crate) fn move_to(
        &mut self,
        point: Point,
        generation: Generation,
    ) -> Result<(i32, i32), ActuationError> {
        let target = self.locate(point);
        // The way from another display begins at the edge of this one: between the two there may
        // be places that the pointer cannot be in.
        let start = self.display.nearest(self.enigo.location().map_err(refused)?);
        let from = self.locate(start);
        let duration = glide::duration(from, target, self.manner.speed);
        (self.on_cue)(Cue::Glide {
            from: start,
            to: point,
            millis: u32::try_from(duration.as_millis()).unwrap_or(u32::MAX),
        });
        let kill = self.kill.clone();
        glide(&mut self.enigo, from, target, duration, || {
            if kill.is_stale(generation) { Err(ActuationError::Cancelled) } else { Ok(()) }
        })?;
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

    fn type_text(
        &mut self,
        text: &str,
        approved: Option<&Target>,
        generation: Generation,
    ) -> Result<(), ActuationError> {
        let characters: Vec<char> = text.chars().collect();
        let pointer = self.enigo.location().map_err(refused)?;
        let focus = accessibility::focus();
        if !is_unchanged(approved, accessibility::focused().as_ref()) {
            return Err(ActuationError::Changed);
        }
        let area =
            approved.and_then(|field| field.place.edges).map(|edges| self.display.area(edges));
        (self.on_cue)(Cue::Typing { area });
        for burst in characters.chunks(TYPING_BURST) {
            self.check_pointer(pointer)?;
            // A dialog that opens meanwhile must not get the rest. Some terminals never say what has the
            // focus, but a password field that takes it over looks different from them.
            if accessibility::focus() != focus
                || (focus.is_none() && !is_unchanged(approved, accessibility::focused().as_ref()))
            {
                return Err(ActuationError::Changed);
            }
            self.check(generation)?;
            self.enigo.text(&burst.iter().collect::<String>()).map_err(refused)?;
            thread::sleep(TYPING_PAUSE);
        }
        Ok(())
    }

    pub(crate) fn press(
        &mut self,
        modifiers: &[Modifier],
        key: Key,
        generation: Generation,
    ) -> Result<(), ActuationError> {
        let stroke = Stroke::of(key)?;
        self.check(generation)?;
        let mut held: Vec<enigo::Key> =
            modifiers.iter().map(|modifier| modifier_key(*modifier)).collect();
        if stroke.shift && !modifiers.contains(&Modifier::Shift) {
            held.push(enigo::Key::Shift);
        }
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
            result = match stroke.key {
                Ok(key) => self.enigo.key(key, Direction::Click),
                Err(code) => self.enigo.raw(code, Direction::Click),
            };
        }
        // Release whatever went down even after an error: a stuck Command key would turn
        // the user's next keystroke into a shortcut.
        for modifier in held[..down].iter().rev() {
            result = self.enigo.key(*modifier, Direction::Release).and(result);
        }
        result.map_err(refused)
    }
}

fn main_display(enigo: &Enigo) -> Display {
    let (width, height) = enigo.main_display().unwrap_or_default();
    let (width, height) = (width.unsigned_abs(), height.unsigned_abs());
    Display { id: DisplayId(0), x: 0, y: 0, width, height }
}

/// Splits a scroll into steps that look smooth.
fn scroll_steps(lines: i32) -> impl Iterator<Item = i32> {
    let lines = lines.clamp(-MAX_SCROLL, MAX_SCROLL);
    let steps = lines.abs().min(SCROLL_STEPS);
    (0..steps).map(move |step| lines * (step + 1) / steps - lines * step / steps)
}

/// Returns how fast the user double-clicks, plus some room.
fn double_click() -> Duration {
    const DEFAULT: Duration = Duration::from_millis(500);
    #[cfg(target_os = "macos")]
    let setting = Duration::try_from_secs_f64(objc2_app_kit::NSEvent::doubleClickInterval());
    #[cfg(not(target_os = "macos"))]
    let setting = Ok::<_, std::convert::Infallible>(DEFAULT);
    setting.unwrap_or(DEFAULT) + Duration::from_millis(50)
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
pub(crate) fn refused(error: enigo::InputError) -> ActuationError {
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

/// How to press a key on the keyboard the user has.
struct Stroke {
    /// A named key, or the code of a character key.
    key: Result<enigo::Key, u16>,
    /// The character is only on the shifted layer.
    shift: bool,
}

impl Stroke {
    fn of(key: Key) -> Result<Self, ActuationError> {
        #[cfg(target_os = "macos")]
        if let Key::Char(character) = key {
            // `enigo` would press A for a character it cannot find.
            let (code, shift) = crate::keymap::find(character).ok_or_else(|| {
                ActuationError::Input(format!("this keyboard has no key for {character}"))
            })?;
            return Ok(Self { key: Err(code), shift });
        }
        Ok(Self { key: Ok(named_key(key)), shift: false })
    }
}

const fn named_key(key: Key) -> enigo::Key {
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

/// Returns whether `focused` is a field that covers a point.
fn takes_text_at(focused: &Target, (x, y): (i32, i32)) -> bool {
    focused.editable
        && focused.place.edges.is_some_and(|[left, top, right, bottom]| {
            (left..=right).contains(&x) && (top..=bottom).contains(&y)
        })
}

#[cfg(test)]
mod tests {
    use dex_core::safety::Place;

    use super::*;

    #[test]
    fn only_the_field_that_was_clicked_gets_the_text() {
        let field = |editable, edges| Target {
            editable,
            place: Place { edges, ..Place::default() },
            ..Target::default()
        };
        let search = Some([100, 100, 300, 120]);
        assert!(takes_text_at(&field(true, search), (200, 110)));
        assert!(!takes_text_at(&field(true, Some([100, 200, 300, 400])), (200, 110)), "another");
        assert!(!takes_text_at(&field(false, search), (200, 110)), "the page around it");
        assert!(!takes_text_at(&field(true, None), (200, 110)), "nobody knows");
    }

    #[test]
    fn scrolls_where_the_window_can_be_seen() {
        let display = Display { id: DisplayId(1), x: 0, y: 0, width: 1_001, height: 501 };
        let at = |edges| {
            let at = display.area(edges).center();
            (at.x.get(), at.y.get())
        };
        assert_eq!(at([200, 100, 600, 300]), (0.4, 0.4));
        assert_eq!(at([800, -100, 2_000, 250]), (0.9, 0.25), "half of it is off the screen");
    }

    #[test]
    fn scrolling_in_steps_covers_exactly_the_distance() {
        for (lines, expected) in [(0, 0), (1, 1), (-7, -7), (30, 30), (-50, -50), (9_000, 50)] {
            let steps: Vec<_> = scroll_steps(lines).collect();
            assert_eq!(steps.iter().sum::<i32>(), expected);
            assert!(steps.len() <= 12 && !steps.contains(&0), "{steps:?}");
        }
    }
}
