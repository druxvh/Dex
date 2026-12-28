//! Finds out when a short video is over.
//!
//! In a feed, a video starts over once it has ended, and nothing on the page says so. Some sites have
//! a slider with the position, and [`Progress`] foresees the end from that. For all others,
//! [`Clip`] compares tiny pictures of the video with those of its opening. Nothing can be recognised in
//! them, and they never leave this computer.

use std::collections::VecDeque;

/// Reads the slider of a player.
#[derive(Debug, Default)]
pub struct Progress {
    /// When it was where, from 0 to 1. Only changes count.
    points: VecDeque<(f32, f32)>,
}

impl Progress {
    /// Points that are enough to tell how fast it moves, and most that are kept.
    const ENOUGH: usize = 4;
    const MOST: usize = 40;
    /// Without a change for so many seconds, it is paused.
    const PAUSED: f32 = 2.5;

    /// Takes in where the slider is at a moment, in seconds. Returns when the video ends, which is
    /// `at` if it has just started over.
    pub fn read(&mut self, at: f32, share: f32) -> Option<f32> {
        if let Some(&(then, last)) = self.points.back() {
            if last >= 0.9 && share <= 0.1 {
                return Some(at);
            }
            // Somebody has moved it, or it was paused.
            if share < last || at - then > Self::PAUSED {
                self.points.clear();
            }
        }
        if self.points.back().is_none_or(|(_, last)| (last - share).abs() > f32::EPSILON) {
            self.points.push_back((at, share));
        }
        if self.points.len() > Self::MOST {
            self.points.pop_front();
        }
        if self.points.len() < Self::ENOUGH {
            return None;
        }
        // The line that fits best through all of them.
        #[expect(clippy::cast_precision_loss, reason = "there are few")]
        let count = self.points.len() as f32;
        let sum = |of: fn(&(f32, f32)) -> f32| self.points.iter().map(of).sum::<f32>() / count;
        let (x, y) = (sum(|point| point.0), sum(|point| point.1));
        let (rise, run) = self.points.iter().fold((0.0, 0.0), |(rise, run), point| {
            let (across, up) = (point.0 - x, point.1 - y);
            (rise + across * up, run + across * across)
        });
        (rise > 0.0).then(|| x + (1.0 - y) * run / rise)
    }
}

/// Columns and rows of a [`Picture`].
pub const GRID: usize = 12;
/// How bright each part of a video is.
pub type Picture = [u8; GRID * GRID];
/// How often to look at a video, in seconds.
pub const LOOK: f32 = 0.08;

/// How a video ended.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum End {
    /// It shows its opening again.
    Restarted,
    /// It has moved, and now it stands still. It has ended on its last picture, or it is paused.
    Frozen,
    /// It has never moved, so it is a photo.
    Photo,
}

// All of these are in seconds.
/// How much of the beginning to remember.
const OPENING: f32 = 0.8;
/// The same if the beginning hardly moves, because it has to be different from the rest.
const LONGEST_OPENING: f32 = 8.0;
/// A longer gap between two pictures of the opening spoils it.
const GAP: f32 = 0.35;
const SHORTEST_CLIP: f32 = 3.0;
const FROZEN: f32 = 5.0;
/// Longer than almost any shot in which nothing moves.
const RESTS: f32 = 1.5;
const PHOTO: f32 = 8.0;

// These are steps of brightness, out of 255.
/// How much an opening has to change.
const CHANGE: f32 = 2.5;
/// Two showings of the same picture can differ by this much.
const NOISE: f32 = 1.0;
/// A part that changes by more than that has moved.
const MOVED: u8 = 3;

/// How much the opening may differ when it comes again: compared to one picture and the next, and
/// compared to any other moment.
const OF_STEP: f32 = 0.7;
const OF_USUAL: f32 = 0.4;
/// Parts that do not count, because the pointer or a button may be there.
const OUTLIERS: usize = 8;

/// Follows one video that has no slider.
///
/// Begin with a new one half a second after the feed has moved, and whenever the video is somewhere
/// else on the screen.
#[derive(Debug, Default)]
pub struct Clip {
    opening: Vec<(f32, Picture)>,
    is_complete: bool,
    recent: VecDeque<(f32, Picture)>,
    /// How much every other moment was different from the opening.
    others: Vec<f32>,
    /// The picture that has not changed since then.
    resting: Option<(f32, Picture)>,
    has_moved: bool,
}

impl Clip {
    /// Begins to watch the same video again, after nobody has seen it for a while. One that stands
    /// still by now was paused, and is no photo.
    #[must_use]
    pub fn again(&self) -> Self {
        Self { has_moved: self.has_moved, ..Self::default() }
    }

