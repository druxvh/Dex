//! The tools a model can call, and their translation into [`Action`]s.
//!
//! Models are far more precise with pixels than with fractions, so tools take pixel
//! coordinates in the frame the model was shown. Everything after this module works with
//! [`Point`]s.

use dex_core::action::{Action, Key, Modifier, MouseButton};
use dex_core::geometry::{Fraction, OutOfBounds, Point, Rect};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value;

/// A tool as described to the model.
pub(crate) struct Definition {
    pub(crate) name: &'static str,
    pub(crate) description: &'static str,
    pub(crate) schema: Value,
}

#[derive(Deserialize, JsonSchema)]
struct PointAt {
    /// Left edge of the area in pixels
    x: f64,
    /// Top edge of the area in pixels
    y: f64,
    /// Width of the area in pixels
    width: f64,
    /// Height of the area in pixels
    height: f64,
    /// A few words shown next to the highlight
    label: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct Click {
    /// Pixels from the left edge of the screenshot
    x: f64,
    /// Pixels from the top edge of the screenshot
    y: f64,
    /// Which button to press. Defaults to the left one
    #[serde(default)]
    button: MouseButton,
    /// Click twice
    #[serde(default)]
    double: bool,
}

#[derive(Deserialize, JsonSchema)]
struct TypeText {
    /// The exact text to type
    text: String,
}

#[derive(Deserialize, JsonSchema)]
struct PressKey {
    /// Keys to hold. "primary" is Command on a Mac and Control elsewhere
    #[serde(default)]
    modifiers: Vec<Modifier>,
    /// A named key such as "enter", or a single character
    key: Key,
}

#[derive(Deserialize, JsonSchema)]
struct Scroll {
    /// Pixels from the left edge of the screenshot
    x: f64,
    /// Pixels from the top edge of the screenshot
    y: f64,
    /// Lines to scroll. Positive scrolls down
    lines: i32,
}

#[derive(Deserialize, JsonSchema)]
struct Nothing {}

/// Returns every tool, always in the same order so that prompt caches stay valid.
pub(crate) fn definitions() -> Vec<Definition> {
    fn define<T: JsonSchema>(name: &'static str, description: &'static str) -> Definition {
        Definition { name, description, schema: schemars::schema_for!(T).to_value() }
    }
    vec![
        define::<PointAt>(
            "point_at",
            "Highlight an area on the user's screen. Use this to show the user where something is.",
        ),
        define::<Nothing>("clear_highlights", "Remove all highlights from the screen."),
        define::<Click>("click", "Click at a position on the screen."),
        define::<TypeText>("type_text", "Type text into the field that has the focus."),
        define::<PressKey>("press_key", "Press a key or a keyboard shortcut."),
        define::<Scroll>("scroll", "Scroll at a position on the screen."),
    ]
}

/// Translates a tool call. The error is written for the model, so that it can correct itself.
pub(crate) fn to_action(name: &str, input: Value, frame: (u32, u32)) -> Result<Action, String> {
    fn parse<T: serde::de::DeserializeOwned>(input: Value) -> Result<T, String> {
        serde_json::from_value(input).map_err(|error| format!("invalid input: {error}"))
    }
    let outside = |error: OutOfBounds| {
        let _ = error;
        format!("that position is outside the {}x{} screenshot", frame.0, frame.1)
    };
    let (width, height) = (f64::from(frame.0), f64::from(frame.1));
    let point = |x: f64, y: f64| Point::new(x / width, y / height).map_err(outside);
    match name {
        "point_at" => {
            let area: PointAt = parse(input)?;
            let start = point(area.x, area.y)?;
            // A highlight that runs off the edge is still useful, so trim it.
            let trim = |start: Fraction, length: f64| {
                Fraction::new(length.clamp(0.0, 1.0 - start.get())).map_err(outside)
            };
            Ok(Action::Annotate {
                area: Rect {
                    x: start.x,
                    y: start.y,
                    width: trim(start.x, area.width / width)?,
                    height: trim(start.y, area.height / height)?,
                },
                label: area.label,
            })
        }
        "clear_highlights" => Ok(Action::ClearOverlay),
        "click" => {
            let Click { x, y, button, double } = parse(input)?;
            Ok(Action::Click { at: point(x, y)?, button, double })
        }
        "type_text" => Ok(Action::Type { text: parse::<TypeText>(input)?.text }),
        "press_key" => {
            let PressKey { modifiers, key } = parse(input)?;
            Ok(Action::Hotkey { modifiers, key })
        }
        "scroll" => {
            let Scroll { x, y, lines } = parse(input)?;
            Ok(Action::Scroll { at: point(x, y)?, lines })
        }
        unknown => Err(format!("there is no tool named {unknown}")),
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const FRAME: (u32, u32) = (1000, 500);

    #[test]
    fn pixels_become_fractions_of_the_frame() {
        let action = to_action("click", json!({"x": 250, "y": 250}), FRAME).unwrap();
        let at = Point::new(0.25, 0.5).unwrap();
        assert_eq!(action, Action::Click { at, button: MouseButton::Left, double: false });
    }

    #[test]
    fn mistakes_are_explained_to_the_model() {
        let error = to_action("click", json!({"x": 1200, "y": 10}), FRAME).unwrap_err();
        assert!(error.contains("1000x500"), "{error}");
        assert!(to_action("click", json!({"x": 10}), FRAME).unwrap_err().contains('y'));
        assert!(to_action("format_disk", json!({}), FRAME).unwrap_err().contains("format_disk"));
    }

    #[test]
    fn highlights_are_trimmed_to_the_screen() {
        let input = json!({"x": 900, "y": 400, "width": 500, "height": 50});
        let Ok(Action::Annotate { area, .. }) = to_action("point_at", input, FRAME) else {
            panic!("expected a highlight")
        };
        assert!((area.width.get() - 0.1).abs() < 1e-9);
    }

    #[test]
    fn every_defined_tool_is_understood() {
        for tool in definitions() {
            if let Err(error) = to_action(tool.name, json!({}), FRAME) {
                assert!(!error.contains("no tool named"), "{}: {error}", tool.name);
            }
            assert_eq!(tool.schema["type"], "object", "{}", tool.name);
        }
    }
}
