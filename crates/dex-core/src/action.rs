//! Structured commands the agent may send to the desktop.

use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::geometry::{Point, Rect};
use crate::web::WebAddress;

/// Identifies one action for confirmation, cancellation and logging.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[ts(type = "number")]
pub struct ActionId(pub u64);

impl fmt::Display for ActionId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{}", self.0)
    }
}

/// Mouse button used by [`Action::Click`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum MouseButton {
    /// Primary button.
    #[default]
    Left,
    /// Secondary button, usually opens a context menu.
    Right,
}

/// A key that is held while another key is pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum Modifier {
    /// Command on macOS, Control elsewhere.
    Primary,
    /// The physical Control key.
    Control,
    /// Option on macOS.
    Alt,
    /// Shift.
    Shift,
}

/// A key pressed on its own or together with modifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
#[expect(missing_docs, reason = "the variants are the names printed on the keys")]
pub enum Key {
    Enter,
    Tab,
    Space,
    Backspace,
    Delete,
    Escape,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    /// A letter, digit or punctuation key.
    #[serde(untagged)]
    Char(char),
}

/// One command from the agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Action {
    /// Draw a highlight on the overlay to show the user where something is.
    Annotate {
        /// Region to highlight.
        area: Rect,
        /// Short caption shown next to the highlight.
        #[serde(default)]
        label: Option<String>,
    },
    /// Remove every annotation from the overlay.
    ClearOverlay,
    /// Click at a point.
    Click {
        /// Where to click.
        at: Point,
        /// Which button to press.
        #[serde(default)]
        button: MouseButton,
        /// Click twice.
        #[serde(default)]
        double: bool,
        /// Name of what should be there. Dex does not click on anything else. It comes from the
        /// agent, so it says nothing about what is allowed.
        #[serde(default)]
        name: Option<String>,
        /// It is a field to type into. The click only counts once the cursor is in it, because
        /// otherwise the text would go where the cursor was before.
        #[serde(default)]
        into: bool,
    },
    /// Start an application, or bring it to the front.
    OpenApp {
        /// What the user calls it.
        name: String,
    },
    /// Open a website in the user's browser.
    OpenWebsite {
        /// Its address.
        #[schemars(with = "String")]
        address: WebAddress,
    },
    /// Type text into the focused field.
    Type {
        /// Literal text to type.
        text: String,
    },
    /// Press a key, optionally with modifiers held.
    Hotkey {
        /// Modifiers to hold.
        #[serde(default)]
        modifiers: Vec<Modifier>,
        /// Key to press.
        key: Key,
    },
    /// Scroll at a point.
    Scroll {
        /// Where the pointer should be while scrolling.
        at: Point,
        /// Lines to scroll. Positive scrolls down.
        lines: i32,
    },
}

impl Action {
    /// Returns whether the action only draws on the overlay.
    #[must_use]
    pub const fn is_visual(&self) -> bool {
        matches!(self, Self::Annotate { .. } | Self::ClearOverlay)
    }
}

/// Describes the action for the confirmation prompt and the action log.
impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Annotate { label: Some(label), .. } => {
                write!(f, "Highlight \u{201c}{label}\u{201d}")
            }
            Self::Annotate { label: None, .. } => f.write_str("Highlight an area"),
            Self::ClearOverlay => f.write_str("Clear highlights"),
            Self::Click { button: MouseButton::Right, .. } => f.write_str("Right-click"),
            Self::Click { double: true, .. } => f.write_str("Double-click"),
            Self::Click { .. } => f.write_str("Click"),
            // The name is what the agent says, not what is going to open.
            Self::OpenApp { .. } => f.write_str("Open an application"),
            // The rest of the address can hold what the user searches for.
            Self::OpenWebsite { address } => write!(f, "Open {}", address.site()),
            Self::Type { text } => write!(f, "Type {} characters", text.chars().count()),
            Self::Hotkey { modifiers, key } => {
                f.write_str("Press ")?;
                for modifier in modifiers {
                    write!(f, "{modifier:?}+")?;
                }
                match key {
                    Key::Char(c) => write!(f, "{}", c.to_uppercase()),
                    named => write!(f, "{named:?}"),
                }
            }
            Self::Scroll { lines, .. } if *lines < 0 => f.write_str("Scroll up"),
            Self::Scroll { .. } => f.write_str("Scroll down"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_json_a_model_sends() {
        let action: Action =
            serde_json::from_str(r#"{"type":"hotkey","modifiers":["primary"],"key":"s"}"#).unwrap();
        assert_eq!(
            action,
            Action::Hotkey { modifiers: vec![Modifier::Primary], key: Key::Char('s') }
        );

        let action: Action =
            serde_json::from_str(r#"{"type":"hotkey","key":"page_down"}"#).unwrap();
        assert_eq!(action, Action::Hotkey { modifiers: vec![], key: Key::PageDown });
    }

    #[test]
    fn descriptions_never_contain_typed_text() {
        let shown = Action::Type { text: "hunter2".into() }.to_string();
        assert_eq!(shown, "Type 7 characters");
        let address = WebAddress::parse("www.google.com/search?q=hunter2").unwrap();
        assert_eq!(Action::OpenWebsite { address }.to_string(), "Open google.com");
    }
}