    /// Takes in the next picture, also if nothing has changed. `at` only ever grows.
    pub fn look(&mut self, at: f32, picture: Picture) -> Option<End> {
        let (since, still) = *self.resting.get_or_insert((at, picture));
        // Against one and the same picture: a slow zoom changes little from one to the next.
        let moved = still.iter().zip(&picture).filter(|(a, b)| a.abs_diff(**b) > MOVED).count();
        if moved >= 2 {
            (self.resting, self.has_moved) = (Some((at, picture)), true);
        } else if at - since >= if self.has_moved { FROZEN } else { PHOTO } {
            return Some(if self.has_moved { End::Frozen } else { End::Photo });
        }
        let has_gap = self.recent.back().is_some_and(|(last, _)| at - last > GAP);
        self.recent.push_back((at, picture));
        if !self.is_complete {
            self.begin(at, picture, has_gap);
            return None;
        }
        let (Some((first, _)), Some((last, _))) = (self.opening.first(), self.opening.last())
        else {
            return None;
        };
        let (first, last) = (*first, *last);
        let length = last - first;
        while self.recent.get(1).is_some_and(|(then, _)| at - then >= length) {
            self.recent.pop_front();
        }
        if at - first < SHORTEST_CLIP + length {
            return None;
        }
        // Nobody looks at both showings at quite the same moments.
        let (differs, step) = (-3..=3_i8)
            .filter_map(|shift| self.compare(at - last + f32::from(shift) * 0.04))
            .min_by(|a, b| a.0.total_cmp(&b.0))?;
        let usual = median(&self.others).unwrap_or(differs);
        self.others.push(differs);
        let is_opening = differs <= NOISE.max(OF_STEP * step) && differs <= OF_USUAL * usual;
        is_opening.then_some(End::Restarted)
    }

    /// Returns whether nothing has moved for a moment. Somebody has paused it then, most likely.
    #[must_use]
    pub fn rests(&self, at: f32) -> bool {
        self.resting.as_ref().is_some_and(|(since, _)| at - since > RESTS)
    }

    /// Remembers the opening, until there is enough of it to recognise it.
    fn begin(&mut self, at: f32, picture: Picture, has_gap: bool) {
        if has_gap {
            self.opening.clear();
        }
        self.opening.push((at, picture));
        let (first, start) = self.opening[0];
        let differences = self.opening.iter().map(|(_, look)| difference(&start, look));
        let change = differences.fold(0.0, f32::max);
        let length = at - first;
        self.is_complete = length >= LONGEST_OPENING || (length >= OPENING && change >= CHANGE);
    }

    /// Lays the latest pictures over the opening, which was `ago` seconds earlier. Returns how much
    /// they differ, and how much one picture of the opening differs from the next.
    fn compare(&self, ago: f32) -> Option<(f32, f32)> {
        let (mut differs, mut step, mut count) = (0.0, 0.0, 0_u8);
        for (at, picture) in &self.recent {
            let then = at - ago;
            let after = self.opening.partition_point(|(at, _)| *at < then);
            let after = after.clamp(1, self.opening.len().max(2) - 1);
            let Some([(from, a), (to, b)]) = self.opening.get(after - 1..=after) else { continue };
            if then < from - 0.1 || then > to + 0.1 {
                continue;
            }
            differs += difference(a, picture).min(difference(b, picture));
            step += difference(a, b);
            count = count.saturating_add(1);
        }
        let is_enough = usize::from(count) * 2 > self.opening.len();
        is_enough.then(|| (differs / f32::from(count), step / f32::from(count)))
    }
}

/// Returns how much two pictures differ, without the parts that differ most.
fn difference(a: &Picture, b: &Picture) -> f32 {
    const COUNTED: usize = GRID * GRID - OUTLIERS;
    let mut parts: Picture = std::array::from_fn(|part| a[part].abs_diff(b[part]));
    parts.select_nth_unstable(COUNTED);
    let sum: u32 = parts[..COUNTED].iter().map(|part| u32::from(*part)).sum();
    #[expect(clippy::cast_precision_loss, reason = "a sum of few bytes")]
    let average = sum as f32 / COUNTED as f32;
    average
}

