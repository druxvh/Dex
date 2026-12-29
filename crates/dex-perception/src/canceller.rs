//! Takes what the speakers play out of what the microphone picks up.
//!
//! The usual echo cancellers are made for calls. They silence whatever may be echo, and with it
//! most of what somebody says at the same time. Here the voice matters more than the silence: a
//! small filter for each frequency learns how a sound gets from the speakers to the microphone, and
//! only that is subtracted. What is left of a video is so faint that the voice over it is as clear as
//! without one. Whether there is a voice at all follows from how much more is left than the filter
//! can explain.

use std::collections::VecDeque;
use std::fmt;

use dex_core::media::MIC_SAMPLE_RATE;

use crate::spectrum::{BINS, Bin, HOP, SIZE, Spectra};

const MILLISECOND: usize = MIC_SAMPLE_RATE as usize / 1_000;

/// Steps of 8 ms after a sound in which its echo is taken out: the first way and those off the walls.
const TAPS: usize = 20;
/// Latest echo that is looked for, in steps. Wireless speakers take about a quarter of a second.
const LAGS: usize = 64;
/// Steps that are covered before the echo begins, because nobody knows that exactly.
const AHEAD: usize = 3;

/// How unsure the filter is of itself at the beginning. The echo is about as loud as the sound.
const UNSURE: f32 = 1.0;
/// How much of what it knows gets old in one step.
const AGES: f32 = 1e-3;
/// The same if what is left still has something in common with the sound, for each part of it above
/// `USUAL`. Then somebody has moved, or changed the volume.
const LEARNS: f32 = 0.2;
const USUAL: f32 = 0.25;
/// Part of an echo that no filter finds, because small speakers distort: 20 dB less.
const DISTORTED: f32 = 0.01;
/// How fast an echo dies away in a room, for each step.
const FADES: f32 = 0.9;

/// The frequencies of voices, from 300 to 3,750 Hz.
const VOICES: std::ops::Range<usize> = 10..120;
/// Steps that are looked at together to find out whether somebody speaks: 32 ms.
const LOOK: usize = 4;
/// How much more than the echo has to be left if somebody speaks, in decibels: from the first on it
/// is possible and from the second on certain.
const SPEAKS: (f32, f32) = (-2.0, 2.0);

/// Sound of the speakers in stock, in case some of it comes late.
const STOCK: usize = 30 * MILLISECOND;
/// The devices do not share a clock. With so much more than that in stock it is time to skip some.
const SURPLUS: usize = 60 * MILLISECOND;
/// Silence of the speakers after which there is nothing to take out any more: longer than the latest
/// echo, so that the filter begins with nothing in mind the next time.
const SILENCE: usize = 700 * MILLISECOND;

/// One frequency, and how it gets from the speakers to the microphone.
///
/// This is a Kalman filter. Slices of speech that follow each other are much alike, so it has to
/// know how its doubts about one of them are linked to those about the others. Without that it would
/// take seconds to learn and not half a second.
#[derive(Clone)]
struct Way {
    /// What each of the last slices contributes to the echo, as real and imaginary parts.
    weights: [[f32; TAPS]; 2],
    /// How far off the weights can be: a matrix that is its own mirror image.
    doubts: [[[f32; TAPS]; TAPS]; 2],
    /// Energy of what is left, which is somebody's voice or noise.
    left: f32,
    /// What that has in common with the sound, and the energy of both.
    common: Bin,
    energies: [f32; 2],
}

/// What a filter makes of one slice of one frequency.
struct Taken {
    left: Bin,
    echo: Bin,
    /// Energy of the echo that it may have missed.
    missed: f32,
}

impl Way {
    const NEW: Self = {
        let mut unsure = [[0.0; TAPS]; TAPS];
        let mut tap = 0;
        while tap < TAPS {
            unsure[tap][tap] = UNSURE;
            tap += 1;
        }
        Self {
            weights: [[0.0; TAPS]; 2],
            doubts: [unsure, [[0.0; TAPS]; TAPS]],
            left: 0.0,
            common: Bin::ZERO,
            energies: [0.0; 2],
        }
    };

