//! Cuts sound into slices of frequencies, and puts them together again.

use std::f32::consts::PI;
use std::ops::{Add, Mul, Sub};

/// Samples in a slice: 32 ms at 16 kHz.
pub(crate) const SIZE: usize = 512;
/// Samples from one slice to the next: 8 ms, so that each sample is in four of them.
pub(crate) const HOP: usize = SIZE / 4;
/// Frequencies in a slice, 31 Hz from each other.
pub(crate) const BINS: usize = SIZE / 2 + 1;

/// Strength and phase of one frequency, as a complex number.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Bin {
    pub(crate) re: f32,
    pub(crate) im: f32,
}

impl Bin {
    pub(crate) const ZERO: Self = Self { re: 0.0, im: 0.0 };

    pub(crate) const fn conj(self) -> Self {
        Self { re: self.re, im: -self.im }
    }

    pub(crate) const fn energy(self) -> f32 {
        self.re * self.re + self.im * self.im
    }
}

impl Add for Bin {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self { re: self.re + other.re, im: self.im + other.im }
    }
}

impl Sub for Bin {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self { re: self.re - other.re, im: self.im - other.im }
    }
}

impl Mul for Bin {
    type Output = Self;

    fn mul(self, other: Self) -> Self {
        Self {
            re: self.re * other.re - self.im * other.im,
            im: self.re * other.im + self.im * other.re,
        }
    }
}

impl Mul<f32> for Bin {
    type Output = Self;

    fn mul(self, factor: f32) -> Self {
        Self { re: self.re * factor, im: self.im * factor }
    }
}

/// Two sounds on their way into slices, and the second one on its way back.
pub(crate) struct Spectra {
    /// How much each sample of a slice counts, so that it begins and ends softly.
    window: [f32; SIZE],
    /// A turn by each fraction of a circle.
    turns: [Bin; SIZE / 2],
    /// The last samples of both.
    first: [f32; SIZE],
    second: [f32; SIZE],
    /// The next samples, which still miss some of their slices.
    joined: [f32; SIZE],
}

impl Spectra {
    pub(crate) fn new() -> Self {
        #[expect(clippy::cast_precision_loss, reason = "they are small")]
        let angle = |index: usize| 2.0 * PI * index as f32 / SIZE as f32;
        Self {
            window: std::array::from_fn(|index| 0.5 - 0.5 * angle(index).cos()),
            turns: std::array::from_fn(|index| {
                let (sin, cos) = angle(index).sin_cos();
                Bin { re: cos, im: -sin }
            }),
            first: [0.0; SIZE],
            second: [0.0; SIZE],
            joined: [0.0; SIZE],
        }
    }

    /// Forgets all sound.
    pub(crate) const fn clear(&mut self) {
        self.first = [0.0; SIZE];
        self.second = [0.0; SIZE];
        self.joined = [0.0; SIZE];
    }

    /// Takes in the next samples of both, and returns the slices that end there: `of_first` and that
    /// of the second.
    pub(crate) fn split(
        &mut self,
        first: &[f32; HOP],
        second: &[f32; HOP],
        of_first: &mut [Bin; BINS],
    ) -> [Bin; BINS] {
        for (all, new) in [(&mut self.first, first), (&mut self.second, second)] {
            all.copy_within(HOP.., 0);
            all[SIZE - HOP..].copy_from_slice(new);
        }
        // Sound has no imaginary part, so both fit into one slice and come out separately.
        let mut both: [Bin; SIZE] = std::array::from_fn(|index| Bin {
            re: self.second[index] * self.window[index],
            im: self.first[index] * self.window[index],
        });
        self.transform(&mut both);
        std::array::from_fn(|bin| {
            let (one, mirrored) = (both[bin], both[(SIZE - bin) % SIZE].conj());
            let (sum, difference) = ((one + mirrored) * 0.5, (one - mirrored) * 0.5);
            of_first[bin] = Bin { re: difference.im, im: -difference.re };
            sum
        })
    }

    /// Puts a slice behind the ones before, and returns the samples that are complete with it. They
    /// are the oldest of the slice.
    pub(crate) fn join(&mut self, slice: &[Bin; BINS]) -> [f32; HOP] {
        // The way back is the way there with everything mirrored.
        let mut all: [Bin; SIZE] = std::array::from_fn(|index| {
            if index < BINS { slice[index].conj() } else { slice[SIZE - index] }
        });
        self.transform(&mut all);
        // The four windows that a sample gets twice add up to 1.5.
        #[expect(clippy::cast_precision_loss, reason = "it is small")]
        let scale = 1.0 / (1.5 * SIZE as f32);
        for (index, joined) in self.joined.iter_mut().enumerate() {
            *joined += all[index].re * self.window[index] * scale;
        }
        let mut ready = [0.0; HOP];
        ready.copy_from_slice(&self.joined[..HOP]);
        self.joined.copy_within(HOP.., 0);
        self.joined[SIZE - HOP..].fill(0.0);
        ready
    }

    /// The fast Fourier transform.
    fn transform(&self, all: &mut [Bin; SIZE]) {
        for index in 0..SIZE {
            let mirrored = index.reverse_bits() >> (usize::BITS - SIZE.trailing_zeros());
            if index < mirrored {
                all.swap(index, mirrored);
            }
        }
        let mut half = 1;
        while half < SIZE {
            for part in all.chunks_exact_mut(2 * half) {
                let (evens, odds) = part.split_at_mut(half);
                let turns = self.turns.iter().step_by(SIZE / (2 * half));
                for ((even, odd), turn) in evens.iter_mut().zip(odds).zip(turns) {
                    let turned = *odd * *turn;
                    (*even, *odd) = (*even + turned, *even - turned);
                }
            }
            half *= 2;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[expect(clippy::cast_precision_loss, reason = "a small number")]
    fn tone(frequency: f32, index: usize) -> f32 {
        (2.0 * PI * frequency * index as f32 / SIZE as f32).cos()
    }

    #[test]
    fn each_tone_is_found_where_it_belongs() {
        let mut spectra = Spectra::new();
        let (mut first, mut second) = ([Bin::ZERO; BINS], [Bin::ZERO; BINS]);
        for hop in 0..4 {
            let samples = |frequency| std::array::from_fn(|at| tone(frequency, hop * HOP + at));
            second = spectra.split(&samples(20.0), &samples(100.0), &mut first);
        }
        let loudest = |slice: &[Bin; BINS]| {
            (0..BINS).max_by(|a, b| slice[*a].energy().total_cmp(&slice[*b].energy())).unwrap()
        };
        assert_eq!((loudest(&first), loudest(&second)), (20, 100));
        assert!(first[100].energy() < 1e-3 && second[20].energy() < 1e-3, "they do not mix");
        // A window of this kind lets half of a tone through.
        assert!((first[20].energy().sqrt() - tone(0.0, 0) * 128.0).abs() < 0.1);
    }

    #[test]
    fn what_was_cut_into_slices_comes_back_as_it_was() {
        let mut spectra = Spectra::new();
        let sound: Vec<f32> = (0..HOP * 40).map(|at| tone(17.3, at) * tone(3.1, at)).collect();
        let mut back = Vec::new();
        for samples in sound.as_chunks::<HOP>().0 {
            let slice = spectra.split(&[0.5; HOP], samples, &mut [Bin::ZERO; BINS]);
            back.extend(spectra.join(&slice));
        }
        let late = SIZE - HOP;
        for (at, sample) in back.iter().enumerate().skip(SIZE) {
            assert!((sample - sound[at - late]).abs() < 1e-4, "{at}");
        }
    }
}
