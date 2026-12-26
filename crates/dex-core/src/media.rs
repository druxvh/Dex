//! Video frames and audio as they move between loops.

use std::sync::Arc;

use crate::geometry::DisplayId;

/// Sample rate of microphone audio, which is what speech models expect.
pub const MIC_SAMPLE_RATE: u32 = 16_000;

/// Silence, in samples at [`MIC_SAMPLE_RATE`], after which the user counts as done speaking.
///
/// Long enough for a pause between words. Every reply waits for it, but whoever transcribes can
/// use the time: nothing new is said in it.
pub const SPEECH_PAUSE: usize = 9_728;

/// Silence, in samples at [`MIC_SAMPLE_RATE`], after which they may be done.
///
/// Longer than the gaps inside of words. It is the moment to look at what was said: what is clear
/// by then need not wait for the rest of [`SPEECH_PAUSE`].
pub const SHORT_PAUSE: usize = 2_048;

/// Limits that keep a frame at the size every supported model sees it at.
///
/// Vision models silently shrink larger images, which would shift every coordinate they
/// return. These are the limits of the strictest one: the long edge in pixels, and the
/// number of 28-pixel patches.
const MAX_EDGE: u32 = 1568;
const MAX_PATCHES: u32 = 1568;
const PATCH: u32 = 28;

/// A captured screen, already scaled to [`model_size`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Tightly packed BGRA rows.
    pub bgra: Arc<[u8]>,
    /// The display it shows, or `None` if nobody passed that on. Then it is the one that
    /// [`crate::event::DesktopContext::display`] names.
    pub display: Option<DisplayId>,
}

/// Mono 16-bit audio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioChunk {
    /// Samples per second.
    pub sample_rate: u32,
    /// The samples.
    pub samples: Arc<[i16]>,
}

/// Returns the largest size with the same aspect ratio that models do not shrink further.
#[must_use]
pub fn model_size(width: u32, height: u32) -> (u32, u32) {
    let fits = |w: u32, h: u32| {
        let (columns, rows) = (w.div_ceil(PATCH), h.div_ceil(PATCH));
        columns.max(rows) * PATCH <= MAX_EDGE && columns * rows <= MAX_PATCHES
    };
    if width == 0 || height == 0 || fits(width, height) {
        return (width, height);
    }
    let scaled_height = |w: u32| {
        let exact = u64::from(w) * u64::from(height) / u64::from(width);
        u32::try_from(exact).unwrap_or(u32::MAX).max(1)
    };
    // Bisect: a wider image never uses fewer patches.
    let (mut fitting, mut too_wide) = (1, width);
    while too_wide - fitting > 1 {
        let middle = fitting.midpoint(too_wide);
        if fits(middle, scaled_height(middle)) { fitting = middle } else { too_wide = middle }
    }
    (fitting, scaled_height(fitting))
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn small_frames_are_left_alone() {
        assert_eq!(model_size(1024, 768), (1024, 768));
    }

    #[test]
    fn full_hd_shrinks_to_the_documented_size() {
        assert_eq!(model_size(1920, 1080), (1456, 819));
    }

    proptest! {
        #[test]
        fn result_always_fits_and_keeps_its_shape(w in 200..8000_u32, h in 200..8000_u32) {
            let (mw, mh) = model_size(w, h);
            prop_assert!(mw.div_ceil(PATCH) * mh.div_ceil(PATCH) <= MAX_PATCHES);
            prop_assert!(mw.max(mh) <= MAX_EDGE);
            let (before, after) = (f64::from(w) / f64::from(h), f64::from(mw) / f64::from(mh));
            prop_assert!((before / after - 1.0).abs() < 0.02, "{before} became {after}");
        }
    }
}