    /// Takes the echo of `played`, the newest slice first, out of `recorded`, and learns from it.
    fn take(&mut self, played: &[[f32; TAPS]; 2], recorded: Bin) -> Taken {
        let [re, im] = played;
        let [w_re, w_im] = &mut self.weights;
        let [p_re, p_im] = &mut self.doubts;

        let mut echo = Bin::ZERO;
        for tap in 0..TAPS {
            echo.re += w_re[tap] * re[tap] - w_im[tap] * im[tap];
            echo.im += w_re[tap] * im[tap] + w_im[tap] * re[tap];
        }
        let left = recorded - echo;

        // How much the doubts matter for this slice.
        let (mut g_re, mut g_im) = ([0.0; TAPS], [0.0; TAPS]);
        for other in 0..TAPS {
            let (row_re, row_im) = (&p_re[other], &p_im[other]);
            let (x, y) = (re[other], im[other]);
            for tap in 0..TAPS {
                g_re[tap] += row_re[tap] * x - row_im[tap] * y;
                g_im[tap] -= row_re[tap] * y + row_im[tap] * x;
            }
        }
        let mut missed = 0.0;
        for tap in 0..TAPS {
            missed += re[tap] * g_re[tap] - im[tap] * g_im[tap];
        }
        let missed = missed.max(0.0);

        let energy = left.energy();
        self.left = 0.8 * self.left + 0.2 * energy;
        let first = Bin { re: re[AHEAD], im: im[AHEAD] };
        let ages = AGES
            + LEARNS * (link(&mut self.common, &mut self.energies, first, left) - USUAL).max(0.0);

        // The louder something else is, the less there is to learn from this slice.
        let trust = 1.0 / (missed + self.left + 1e-7);
        for tap in 0..TAPS {
            w_re[tap] += (g_re[tap] * left.re - g_im[tap] * left.im) * trust;
            w_im[tap] += (g_re[tap] * left.im + g_im[tap] * left.re) * trust;
        }
        for tap in 0..TAPS {
            let (x, y) = (g_re[tap] * trust, g_im[tap] * trust);
            let (row_re, row_im) = (&mut p_re[tap], &mut p_im[tap]);
            for other in 0..TAPS {
                row_re[other] -= x * g_re[other] + y * g_im[other];
                row_im[other] -= y * g_re[other] - x * g_im[other];
            }
            let weight = w_re[tap] * w_re[tap] + w_im[tap] * w_im[tap];
            row_re[tap] = row_re[tap].max(0.0) + ages * weight + 1e-9;
        }
        Taken { left, echo, missed }
    }
}

/// Returns how much what is left has in common with the sound lately, from 0 to 1.
fn link(common: &mut Bin, energies: &mut [f32; 2], played: Bin, left: Bin) -> f32 {
    const KEEPS: f32 = 0.9;
    *common = *common * KEEPS + played.conj() * left * (1.0 - KEEPS);
    let [of_played, of_left] = energies;
    *of_played = KEEPS * *of_played + (1.0 - KEEPS) * played.energy();
    *of_left = KEEPS * *of_left + (1.0 - KEEPS) * left.energy();
    common.energy() / (*of_played * *of_left + 1e-12)
}

/// Finds out how late an echo is: where the sound and the recording have most in common.
struct Delay {
    /// How many steps, without [`AHEAD`].
    steps: usize,
    /// For each lag and each frequency.
    common: Vec<[Bin; VOICES.end]>,
    of_played: Vec<[f32; VOICES.end]>,
    of_recorded: [f32; VOICES.end],
    /// Another delay that would be better, and for how many steps it has been.
    rival: (usize, u8),
}

impl Delay {
    fn new() -> Self {
        Self {
            steps: 0,
            common: vec![[Bin::ZERO; VOICES.end]; LAGS],
            of_played: vec![[0.0; VOICES.end]; LAGS],
            of_recorded: [0.0; VOICES.end],
            rival: (0, 0),
        }
    }

