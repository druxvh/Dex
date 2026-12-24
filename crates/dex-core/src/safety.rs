//! Decides whether an action may touch the operating system.
//!
//! Whatever is on screen can influence the model, so a web page can try to steer Dex.
//! The gate therefore never trusts the model's own description of an action. It looks at
//! the action itself and at the UI element it would hit, and asks the user when unsure.

use std::fmt;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::action::{Action, Key, Modifier, MouseButton};

/// How much Dex may do without asking.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ControlMode {
    /// Dex can point at things but never touches the mouse or keyboard.
    Guide,
    /// Dex asks before anything that is hard to undo or that it cannot identify.
    #[default]
    Guarded,
    /// Dex asks before every click, key press and scroll.
    AskAlways,
}

/// The UI element an action would affect, as reported by the accessibility API.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Target {
    /// Visible name, such as the title of a button.
    pub label: Option<String>,
    /// The element is a password field.
    pub secure: bool,
    /// The element belongs to Dex, for example its settings.
    pub own: bool,
}

/// Why the gate stopped an action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// The user chose [`ControlMode::Guide`].
    GuideOnly,
    /// The user chose [`ControlMode::AskAlways`].
    AlwaysAsk,
    /// Dex never types into password fields.
    PasswordField,
    /// Dex would operate its own windows, where its limits are configured.
    OwnWindow,
    /// The target's name suggests an action that is hard to undo.
    RiskyTarget,
    /// The accessibility API could not say what is under the pointer.
    UnknownTarget,
    /// The text contains a line break or control character, which can submit or execute it.
    SubmitsText,
    /// The text is longer than [`MAX_UNCONFIRMED_CHARS`].
    LongText,
    /// The key combination is not on the list of harmless ones.
    UnlistedHotkey,
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::GuideOnly => "Dex is in guide mode, so it only points",
            Self::AlwaysAsk => "You asked to confirm every action",
            Self::PasswordField => "Dex never types into password fields",
            Self::OwnWindow => "This would change Dex itself",
            Self::RiskyTarget => "This may be hard to undo",
            Self::UnknownTarget => "Dex can't tell what this would change",
            Self::SubmitsText => "This text can submit a form or run a command",
            Self::LongText => "This is a lot of text",
            Self::UnlistedHotkey => "This shortcut can change or close things",
        })
    }
}

/// The gate's decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Run it now.
    Allow,
    /// Run it only if the user agrees.
    Confirm(Reason),
    /// Never run it.
    Deny(Reason),
}

/// Text longer than this needs a confirmation, whatever it says.
pub const MAX_UNCONFIRMED_CHARS: usize = 500;

/// Whole words in a control's name that suggest an effect outside the current document,
/// or one that is hard to undo.
const RISKY_WORDS: &[&str] = &[
    "accept",
    "agree",
    "allow",
    "approve",
    "authorize",
    "buy",
    "checkout",
    "close",
    "confirm",
    "delete",
    "deploy",
    "discard",
    "empty",
    "erase",
    "format",
    "grant",
    "install",
    "logout",
    "merge",
    "order",
    "overwrite",
    "pay",
    "post",
    "publish",
    "purchase",
    "quit",
    "remove",
    "replace",
    "reset",
    "restart",
    "restore",
    "revoke",
    "send",
    "share",
    "shut",
    "sign",
    "submit",
    "subscribe",
    "transfer",
    "trash",
    "trust",
    "uninstall",
    "unsubscribe",
    "wipe",
];

/// Letters that are harmless together with the primary modifier (Command or Control):
/// select all, copy, find, address bar, new tab and undo. Not paste: the clipboard can hold
/// anything, including a command, and it would get around every check on typed text.
const SAFE_PRIMARY_KEYS: &[char] = &['a', 'c', 'f', 'l', 't', 'z'];

/// Decides what to do with `action`.
///
/// `target` is the element under the pointer for clicks, and the focused element for
/// typing. Pass `None` when it could not be determined.
#[must_use]
pub fn evaluate(action: &Action, target: Option<&Target>, mode: ControlMode) -> Verdict {
    if action.is_visual() {
        return Verdict::Allow;
    }
    if mode == ControlMode::Guide {
        return Verdict::Deny(Reason::GuideOnly);
    }
    // Checked before the mode: no setting lets the agent fill in a password.
    if matches!(action, Action::Type { .. }) && target.is_some_and(|target| target.secure) {
        return Verdict::Deny(Reason::PasswordField);
    }
    if mode == ControlMode::AskAlways {
        return Verdict::Confirm(Reason::AlwaysAsk);
    }
    match risk(action, target) {
        Some(reason) => Verdict::Confirm(reason),
        None => Verdict::Allow,
    }
}

fn risk(action: &Action, target: Option<&Target>) -> Option<Reason> {
    if target.is_some_and(|target| target.own) {
        return Some(Reason::OwnWindow);
    }
    match action {
        // A context menu changes nothing until something in it is clicked.
        Action::Annotate { .. }
        | Action::ClearOverlay
        | Action::Scroll { .. }
        | Action::Click { button: MouseButton::Right, .. } => None,
        Action::Click { .. } => match target.and_then(|target| target.label.as_deref()) {
            None => Some(Reason::UnknownTarget),
            Some(label) if is_risky_label(label) => Some(Reason::RiskyTarget),
            Some(_) => None,
        },
        Action::Type { text } => {
            if text.chars().any(char::is_control) {
                Some(Reason::SubmitsText)
            } else if text.chars().count() > MAX_UNCONFIRMED_CHARS {
                Some(Reason::LongText)
            } else if target.is_none() {
                // It could be a password field.
                Some(Reason::UnknownTarget)
            } else {
                None
            }
        }
        Action::Hotkey { modifiers, key } => {
            (!is_safe_hotkey(modifiers, *key)).then_some(Reason::UnlistedHotkey)
        }
    }
}

