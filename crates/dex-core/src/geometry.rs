//! Resolution-independent screen coordinates.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// A coordinate was not a finite number between 0 and 1.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
#[error("coordinate {0} is outside the display (expected 0.0 to 1.0)")]
pub struct OutOfBounds(pub f64);

/// A fraction of the display's width or height, from 0 to 1 inclusive.
///
/// The model sees a downscaled frame, the overlay works in CSS pixels and the OS in
/// points. Fractions are the one unit that means the same thing to all three.
#[derive(Debug, Clone, Copy, PartialEq, PartialOrd, Serialize, Deserialize, JsonSchema, TS)]
#[serde(try_from = "f64", into = "f64")]
#[ts(type = "number")]
pub struct Fraction(#[schemars(range(min = 0.0, max = 1.0))] f64);

impl Fraction {
    /// Creates a fraction.
    ///
    /// # Errors
    ///
    /// Returns [`OutOfBounds`] if `value` is not finite or lies outside `0.0..=1.0`.
    pub fn new(value: f64) -> Result<Self, OutOfBounds> {
        if (0.0..=1.0).contains(&value) { Ok(Self(value)) } else { Err(OutOfBounds(value)) }
    }

    /// Returns the raw value.
    #[must_use]
    pub const fn get(self) -> f64 {
        self.0
    }
}

impl TryFrom<f64> for Fraction {
    type Error = OutOfBounds;
    fn try_from(value: f64) -> Result<Self, Self::Error> {
        Self::new(value)
    }
}

impl From<Fraction> for f64 {
    fn from(value: Fraction) -> Self {
        value.0
    }
}

/// A point on the captured display. The origin is the top-left corner.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
pub struct Point {
    /// Distance from the left edge.
    pub x: Fraction,
    /// Distance from the top edge.
    pub y: Fraction,
}

impl Point {
    /// Creates a point from raw fractions.
    ///
    /// # Errors
    ///
    /// Returns [`OutOfBounds`] if either coordinate is outside the display.
    pub fn new(x: f64, y: f64) -> Result<Self, OutOfBounds> {
        Ok(Self { x: Fraction::new(x)?, y: Fraction::new(y)? })
    }

    /// Converts to whole pixels (or points) on a display of the given size.
    ///
    /// The result is always a valid position: `1.0` maps to the last pixel.
    #[must_use]
    pub fn to_pixels(self, width: u32, height: u32) -> (i32, i32) {
        (scale(self.x, width), scale(self.y, height))
    }
}

fn scale(fraction: Fraction, size: u32) -> i32 {
    let last = f64::from(size.saturating_sub(1));
    #[expect(clippy::cast_possible_truncation, reason = "displays are far narrower than i32::MAX")]
    let pixel = (fraction.get() * last).round() as i32;
    pixel
}

/// An axis-aligned rectangle on the captured display.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema, TS)]
pub struct Rect {
    /// Left edge.
    pub x: Fraction,
    /// Top edge.
    pub y: Fraction,
    /// Width, as a fraction of the display's width.
    pub width: Fraction,
    /// Height, as a fraction of the display's height.
    pub height: Fraction,
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn rejects_values_a_model_might_hallucinate() {
        for bad in [-0.01, 1.01, 640.0, f64::NAN, f64::INFINITY] {
            assert!(Fraction::new(bad).is_err(), "{bad} should be rejected");
        }
        assert!(serde_json::from_str::<Point>(r#"{"x": 512, "y": 0.5}"#).is_err());
    }

    proptest! {
        #[test]
        fn pixels_always_land_on_the_display(
            x in 0.0..=1.0_f64, y in 0.0..=1.0_f64, w in 1..10_000_u32, h in 1..10_000_u32,
        ) {
            let (px, py) = Point::new(x, y)?.to_pixels(w, h);
            prop_assert!(px >= 0 && px < i32::try_from(w)?);
            prop_assert!(py >= 0 && py < i32::try_from(h)?);
        }
    }
}