fn median(values: &[f32]) -> Option<f32> {
    let mut values = values.to_vec();
    let middle = values.len() / 2;
    (!values.is_empty()).then(|| *values.select_nth_unstable_by(middle, f32::total_cmp).1)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    /// A moment of a video in which shapes move around. `seed` tells which video.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss,
        reason = "brightness from 0 to 255"
    )]
    fn scene(seed: f32, at: f32) -> Picture {
        std::array::from_fn(|part| {
            let (x, y) = ((part % GRID) as f32, (part / GRID) as f32);
            let wave = (x * 0.6 + at * 1.9 + seed).sin() + (y * 0.8 - at * 1.3 * seed.cos()).cos();
            let cut = ((at / 1.7).floor() * 2.4 + seed).sin();
            (120.0 + 45.0 * wave + 25.0 * cut) as u8
        })
    }

    /// Looks at a video of some length, again and again, and returns when it noticed an end.
    fn watch(
        clip: &mut Clip,
        length: f32,
        until: f32,
        video: impl Fn(f32) -> Picture,
    ) -> Option<(f32, End)> {
        let mut at = 0.0;
        while at < until {
            if let Some(end) = clip.look(at, video(at % length)) {
                return Some((at, end));
            }
            at += LOOK;
        }
        None
    }

    #[test]
    fn a_video_is_over_when_its_opening_comes_again() {
        for (seed, length) in [(1.0, 5.2), (2.0, 7.9), (3.0, 12.4)] {
            let video = |at| scene(seed, at);
            let (at, end) = watch(&mut Clip::default(), length, length * 2.0, video).unwrap();
            assert_eq!(end, End::Restarted);
            assert!((length..length + 1.5).contains(&at), "{length} s: noticed after {at} s");
        }
        assert_eq!(watch(&mut Clip::default(), 25.0, 24.5, |at| scene(5.0, at)), None);
    }

    #[test]
    fn what_does_not_move_is_a_photo_or_has_stopped() {
        let photo = watch(&mut Clip::default(), 60.0, 60.0, |_| scene(1.0, 0.0));
        assert!(matches!(photo, Some((at, End::Photo)) if (8.0..8.2).contains(&at)), "{photo:?}");
        // It stops after ten seconds.
        let video = |at: f32| scene(1.0, at.min(10.0));
        let frozen = watch(&mut Clip::default(), 60.0, 60.0, video);
        assert!(
            matches!(frozen, Some((at, End::Frozen)) if (14.9..15.3).contains(&at)),
            "{frozen:?}"
        );
    }

    #[test]
    fn the_pointer_does_not_matter() {
        let video = |at: f32| {
            let mut picture = scene(6.0, at);
            picture[40..44].fill(255);
            picture
        };
        let mut clip = Clip::default();
        let mut at = 0.0;
        while at < 30.0 {
            let showing = at % 12.0;
            // It is only there the second time.
            let picture = if at < 12.0 { scene(6.0, showing) } else { video(showing) };
            if let Some(end) = clip.look(at, picture) {
                assert_eq!(end, End::Restarted);
                assert!((12.0..13.5).contains(&at), "{at}");
                return;
            }
            at += LOOK;
        }
        panic!("it was not noticed");
    }

    #[test]
    fn a_slider_tells_the_end_before_it_comes() {
        // Twenty seconds, in whole percent and only a few times a second, as on YouTube.
        let mut progress = Progress::default();
        let mut seen = None;
        for step in 0_u8..100 {
            let at = f32::from(step) * 0.2;
            seen = progress.read(at, (at / 20.0 * 100.0).floor() / 100.0);
        }
        let end = seen.unwrap();
        assert!((19.5..20.7).contains(&end), "{end}");
        assert_eq!(progress.read(20.0, 0.99), progress.read(20.0, 0.99));
        assert_eq!(progress.read(20.3, 0.0), Some(20.3), "it has started over");
    }

    #[test]
    fn a_slider_that_was_moved_or_paused_begins_anew() {
        let mut progress = Progress::default();
        for step in 0_u8..20 {
            progress.read(f32::from(step) * 0.2, f32::from(step) * 0.01);
        }
        assert_eq!(progress.read(4.2, 0.05), None, "back to the beginning");
        for step in 0_u8..10 {
            progress.read(5.0 + f32::from(step) * 0.2, 0.1 + f32::from(step) * 0.01);
        }
        assert_eq!(progress.read(20.0, 0.2), None, "after a pause");
    }

    proptest! {
        #[test]
        fn nothing_breaks_it(
            looks in prop::collection::vec((0.0_f32..3.0, any::<u8>(), any::<bool>()), 0..60),
        ) {
            let (mut clip, mut progress, mut at) = (Clip::default(), Progress::default(), 0.0);
            for (pause, bright, same) in looks {
                at += pause;
                let picture = if same { [bright; GRID * GRID] } else { scene(1.0, at) };
                let _ = clip.look(at, picture);
                let _ = progress.read(at, f32::from(bright) / 255.0);
            }
        }
    }
}