fn is_risky_label(label: &str) -> bool {
    label
        .split(|c: char| !c.is_alphanumeric())
        .any(|word| RISKY_WORDS.iter().any(|risky| word.eq_ignore_ascii_case(risky)))
}

fn is_safe_hotkey(modifiers: &[Modifier], key: Key) -> bool {
    match (modifiers, key) {
        // Moving around never changes content. Shift only extends the selection.
        (
            [] | [Modifier::Shift],
            Key::Tab
            | Key::Escape
            | Key::Up
            | Key::Down
            | Key::Left
            | Key::Right
            | Key::Home
            | Key::End
            | Key::PageUp
            | Key::PageDown,
        ) => true,
        ([Modifier::Primary], Key::Char(c)) => SAFE_PRIMARY_KEYS.contains(&c.to_ascii_lowercase()),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::geometry::Point;

    fn click() -> Action {
        Action::Click {
            at: Point::new(0.5, 0.5).unwrap(),
            button: MouseButton::Left,
            double: false,
        }
    }

    fn named(label: &str) -> Target {
        Target { label: Some(label.into()), ..Target::default() }
    }

    fn guarded(action: &Action, target: Option<&Target>) -> Verdict {
        evaluate(action, target, ControlMode::Guarded)
    }

    #[test]
    fn harmless_clicks_run_without_asking() {
        for label in ["Bold", "Next slide", "Postcode", "Assignment"] {
            assert_eq!(guarded(&click(), Some(&named(label))), Verdict::Allow, "{label}");
        }
    }

    #[test]
    fn risky_clicks_ask_first() {
        for label in
            ["Delete", "Move to Trash", "SEND", "Pay $20.00", "Sign out", "Don\u{2019}t Allow"]
        {
            assert_eq!(
                guarded(&click(), Some(&named(label))),
                Verdict::Confirm(Reason::RiskyTarget),
                "{label}"
            );
        }
    }

    #[test]
    fn unidentified_targets_ask_first() {
        assert_eq!(guarded(&click(), None), Verdict::Confirm(Reason::UnknownTarget));
        assert_eq!(
            guarded(&click(), Some(&Target::default())),
            Verdict::Confirm(Reason::UnknownTarget)
        );
    }

    #[test]
    fn dex_cannot_quietly_change_its_own_settings() {
        let own = Target { label: Some("Guarded".into()), own: true, ..Target::default() };
        for action in [click(), Action::Type { text: "hi".into() }] {
            assert_eq!(guarded(&action, Some(&own)), Verdict::Confirm(Reason::OwnWindow));
        }
    }

    #[test]
    fn text_that_can_execute_asks_first() {
        let run = Action::Type { text: "rm -rf ~\n".into() };
        assert_eq!(guarded(&run, None), Verdict::Confirm(Reason::SubmitsText));
        let greet = Action::Type { text: "Hello".into() };
        assert_eq!(guarded(&greet, Some(&named("Message"))), Verdict::Allow);
        assert_eq!(guarded(&greet, None), Verdict::Confirm(Reason::UnknownTarget));
    }

    #[test]
    fn hotkeys_are_an_allowlist() {
        let hotkey =
            |modifiers: &[Modifier], key| Action::Hotkey { modifiers: modifiers.into(), key };
        assert_eq!(guarded(&hotkey(&[Modifier::Primary], Key::Char('C')), None), Verdict::Allow);
        for risky in [
            hotkey(&[Modifier::Primary], Key::Char('q')),
            hotkey(&[Modifier::Primary], Key::Char('v')),
            hotkey(&[Modifier::Primary], Key::Backspace),
            hotkey(&[Modifier::Primary, Modifier::Shift], Key::Char('c')),
            hotkey(&[], Key::Enter),
        ] {
            assert_eq!(guarded(&risky, None), Verdict::Confirm(Reason::UnlistedHotkey), "{risky}");
        }
    }

    proptest! {
        #[test]
        fn no_mode_ever_types_a_password(text in ".*", mode in 0..3_usize) {
            let mode = [ControlMode::Guide, ControlMode::Guarded, ControlMode::AskAlways][mode];
            let target = Target { label: Some("Password".into()), secure: true, own: false };
            let verdict = evaluate(&Action::Type { text }, Some(&target), mode);
            prop_assert!(matches!(verdict, Verdict::Deny(_)));
        }

        #[test]
        fn guide_mode_never_touches_the_os(text in ".*", lines in any::<i32>()) {
            let at = Point::new(0.1, 0.9)?;
            for action in [click(), Action::Type { text }, Action::Scroll { at, lines }] {
                let verdict = evaluate(&action, Some(&named("OK")), ControlMode::Guide);
                prop_assert_eq!(verdict, Verdict::Deny(Reason::GuideOnly));
            }
        }
    }
}