    /// Takes in the next slice. `played` returns the one of so many steps ago. Returns whether the
    /// echo is somewhere else than it was.
    fn follow<'a>(
        &mut self,
        played: impl Fn(usize) -> &'a [Bin; BINS],
        recorded: &[Bin; BINS],
    ) -> bool {
        const KEEPS: f32 = 0.96;
        /// How much has to be in common, how much more than where it was, and for how long.
        const CLEAR: f32 = 0.12;
        const CLEARER: f32 = 1.3;
        const STEADY: u8 = 12;

        for bin in VOICES {
            self.of_recorded[bin] =
                KEEPS * self.of_recorded[bin] + (1.0 - KEEPS) * recorded[bin].energy();
        }
        let mut shares = [0.0_f32; LAGS];
        for (lag, share) in shares.iter_mut().enumerate() {
            let slice = played(lag);
            let (common, energies) = (&mut self.common[lag], &mut self.of_played[lag]);
            for bin in VOICES {
                common[bin] =
                    common[bin] * KEEPS + slice[bin].conj() * recorded[bin] * (1.0 - KEEPS);
                energies[bin] = KEEPS * energies[bin] + (1.0 - KEEPS) * slice[bin].energy();
                *share += common[bin].energy() / (energies[bin] * self.of_recorded[bin] + 1e-12);
            }
            #[expect(clippy::cast_precision_loss, reason = "it is about a hundred")]
            let count = VOICES.len() as f32;
            *share /= count;
        }
        let best = (0..LAGS).max_by(|a, b| shares[*a].total_cmp(&shares[*b])).unwrap_or(0);
        let around = self.steps + AHEAD - 1..=self.steps + AHEAD + 1;
        let now = around.filter_map(|lag| shares.get(lag)).copied().fold(0.0, f32::max);
        let wanted = best.saturating_sub(AHEAD);
        let is_better =
            wanted.abs_diff(self.steps) > 1 && shares[best] > CLEAR && shares[best] > CLEARER * now;
        if !is_better {
            self.rival = (0, 0);
            return false;
        }
        let since = if self.rival.0.abs_diff(wanted) <= 1 { self.rival.1 } else { 0 };
        self.rival = (wanted, since + 1);
        if self.rival.1 < STEADY {
            return false;
        }
        self.steps = wanted;
        self.rival = (0, 0);
        true
    }
}

/// Knows how loud what is left would be without anybody who speaks.
struct Presence {
    /// Steps since the last look, and what they had: energy left, and energy explained.
    steps: usize,
    sums: [f32; 2],
    lately: [f32; 2],
    /// The echo, which fades slowly.
    echo: f32,
    /// The noise in the room.
    noise: f32,
    share: f32,
}

impl Presence {
    const NEW: Self =
        Self { steps: 0, sums: [0.0; 2], lately: [0.0; 2], echo: 0.0, noise: 1e-3, share: 0.0 };

    /// Takes in one step: the energy that is left, that of the echo and what of it may be missed.
    fn look(&mut self, left: f32, echo: f32, missed: f32) {
        self.echo = (self.echo * FADES).max(echo);
        self.sums[0] += left;
        self.sums[1] += missed + DISTORTED * self.echo;
        self.steps += 1;
        if self.steps < LOOK {
            return;
        }
        for (lately, sum) in self.lately.iter_mut().zip(self.sums) {
            *lately = 0.4 * *lately + 0.6 * sum;
        }
        let [left, explained] = self.lately;
        // It grows slowly, so a voice does not count as noise.
        self.noise = (self.noise * 1.02).min(left.max(1e-6));
        let more = 10.0 * (left / (explained + 1.5 * self.noise + 1e-5)).log10();
        self.share = ((more - SPEAKS.0) / (SPEAKS.1 - SPEAKS.0)).clamp(0.0, 1.0);
        (self.steps, self.sums) = (0, [0.0; 2]);
    }
}

/// A recording without what the speakers have played.
#[derive(Debug, PartialEq)]
pub(crate) struct Clean {
    pub(crate) samples: Vec<i16>,
    /// How likely it is that there is more in it than the rest of an echo, from 0 to 1.
    pub(crate) presence: f32,
}

/// Takes one known sound out of a recording, for as long as that sound goes on.
///
/// There must be only one such sound. Dex's own voice takes another way than what macOS hands out of
/// everything that plays, and the filter can only follow one of them.
pub(crate) struct Canceller {
    spectra: Spectra,
    ways: Vec<Way>,
    delay: Delay,
    presence: Presence,
    /// The last slices of the sound, and which of them is the newest.
    past: Vec<[Bin; BINS]>,
    newest: usize,
    played: VecDeque<f32>,
    recorded: VecDeque<f32>,
    /// How long the recording waits for the sound.
    hold: usize,
    /// Silent samples since the last sound.
    quiet: usize,
    is_running: bool,
    /// Samples that somebody else has returned already.
    skip: usize,
}

impl fmt::Debug for Canceller {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Canceller").field("delay", &self.delay.steps).finish_non_exhaustive()
    }
}

