//! Drops frames that look the same as the last one sent.

use crate::geometry::Rect;

/// Grid the frame is reduced to before comparing.
const COLUMNS: usize = 64;
const ROWS: usize = 36;

/// Brightness change, out of 255, that marks a cell as different. Hides video noise.
const CELL_THRESHOLD: u8 = 6;

/// A borrowed 32-bit BGRA image.
#[derive(Debug, Clone, Copy)]
pub struct Bgra<'a> {
    data: &'a [u8],
    width: usize,
    height: usize,
    stride: usize,
}

impl<'a> Bgra<'a> {
    /// Wraps a pixel buffer. `stride` is the number of bytes per row.
    ///
    /// Returns `None` if the buffer is empty or too small for the given size.
    #[must_use]
    pub fn new(data: &'a [u8], width: usize, height: usize, stride: usize) -> Option<Self> {
        let row = width.checked_mul(4)?;
        let needed = stride.checked_mul(height.checked_sub(1)?)?.checked_add(row)?;
        (width > 0 && stride >= row && data.len() >= needed).then_some(Self {
            data,
            width,
            height,
            stride,
        })
    }

    /// Returns the image width in pixels.
    #[must_use]
    pub const fn width(&self) -> usize {
        self.width
    }

    /// Returns the image height in pixels.
    #[must_use]
    pub const fn height(&self) -> usize {
        self.height
    }

    /// Returns the blue, green and red values of a pixel.
    ///
    /// # Panics
    ///
    /// Panics if the pixel is outside the image.
    #[must_use]
    pub fn pixel(&self, x: usize, y: usize) -> [u8; 3] {
        assert!(x < self.width && y < self.height, "pixel ({x}, {y}) is outside the image");
        let at = y * self.stride + x * 4;
        [self.data[at], self.data[at + 1], self.data[at + 2]]
    }

    fn luma(&self, x: usize, y: usize) -> u32 {
        let [blue, green, red] = self.pixel(x, y).map(u32::from);
        (red * 77 + green * 150 + blue * 29) >> 8
    }
}

/// How a frame differs from the last one that counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Difference {
    /// Not at all, or only where nothing matters.
    None,
    /// Only where Dex is drawing, or has just stopped to. The frame is worth keeping, but nothing
    /// has reacted.
    Own,
    /// The screen changed.
    Real,
}

/// Compares frames on a coarse brightness grid.
#[derive(Debug, Default)]
pub struct FrameDiffer {
    last: Option<Box<[u8]>>,
    ignore: Option<Rect>,
    own: Option<Rect>,
    /// The last frame worth keeping may show what Dex drew.
    stained: bool,
}

impl FrameDiffer {
    /// Ignores changes inside `area`.
    ///
    /// Dex's own notch is always animating, so without this no frame would ever be idle.
    pub fn ignore(&mut self, area: Option<Rect>) {
        self.ignore = area;
    }

    /// Says where Dex is drawing something that will soon be gone, such as a ring around the
    /// pointer.
    ///
    /// What changes there counts once Dex has stopped drawing and it is still different.
    pub fn set_own(&mut self, area: Option<Rect>) {
        self.own = area;
    }

    /// Compares `frame` with the last one that was [`Difference::Real`].
    pub fn compare(&mut self, frame: Bgra<'_>) -> Difference {
        let mut now = reduce(frame);
        let Some(last) = &self.last else {
            self.last = Some(now);
            return Difference::Real;
        };
        let mut difference = Difference::None;
        for (index, (before, now)) in last.iter().zip(&mut now).enumerate() {
            let (column, row) = (index % COLUMNS, index / COLUMNS);
            let differs =
                before.abs_diff(*now) > CELL_THRESHOLD && !is_within(self.ignore, column, row);
            if is_within(self.own, column, row) {
                if differs {
                    self.stained = true;
                    if difference == Difference::None {
                        difference = Difference::Own;
                    }
                }
                // Dex's drawing must not be what later frames are compared with.
                *now = *before;
            } else if differs {
                difference = Difference::Real;
            }
        }
        if self.own.is_none() && std::mem::take(&mut self.stained) {
            // Whoever looks next must not see a drawing that is long gone.
            difference = difference.max(Difference::Own);
        }
        if difference == Difference::Real {
            self.last = Some(now);
        }
        difference
    }
}

/// Returns whether a grid cell touches `area`.
#[expect(clippy::cast_precision_loss, reason = "grid indices are tiny")]
fn is_within(area: Option<Rect>, column: usize, row: usize) -> bool {
    area.is_some_and(|area| {
        let overlaps = |cell: usize, cells: usize, start: f64, length: f64| {
            let (from, to) = (cell as f64 / cells as f64, (cell + 1) as f64 / cells as f64);
            from < start + length && to > start
        };
        overlaps(column, COLUMNS, area.x.get(), area.width.get())
            && overlaps(row, ROWS, area.y.get(), area.height.get())
    })
}

