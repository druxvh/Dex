//! Which displays there are, and where.

use dex_core::geometry::Display;

/// Returns every display, the main one first. Never empty: `main` stands in if the operating
/// system does not say.
#[cfg(target_os = "macos")]
pub(crate) fn all(main: Display) -> Vec<Display> {
    use dex_core::geometry::DisplayId;
    use objc2_core_graphics::{CGDisplayBounds, CGError, CGGetActiveDisplayList};

    /// More than any Mac can drive.
    const MOST: u32 = 16;

    let mut ids = [0; MOST as usize];
    let mut count = 0;
    #[expect(unsafe_code, reason = "the operating system fills in a buffer")]
    // SAFETY: `ids` has room for the `MOST` numbers the function may write, `count` is a valid
    // place for one more, and neither is used by anyone else meanwhile.
    let result = unsafe { CGGetActiveDisplayList(MOST, ids.as_mut_ptr(), &raw mut count) };
    if result != CGError::Success {
        return vec![main];
    }
    let place = |&id: &u32| {
        let bounds = CGDisplayBounds(id);
        #[expect(clippy::cast_possible_truncation, reason = "a desktop is far smaller than that")]
        let whole = |value: f64| value.round() as i32;
        Display {
            id: DisplayId(id),
            x: whole(bounds.origin.x),
            y: whole(bounds.origin.y),
            width: whole(bounds.size.width).unsigned_abs(),
            height: whole(bounds.size.height).unsigned_abs(),
        }
    };
    let mut displays: Vec<_> = ids.iter().take(count as usize).map(place).collect();
    displays.retain(|display| display.width > 0 && display.height > 0);
    displays.sort_by_key(|display| (display.x, display.y) != (0, 0));
    if displays.is_empty() { vec![main] } else { displays }
}

/// Only the main display works on other systems so far.
#[cfg(not(target_os = "macos"))]
pub(crate) fn all(main: Display) -> Vec<Display> {
    vec![main]
}

/// Returns the display that holds the middle of a window, whose edges are left, top, right and
/// bottom.
pub(crate) fn under(displays: &[Display], [left, top, right, bottom]: [i32; 4]) -> Option<Display> {
    let middle = (i32::midpoint(left, right), i32::midpoint(top, bottom));
    displays.iter().copied().find(|display| display.contains(middle))
}

#[cfg(test)]
mod tests {
    use dex_core::geometry::DisplayId;

    use super::*;

    const MAIN: Display = Display { id: DisplayId(1), x: 0, y: 0, width: 1440, height: 900 };
    const ABOVE: Display =
        Display { id: DisplayId(2), x: 200, y: -1080, width: 1920, height: 1080 };

    #[test]
    fn a_window_belongs_to_the_display_with_its_middle() {
        let displays = [MAIN, ABOVE];
        assert_eq!(under(&displays, [0, 25, 1440, 900]), Some(MAIN));
        // Mostly above, with its lower edge on the main display.
        assert_eq!(under(&displays, [300, -900, 1500, 100]), Some(ABOVE));
        // The middle can be where no display is.
        assert_eq!(under(&displays, [-900, -900, -100, -100]), None);
    }

    #[test]
    fn the_main_display_comes_first() {
        let displays = all(MAIN);
        assert_eq!((displays[0].x, displays[0].y), (0, 0), "{displays:?}");
        assert!(displays[0].width > 0 && displays[0].height > 0, "{displays:?}");
    }
}
