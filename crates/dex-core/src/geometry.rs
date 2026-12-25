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
    /// The middle of the display.
    pub const CENTER: Self = Self { x: Fraction(0.5), y: Fraction(0.5) };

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

    /// Converts from pixels (or points) on a display of the given size.
    ///
    /// A position on another display becomes the nearest one on this display.
    #[must_use]
    pub fn from_pixels((x, y): (i32, i32), width: u32, height: u32) -> Self {
        Self { x: unscale(x, width), y: unscale(y, height) }
    }
}

fn unscale(pixel: i32, size: u32) -> Fraction {
    let last = f64::from(size.saturating_sub(1)).max(1.0);
    Fraction((f64::from(pixel) / last).clamp(0.0, 1.0))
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

impl Rect {
    /// Creates the rectangle between two opposite corners.
    #[must_use]
    pub fn between(a: Point, b: Point) -> Self {
        let span = |a: Fraction, b: Fraction| Fraction((a.0 - b.0).abs());
        let least = |a: Fraction, b: Fraction| Fraction(a.0.min(b.0));
        Self {
            x: least(a.x, b.x),
            y: least(a.y, b.y),
            width: span(a.x, b.x),
            height: span(a.y, b.y),
        }
    }

    /// Returns the middle.
    #[must_use]
    pub fn center(self) -> Point {
        let middle = |start: Fraction, length: Fraction| {
            Fraction((start.0 + length.0 / 2.0).clamp(0.0, 1.0))
        };
        Point { x: middle(self.x, self.width), y: middle(self.y, self.height) }
    }

    /// Returns the smallest rectangle that holds both.
    #[must_use]
    pub fn around(self, other: Self) -> Self {
        let end = |start: Fraction, length: Fraction| start.0 + length.0;
        let far = |a: f64, b: f64| Fraction(a.max(b).clamp(0.0, 1.0));
        Self::between(
            Point { x: Fraction(self.x.0.min(other.x.0)), y: Fraction(self.y.0.min(other.y.0)) },
            Point {
                x: far(end(self.x, self.width), end(other.x, other.width)),
                y: far(end(self.y, self.height), end(other.y, other.height)),
            },
        )
    }

    /// Returns the rectangle with a margin on every side, cut off at the edge of the display.
    #[must_use]
    pub fn grown(self, x: f64, y: f64) -> Self {
        let inside = |value: f64| Fraction(value.clamp(0.0, 1.0));
        let (left, top) = (self.x.0, self.y.0);
        let (right, bottom) = (left + self.width.0, top + self.height.0);
        Self::between(
            Point { x: inside(left - x), y: inside(top - y) },
            Point { x: inside(right + x), y: inside(bottom + y) },
        )
    }
}

/// The operating system's number for a display.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(transparent)]
pub struct DisplayId(pub u32);

/// Where a display is on the desktop, in the units the mouse moves in. The main one begins at
/// 0, 0, and others may be left of it or above it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Display {
    /// Which one it is.
    pub id: DisplayId,
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
}

impl Display {
    /// Returns where a point of this display is on the desktop.
    #[must_use]
    pub fn locate(self, point: Point) -> (i32, i32) {
        let (x, y) = point.to_pixels(self.width, self.height);
        (self.x.saturating_add(x), self.y.saturating_add(y))
    }

    /// Returns the point of this display that is the nearest to a place on the desktop.
    #[must_use]
    pub fn nearest(self, (x, y): (i32, i32)) -> Point {
        let here = (x.saturating_sub(self.x), y.saturating_sub(self.y));
        Point::from_pixels(here, self.width, self.height)
    }

    /// Returns whether a place on the desktop is on this display.
    #[must_use]
    pub fn contains(self, place: (i32, i32)) -> bool {
        self.locate(self.nearest(place)) == place
    }

    /// Returns the part of this display between the edges left, top, right and bottom.
    #[must_use]
    pub fn area(self, [left, top, right, bottom]: [i32; 4]) -> Rect {
        Rect::between(self.nearest((left, top)), self.nearest((right, bottom)))
    }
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

    #[test]
    fn a_point_stays_on_its_own_display() {
        // Left of the main display and a little higher, as people place a second one.
        let left = Display { id: DisplayId(2), x: -1920, y: -180, width: 1920, height: 1080 };
        let main = Display { id: DisplayId(1), x: 0, y: 0, width: 1440, height: 900 };
        assert_eq!(left.locate(Point::new(0.0, 0.0).unwrap()), (-1920, -180));
        assert_eq!(left.locate(Point::new(1.0, 1.0).unwrap()), (-1, 899));
        assert!(left.contains((-1, 899)) && !main.contains((-1, 899)));
        assert!(main.contains((0, 0)) && !left.contains((0, 0)));
        // From the main display, the way there begins where the two meet.
        assert_eq!(left.locate(left.nearest((700, 400))), (-1, 400));
        let window = left.area([-960, -180, 300, 360]);
        assert!((window.center().x.get() - 0.75).abs() < 0.001, "{window:?}");
    }

    #[test]
    fn a_margin_stops_at_the_edge_of_the_display() {
        let corner = Point::new(0.02, 0.5).unwrap();
        let grown = Rect::between(corner, corner).grown(0.1, 0.1);
        assert_eq!((grown.x.get(), grown.y.get()), (0.0, 0.4));
        assert!((grown.width.get() - 0.12).abs() < 1e-9 && (grown.height.get() - 0.2).abs() < 1e-9);
    }

    proptest! {
        #[test]
        fn pixels_survive_the_way_there_and_back(
            x in 0..5_000_i32, y in 0..3_000_i32,
        ) {
            prop_assert_eq!(Point::from_pixels((x, y), 5_000, 3_000).to_pixels(5_000, 3_000), (x, y));
            // Another display can have any position.
            let _ = Point::from_pixels((x - 9_000, y + 9_000), 5_000, 3_000);
        }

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