/// Averages a sparse sample of each grid cell.
fn reduce(frame: Bgra<'_>) -> Box<[u8]> {
    /// Samples per cell and axis. Enough to notice a changed line of text.
    const SAMPLES: usize = 6;
    let mut cells = Vec::with_capacity(COLUMNS * ROWS);
    for row in 0..ROWS {
        for column in 0..COLUMNS {
            let mut sum = 0;
            for sy in 0..SAMPLES {
                let y = (row * SAMPLES + sy) * frame.height / (ROWS * SAMPLES);
                for sx in 0..SAMPLES {
                    let x = (column * SAMPLES + sx) * frame.width / (COLUMNS * SAMPLES);
                    sum += frame.luma(x, y);
                }
            }
            #[expect(clippy::cast_possible_truncation, reason = "an average of u8 values fits u8")]
            cells.push((sum / (SAMPLES * SAMPLES) as u32) as u8);
        }
    }
    cells.into_boxed_slice()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Fraction;

    const W: usize = 640;
    const H: usize = 360;

    fn image(fill: impl Fn(usize, usize) -> u8) -> Vec<u8> {
        (0..H)
            .flat_map(|y| (0..W).map(move |x| (x, y)))
            .flat_map(|(x, y)| [fill(x, y); 4])
            .collect()
    }

    fn frame(data: &[u8]) -> Bgra<'_> {
        Bgra::new(data, W, H, W * 4).unwrap()
    }

    #[test]
    fn idle_screens_are_dropped() {
        let (still, noisy) = (image(|_, _| 100), image(|x, _| 100 + u8::try_from(x % 3).unwrap()));
        let mut differ = FrameDiffer::default();
        assert_eq!(
            differ.compare(frame(&still)),
            Difference::Real,
            "the first frame is always new"
        );
        assert_eq!(differ.compare(frame(&still)), Difference::None);
        assert_eq!(differ.compare(frame(&noisy)), Difference::None);
    }

    #[test]
    fn a_small_change_is_noticed_once() {
        let before = image(|_, _| 30);
        let after =
            image(|x, y| if (300..340).contains(&x) && (200..212).contains(&y) { 230 } else { 30 });
        let mut differ = FrameDiffer::default();
        assert_eq!(differ.compare(frame(&before)), Difference::Real);
        assert_eq!(differ.compare(frame(&after)), Difference::Real);
        assert_eq!(differ.compare(frame(&after)), Difference::None);
    }

    #[test]
    fn the_notch_does_not_count_as_a_change() {
        let mut differ = FrameDiffer::default();
        let fraction = |value| Fraction::new(value).unwrap();
        differ.ignore(Some(Rect {
            x: fraction(0.4),
            y: fraction(0.0),
            width: fraction(0.2),
            height: fraction(0.1),
        }));
        let notch = |x: usize, y: usize| (260..380).contains(&x) && y < 34;
        assert_eq!(differ.compare(frame(&image(|_, _| 30))), Difference::Real);
        assert_eq!(
            differ.compare(frame(&image(|x, y| if notch(x, y) { 200 } else { 30 }))),
            Difference::None
        );
    }

    #[test]
    fn what_dex_draws_is_no_reaction_but_what_stays_there_is() {
        let fraction = |value| Fraction::new(value).unwrap();
        let area = Rect {
            x: fraction(0.4),
            y: fraction(0.4),
            width: fraction(0.2),
            height: fraction(0.2),
        };
        let with = |ring: bool, tick: bool, page: bool| {
            image(move |x, y| match (x, y) {
                (300..340, 160..200) if ring => 200,
                (270..290, 160..180) if tick => 200,
                (0..100, 0..100) if page => 200,
                _ => 30,
            })
        };
        let mut differ = FrameDiffer::default();
        differ.compare(frame(&with(false, false, false)));
        differ.set_own(Some(area));
        assert_eq!(differ.compare(frame(&with(true, false, false))), Difference::Own);
        assert_eq!(differ.compare(frame(&with(true, true, true))), Difference::Real);
        assert_eq!(differ.compare(frame(&with(true, true, true))), Difference::Own);
        differ.set_own(None);
        assert_eq!(differ.compare(frame(&with(false, true, true))), Difference::Real, "a tick");
        assert_eq!(differ.compare(frame(&with(false, true, true))), Difference::None);
    }

    #[test]
    fn a_clean_frame_follows_once_dex_stops_drawing() {
        let at = Fraction::new(0.4).unwrap();
        let size = Fraction::new(0.2).unwrap();
        let area = Rect { x: at, y: at, width: size, height: size };
        let ring =
            image(|x, y| if (300..340).contains(&x) && (160..200).contains(&y) { 200 } else { 30 });
        let clean = image(|_, _| 30);
        let mut differ = FrameDiffer::default();
        differ.compare(frame(&clean));
        differ.set_own(Some(area));
        assert_eq!(differ.compare(frame(&ring)), Difference::Own);
        assert_eq!(differ.compare(frame(&clean)), Difference::None);
        differ.set_own(None);
        assert_eq!(
            differ.compare(frame(&clean)),
            Difference::Own,
            "replaces the one with the ring"
        );
        assert_eq!(differ.compare(frame(&clean)), Difference::None);
    }

    #[test]
    fn undersized_buffers_are_rejected() {
        assert!(Bgra::new(&[0; 10], W, H, W * 4).is_none());
        assert!(Bgra::new(&[], 0, 0, 0).is_none());
    }
}