impl Canceller {
    /// Prepares for a sound that is known at most so many milliseconds after its echo.
    pub(crate) fn new(late: usize) -> Self {
        let hold = late * MILLISECOND + STOCK;
        Self {
            spectra: Spectra::new(),
            ways: vec![Way::NEW; BINS],
            delay: Delay::new(),
            presence: Presence::NEW,
            past: vec![[Bin::ZERO; BINS]; LAGS + TAPS],
            newest: 0,
            played: vec![0.0; STOCK].into(),
            recorded: vec![0.0; hold].into(),
            hold,
            quiet: SILENCE,
            is_running: false,
            skip: 0,
        }
    }

    /// Returns whether there is something to take out.
    pub(crate) const fn is_needed(&self) -> bool {
        self.quiet < SILENCE
    }

    /// Takes in what the speakers have played, also if that is silence.
    pub(crate) fn played(&mut self, samples: &[i16]) {
        let is_silent = samples.iter().all(|sample| *sample == 0);
        self.quiet = if is_silent { self.quiet.saturating_add(samples.len()) } else { 0 };
        self.played.extend(samples.iter().map(|sample| f32::from(*sample) / 32_768.0));
        if self.played.len() > STOCK + SURPLUS {
            self.played.drain(..self.played.len() - STOCK);
            self.forget();
        }
    }

    /// Goes to work. Until now, somebody else has returned everything.
    pub(crate) fn start(&mut self) {
        self.is_running = true;
        self.skip = self.recorded.len() + SIZE - HOP;
    }

    /// Takes in what the microphone has recorded, and returns what is ready of it without the echo,
    /// or `None` if it is not at work.
    pub(crate) fn recorded(&mut self, samples: &[i16]) -> Option<Clean> {
        self.recorded.extend(samples.iter().map(|sample| f32::from(*sample) / 32_768.0));
        if !self.is_running {
            // Both go on together, so that everything it has learned is still true the next time.
            let old = self.recorded.len().saturating_sub(self.hold);
            self.recorded.drain(..old);
            self.refill(old);
            self.played.drain(..old);
            return None;
        }
        let mut clean = Vec::with_capacity(samples.len() + HOP);
        while self.recorded.len() >= self.hold + HOP {
            self.step(&mut clean);
        }
        Some(self.without_known(clean))
    }

    /// Returns what is still held back, and rests.
    pub(crate) fn finish(&mut self) -> Clean {
        self.is_running = false;
        let (recorded, played) = (self.recorded.clone(), self.played.clone());
        let rest = recorded.len() + SIZE - HOP;
        self.recorded.extend(std::iter::repeat_n(0.0, SIZE));
        self.played.extend(std::iter::repeat_n(0.0, rest + SIZE));
        let mut clean = Vec::with_capacity(rest + HOP);
        while clean.len() < rest {
            self.step(&mut clean);
        }
        clean.truncate(rest);
        (self.recorded, self.played) = (recorded, played);
        self.spectra.clear();
        self.without_known(clean)
    }

    fn without_known(&mut self, mut samples: Vec<i16>) -> Clean {
        let known = self.skip.min(samples.len());
        self.skip -= known;
        samples.drain(..known);
        Clean { samples, presence: self.presence.share }
    }

    /// Makes sure that there are so many samples of the sound. If there are not, they are late, and
    /// from now on there is more time for them.
    fn refill(&mut self, count: usize) {
        if self.played.len() < count {
            self.played.extend(std::iter::repeat_n(0.0, count + STOCK - self.played.len()));
            self.forget();
        }
    }

    /// Learns everything anew, because the sound comes at another time from now on.
    fn forget(&mut self) {
        self.ways.fill(Way::NEW);
    }

