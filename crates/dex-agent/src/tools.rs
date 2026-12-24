//! The tools a model can call, and their translation into [`Action`]s.
//!
//! Models are far more precise with whole units than with fractions, so tools take coordinates
//! in the units the model was given with the screenshot. Everything after this module works with
//! [`Point`]s.

use dex_core::action::{Action, Key, Modifier, MouseButton};
use dex_core::geometry::{Fraction, OutOfBounds, Point, Rect};
use schemars::JsonSchema;
use schemars::generate::SchemaSettings;
use serde::Deserialize;
use serde_json::{Map, Value};

/// A tool as described to the model.
pub(crate) struct Definition {
    pub(crate) name: &'static str,
    pub(crate) description: &'static str,
    pub(crate) schema: Value,
}

#[derive(Deserialize, JsonSchema)]
struct PointAt {
    /// Left edge of the area
    x: f64,
    /// Top edge of the area
    y: f64,
    /// Width of the area
    width: f64,
    /// Height of the area
    height: f64,
    /// A few words shown next to the highlight
    label: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct Click {
    /// Distance from the left edge of the screenshot
    x: f64,
    /// Distance from the top edge of the screenshot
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
    /// Which key to press. The names are those of [`Key`]
    #[schemars(
        with = "String",
        description = "One of enter, tab, space, backspace, delete, escape, up, down, left, \
                       right, home, end, page_up, page_down, or a single character"
    )]
    key: Key,
}

#[derive(Deserialize, JsonSchema)]
struct Scroll {
    /// Distance from the left edge of the screenshot
    x: f64,
    /// Distance from the top edge of the screenshot
    y: f64,
    /// Lines to scroll. Positive scrolls down
    lines: i32,
}

#[derive(Deserialize, JsonSchema)]
struct Nothing {}

/// Returns every tool, always in the same order so that prompt caches stay valid.
pub(crate) fn definitions() -> Vec<Definition> {
    fn define<T: JsonSchema>(name: &'static str, description: &'static str) -> Definition {
        let mut settings = SchemaSettings::draft2020_12();
        settings.meta_schema = None;
        settings.inline_subschemas = true;
        let mut schema = settings.into_generator().into_root_schema_for::<T>().to_value();
        simplify(&mut schema);
        Definition { name, description, schema }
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

/// Rewrites a schema with the few keywords that every provider understands.
fn simplify(schema: &mut Value) {
    let Some(object) = schema.as_object_mut() else { return };
    for keyword in ["title", "format", "default"] {
        object.remove(keyword);
    }
    // An optional value may simply be left out.
    if let Some(kind) = object.get("type").and_then(|kind| kind.get(0)).cloned() {
        object.insert("type".into(), kind);
    }
    // An enum whose variants have a description each.
    if let Some(Value::Array(variants)) = object.remove("oneOf") {
        let names = variants.iter().filter_map(|variant| variant.get("const").cloned()).collect();
        object.insert("type".into(), "string".into());
        object.insert("enum".into(), names);
    }
    if let Some(items) = object.get_mut("items") {
        simplify(items);
    }
    if object.get("type").is_some_and(|kind| kind == "object") {
        let properties = object.entry("properties").or_insert_with(|| Value::Object(Map::new()));
        properties.as_object_mut().into_iter().flat_map(Map::values_mut).for_each(simplify);
    }
}

/// Translates a tool call. The error is written for the model, so that it can correct itself.
pub(crate) fn to_action(name: &str, input: Value, frame: (u32, u32)) -> Result<Action, String> {
    fn parse<T: serde::de::DeserializeOwned>(input: Value) -> Result<T, String> {
        serde_json::from_value(input).map_err(|error| format!("invalid input: {error}"))
    }
    let outside = |error: OutOfBounds| {
        let _ = error;
        format!("that position is outside the screenshot, which is {}x{}", frame.0, frame.1)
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
    fn schemas_use_only_what_every_provider_understands() {
        fn check(schema: &Value) {
            for (keyword, value) in schema.as_object().unwrap() {
                match keyword.as_str() {
                    "type" => assert!(value.is_string(), "{schema}"),
                    "description" | "enum" | "required" => {}
                    "items" => check(value),
                    "properties" => value.as_object().unwrap().values().for_each(check),
                    other => panic!("{other} in {schema}"),
                }
            }
        }
        for tool in definitions() {
            check(&tool.schema);
            assert!(tool.schema["properties"].is_object(), "{}", tool.name);
        }
        let click = &definitions()[2].schema["properties"];
        assert_eq!(click["button"]["enum"], json!(["left", "right"]));
    }

    #[test]
    fn every_key_in_the_description_exists() {
        let schema = &definitions()[4].schema["properties"]["key"];
        let description = schema["description"].as_str().unwrap();
        let (keys, _) = description.split_once(", or ").unwrap();
        for key in keys.trim_start_matches("One of ").split([',', ' ', '\n']) {
            if !key.is_empty() {
                let action = to_action("press_key", json!({"key": key}), FRAME);
                assert!(action.is_ok(), "{key}: {action:?}");
            }
        }
        assert!(
            to_action("press_key", json!({"key": "s", "modifiers": ["primary"]}), FRAME).is_ok()
        );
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