    /// Takes the echo out of the next [`HOP`] samples.
    fn step(&mut self, clean: &mut Vec<i16>) {
        self.refill(HOP);
        let mut played = [0.0; HOP];
        let mut recorded = [0.0; HOP];
        for (to, from) in played.iter_mut().zip(self.played.drain(..HOP)) {
            *to = from;
        }
        for (to, from) in recorded.iter_mut().zip(self.recorded.drain(..HOP)) {
            *to = from;
        }

        self.newest = (self.newest + self.past.len() - 1) % self.past.len();
        let recorded = self.spectra.split(&played, &recorded, &mut self.past[self.newest]);
        let (past, newest) = (&self.past, self.newest);
        let ago = |steps: usize| &past[(newest + steps) % past.len()];
        if self.delay.follow(ago, &recorded) {
            self.ways.fill(Way::NEW);
        }

        let slices: [&[Bin; BINS]; TAPS] = std::array::from_fn(|tap| ago(self.delay.steps + tap));
        let mut rest = [Bin::ZERO; BINS];
        let [mut left, mut echo, mut missed] = [0.0; 3];
        for (bin, way) in self.ways.iter_mut().enumerate() {
            let sound = [slices.map(|slice| slice[bin].re), slices.map(|slice| slice[bin].im)];
            let taken = way.take(&sound, recorded[bin]);
            rest[bin] = taken.left;
            if VOICES.contains(&bin) {
                left += taken.left.energy();
                echo += taken.echo.energy();
                missed += taken.missed;
            }
        }
        self.presence.look(left, echo, missed);
        #[expect(clippy::cast_possible_truncation, reason = "`as` stops at the limits")]
        clean.extend(self.spectra.join(&rest).map(|sample| (sample * 32_768.0) as i16));
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const BLOCK: usize = 10 * MILLISECOND;
    const SECOND: usize = 1_000 * MILLISECOND;

    /// Something like speech: no two moments of it are alike, and it comes in bursts.
    fn babble(seed: u32, length: usize) -> Vec<i16> {
        let mut state = seed;
        let mut next = || {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            f32::from(state.to_be_bytes()[0].cast_signed()) / 128.0
        };
        let mut last = 0.0;
        (0..length)
            .map(|at| {
                last = 0.7 * last + 0.3 * next();
                let is_loud = at / (90 * MILLISECOND) % 3 != 2;
                #[expect(clippy::cast_possible_truncation, reason = "it is far from the limits")]
                let sample = (last * if is_loud { 12_000.0 } else { 600.0 }) as i16;
                sample
            })
            .collect()
    }

    /// The sound comes back from the desk and from a wall, `late` samples later.
    fn echo(played: &[i16], late: usize, volume: f32) -> Vec<i16> {
        let ago = |at: usize, by: usize| at.checked_sub(by).map_or(0.0, |at| f32::from(played[at]));
        #[expect(clippy::cast_possible_truncation, reason = "it is far from the limits")]
        let mixed = |at| {
            let (first, desk, wall) = (ago(at, late), ago(at, late + 30), ago(at, late + 700));
            (volume * (first + 0.3 * desk - 0.2 * wall)) as i16
        };
        (0..played.len()).map(mixed).collect()
    }

    fn energy(samples: &[i16]) -> f64 {
        samples.iter().map(|sample| f64::from(*sample).powi(2)).sum::<f64>().max(1.0)
    }

    /// Plays and records both, from the first sample on. Returns what is left, in line with the
    /// recording, and how present somebody seemed in each block.
    fn run(canceller: &mut Canceller, played: &[i16], recorded: &[i16]) -> (Vec<i16>, Vec<f32>) {
        let (mut left, mut presence) = (Vec::new(), Vec::new());
        canceller.start();
        left.resize(canceller.hold + SIZE - HOP - canceller.skip, 0);
        for (played, recorded) in blocks(played).zip(blocks(recorded)) {
            canceller.played(played);
            let clean = canceller.recorded(recorded).unwrap();
            left.extend(clean.samples);
            presence.push(clean.presence);
        }
        left.extend(canceller.finish().samples);
        (left, presence)
    }

    fn blocks(samples: &[i16]) -> impl Iterator<Item = &[i16; BLOCK]> {
        samples.as_chunks().0.iter()
    }

    fn add(one: &[i16], other: &[i16]) -> Vec<i16> {
        one.iter().zip(other).map(|(a, b)| a.saturating_add(*b)).collect()
    }

    #[test]
    fn a_video_goes_away_and_the_voice_over_it_stays() {
        let played = babble(1, 6 * SECOND);
        let echo = echo(&played, 20 * MILLISECOND, 0.8);
        // Somebody begins to speak in the fourth second, and is not as loud as the video.
        let begin = 3 * SECOND;
        let mut voice = vec![0; begin];
        voice.extend(babble(2, 3 * SECOND).iter().map(|sample| sample / 3));

        let (left, presence) = run(&mut Canceller::new(70), &played, &add(&echo, &voice));
        assert_eq!(left.len(), played.len(), "nothing is lost and nothing is there twice");
        let quieter = energy(&echo[SECOND..begin]) / energy(&left[SECOND..begin]);
        assert!(quieter > 200.0, "the video is only {quieter:.0} times weaker");
        let rest: Vec<i16> = left.iter().zip(&voice).map(|(a, b)| a - b).collect();
        let clearer = energy(&voice[begin..]) / energy(&rest[begin..]);
        assert!(clearer > 10.0, "the voice is only {clearer:.0} times stronger than the rest");

        let seen = |from: usize, to: usize| {
            let part = &presence[from / BLOCK..to / BLOCK];
            part.iter().filter(|share| **share > 0.5).count() * 100 / part.len()
        };
        assert!(seen(SECOND / 2, begin) < 3, "nobody has said anything yet");
        assert!(seen(begin + SECOND / 5, 6 * SECOND) > 60, "now somebody has");
    }

    #[test]
    fn it_finds_the_echo_of_wireless_speakers() {
        let played = babble(3, 4 * SECOND);
        let echo = echo(&played, 260 * MILLISECOND, 0.8);
        let (left, _) = run(&mut Canceller::new(70), &played, &echo);
        let quieter = energy(&echo[2 * SECOND..]) / energy(&left[2 * SECOND..]);
        assert!(quieter > 200.0, "only {quieter:.0} times weaker");
    }

    #[test]
    fn it_gets_used_to_another_volume() {
        let played = babble(4, 6 * SECOND);
        let (loud, soft) = (echo(&played, 0, 0.8), echo(&played, 0, 0.4));
        let echo = [&loud[..2 * SECOND], &soft[2 * SECOND..]].concat();
        let (left, _) = run(&mut Canceller::new(70), &played, &echo);
        let quieter = energy(&echo[4 * SECOND..]) / energy(&left[4 * SECOND..]);
        assert!(quieter > 30.0, "only {quieter:.0} times weaker");
    }

    #[test]
    fn it_goes_on_if_some_of_the_sound_never_comes() {
        let played = babble(5, 6 * SECOND);
        let echo = echo(&played, 20 * MILLISECOND, 0.8);
        let mut canceller = Canceller::new(70);
        canceller.start();
        let mut left = Vec::new();
        let gap = 2 * SECOND..2 * SECOND + 50 * MILLISECOND;
        for (at, (sound, echo)) in blocks(&played).zip(blocks(&echo)).enumerate() {
            if !gap.contains(&(at * BLOCK)) {
                canceller.played(sound);
            }
            left.extend(canceller.recorded(echo).unwrap().samples);
        }
        let quieter = energy(&echo[4 * SECOND..5 * SECOND]) / energy(&left[4 * SECOND..5 * SECOND]);
        assert!(quieter > 30.0, "only {quieter:.0} times weaker");
    }

    #[test]
    fn what_it_has_learned_is_still_true_after_a_rest() {
        let sentence = babble(6, 2 * SECOND);
        let played = [&sentence[..], &vec![0; 2 * SECOND], &sentence].concat();
        let echo = echo(&played, 15 * MILLISECOND, 0.8);
        let mut canceller = Canceller::new(10);
        let mut left = Vec::new();
        for (sound, echo) in blocks(&played).zip(blocks(&echo)) {
            canceller.played(sound);
            match (canceller.is_needed(), canceller.is_running) {
                (true, false) => {
                    canceller.start();
                }
                (false, true) => left.extend(canceller.finish().samples),
                _ => {}
            }
            match canceller.recorded(echo) {
                Some(clean) => left.extend(clean.samples),
                None => left.extend(echo), // the way without an echo canceller
            }
        }
        left.extend(canceller.finish().samples);
        assert_eq!(left.len(), played.len());
        // The first moment is on its way before anybody knows that something plays.
        let again = 4 * SECOND + 20 * MILLISECOND..4 * SECOND + SECOND / 4;
        let quieter = energy(&echo[again.clone()]) / energy(&left[again]);
        assert!(quieter > 100.0, "only {quieter:.0} times weaker from the beginning");
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(24))]
        #[test]
        fn everything_comes_back_once_whatever_the_size_of_the_pieces(
            sizes in prop::collection::vec((0_usize..900, 0_usize..900, any::<bool>()), 1..30),
        ) {
            let mut canceller = Canceller::new(20);
            let (mut there, mut back) = (0, 0);
            for (played, recorded, works) in sizes {
                canceller.played(&vec![3; played]);
                match (works, canceller.is_running) {
                    (true, false) => canceller.start(),
                    (false, true) => back += canceller.finish().samples.len(),
                    _ => {}
                }
                there += recorded;
                back += canceller.recorded(&vec![5; recorded]).map_or(recorded, |clean| clean.samples.len());
            }
            if canceller.is_running {
                back += canceller.finish().samples.len();
            }
            prop_assert_eq!(there, back);
        }
    }
}
