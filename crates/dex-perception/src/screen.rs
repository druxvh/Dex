//! Captures one display through the operating system's compositor.
//!
//! libwebrtc's capturer uses `ScreenCaptureKit` on macOS, `Windows.Graphics.Capture` on
//! Windows and `PipeWire` on Linux. This talks to it through `webrtc-sys`, because the `libwebrtc`
//! crate can only choose from a list of displays, and on macOS that list is empty.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use cxx::UniquePtr;
use dex_core::clip::{GRID, Picture};
use dex_core::differ::{Bgra, Difference, FrameDiffer};
use dex_core::geometry::{DisplayId, Rect};
use dex_core::media::{Frame, model_size};
use image::{ImageBuffer, Rgba, imageops};
use tokio::sync::watch;
use tracing::{debug, warn};
use webrtc_sys::desktop_capturer::ffi::{
    DesktopCapturerOptions, DesktopFrame, SourceType, new_desktop_capturer,
};
use webrtc_sys::desktop_capturer::{
    CaptureError, DesktopCapturerCallback, DesktopCapturerCallbackWrapper,
};

/// Time between looks at the screen. Models read screens, they do not watch films.
const INTERVAL: Duration = Duration::from_millis(200);
/// Time between looks right after something changed. The agent waits for the screen to come to
/// rest after each action, so it has to notice that soon.
const BUSY_INTERVAL: Duration = Duration::from_millis(80);
/// Time between looks at whether anyone wants to see the screen again.
const REST_INTERVAL: Duration = Duration::from_millis(40);
/// Time between looks while somebody glances at a part of the screen: see [`Glance`].
const GLANCE_INTERVAL: Duration = Duration::from_millis(70);
/// Without a new wish for that long, nobody glances any more.
const GLANCE_ENDS: Duration = Duration::from_secs(2);
/// How long after a change the screen counts as busy.
const BUSY: Duration = Duration::from_millis(1_500);
/// Time until the next try after a display went away. By then Dex works on another one.
const GONE: Duration = Duration::from_millis(500);

/// Capturing the screen is not possible.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ScreenError {
    /// The user has not granted the permission.
    #[error(
        "Dex can't see the screen. Allow it under System Settings, Privacy & Security, Screen Recording, then restart Dex"
    )]
    Denied,
    /// No capture backend is available.
    #[error("screen capture is not available on this system")]
    Unsupported,
}

/// The parts of the screen that Dex itself draws on.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Drawings {
    /// The notch, which is always animating. Nothing there ever counts as a change.
    pub notch: Option<Rect>,
    /// What marks the work of Dex's hands, and when it will be gone.
    pub hands: Option<(Rect, Instant)>,
    /// Until when an answer covers the screen, if nobody takes it away before that. A picture of it
    /// would say nothing about what the user means.
    pub card: Option<Instant>,
}

impl Drawings {
    fn hands(&self, now: Instant) -> Option<Rect> {
        self.hands.filter(|(_, until)| now < *until).map(|(area, _)| area)
    }

    fn are_in_the_way(&self, now: Instant) -> bool {
        self.card.is_some_and(|until| now < until)
    }
}

/// Follows a part of the screen in pictures of twelve by twelve grey squares.
///
/// That is enough to notice whether a video starts over or a page moves, and too little to
/// recognise anything. The pictures go nowhere else.
#[derive(Debug, Clone, Default)]
pub struct Glance(Arc<Mutex<Glancing>>);

#[derive(Debug, Default)]
struct Glancing {
    /// Which part of which display, and when that was last asked for.
    wish: Option<(DisplayId, Rect, Instant)>,
    latest: Option<(Instant, Picture)>,
}

impl Glance {
    /// Returns what a part of a display looks like now, or `None` if there is no picture of it yet.
    /// Whoever wants to see more has to ask again within two seconds.
    #[must_use]
    pub fn at(&self, display: DisplayId, area: Rect) -> Option<Picture> {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let is_same = matches!(state.wish, Some((on, place, _)) if on == display && place == area);
        if !is_same {
            state.latest = None;
        }
        state.wish = Some((display, area, Instant::now()));
        let (at, picture) = state.latest?;
        (at.elapsed() < GLANCE_ENDS).then_some(picture)
    }

    /// Returns the part of a display that somebody wants to see. `None` stands for the main one.
    fn wish(&self, display: Option<DisplayId>) -> Option<Rect> {
        let state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (on, area, asked) = state.wish?;
        let is_here = display.or_else(main_display).is_none_or(|here| here == on);
        (is_here && asked.elapsed() < GLANCE_ENDS).then_some(area)
    }

    fn show(&self, picture: Picture) {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        state.latest = Some((Instant::now(), picture));
    }
}

/// Captures until dropped.
#[derive(Debug)]
pub struct ScreenCapture {
    stop: Arc<AtomicBool>,
}

impl ScreenCapture {
    /// Starts capturing a display into `sink`, skipping frames that did not change.
    ///
    /// `display` may change at any time, and `None` stands for the main one. `drawings` do not
    /// count as changes. While `awake` is false and nobody uses the `glance`, capturing stops
    /// completely. `sink` holds nothing then, nor after a change of the display, until there is a
    /// new picture.
    /// `on_failure` is called at most once, from the capture thread, if capturing stops working.
    ///
    /// # Errors
    ///
    /// Returns [`ScreenError::Denied`] without the screen recording permission.
    pub fn start(
        sink: watch::Sender<Option<Frame>>,
        drawings: watch::Receiver<Drawings>,
        awake: watch::Receiver<bool>,
        display: watch::Receiver<Option<DisplayId>>,
        glance: Glance,
        on_failure: impl FnOnce(ScreenError) + Send + 'static,
    ) -> Result<Self, ScreenError> {
        if !has_permission() {
            return Err(ScreenError::Denied);
        }
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = Arc::clone(&stop);
        thread::Builder::new()
            .name("dex-screen".into())
            .spawn(move || {
                let wishes = Wishes { awake, display, glance };
                if let Err(error) = run(&stopped, &wishes, &sink, &drawings) {
                    on_failure(error);
                }
            })
            .map_err(|error| {
                warn!(%error, "could not start the capture thread");
                ScreenError::Unsupported
            })?;
        Ok(Self { stop })
    }
}

impl Drop for ScreenCapture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Whether anybody wants to see the screen, and what of it.
struct Wishes {
    awake: watch::Receiver<bool>,
    display: watch::Receiver<Option<DisplayId>>,
    glance: Glance,
}

impl Wishes {
    fn any(&self) -> bool {
        *self.awake.borrow() || self.glance.wish(*self.display.borrow()).is_some()
    }
}

fn run(
    stop: &AtomicBool,
    wishes: &Wishes,
    sink: &watch::Sender<Option<Frame>>,
    drawings: &watch::Receiver<Drawings>,
) -> Result<(), ScreenError> {
    let goes_on = || !stop.load(Ordering::Relaxed);
    while goes_on() {
        if wishes.any() {
            let wanted = *wishes.display.borrow();
            let id = wanted.or_else(main_display);
            let stays = || goes_on() && wishes.any() && *wishes.display.borrow() == wanted;
            let ended = capture(id, &stays, wishes, sink.clone(), drawings.clone());
            sink.send_replace(None);
            match ended {
                Err(error) if id == main_display() && id.is_none_or(is_there) => return Err(error),
                Err(error) => {
                    warn!(%error, "lost a display");
                    thread::sleep(GONE);
                }
                Ok(()) => {}
            }
        }
        thread::sleep(REST_INTERVAL);
    }
    Ok(())
}

/// Captures a display for as long as `goes_on` says so. Fails if it is not there: the system would
/// show another one instead, and clicks meant for that would land on this one.
fn capture(
    display: Option<DisplayId>,
    goes_on: &dyn Fn() -> bool,
    wishes: &Wishes,
    sink: watch::Sender<Option<Frame>>,
    drawings: watch::Receiver<Drawings>,
) -> Result<(), ScreenError> {
    if !display.is_none_or(is_there) {
        return Err(ScreenError::Unsupported);
    }
    let mut capturer = new_desktop_capturer(DesktopCapturerOptions {
        source_type: SourceType::Screen,
        include_cursor: true,
        allow_sck_system_picker: false,
    });
    if capturer.is_null() {
        return Err(ScreenError::Unsupported);
    }
    let first = || capturer.get_source_list().first().map(|source| source.id);
    // Without a choice it takes the first one it finds, which need not be the main one.
    if let Some(source) = display.map(|DisplayId(id)| id.into()).or_else(first)
        && !capturer.select_source(source)
    {
        warn!(source, "could not choose a display");
        return Err(ScreenError::Unsupported);
    }

    let broken = Arc::new(AtomicBool::new(false));
    let moved = Arc::new(AtomicBool::new(false));
    let frames = Frames {
        sink,
        awake: wishes.awake.clone(),
        glance: wishes.glance.clone(),
        drawings,
        differ: FrameDiffer::default(),
        display,
        broken: Arc::clone(&broken),
        moved: Arc::clone(&moved),
    };
    let callback = DesktopCapturerCallbackWrapper::new(Box::new(frames));
    capturer.pin_mut().start(Box::new(callback));
    let mut last_move = Instant::now();
    while goes_on() {
        if !display.is_none_or(is_there) {
            return Err(ScreenError::Unsupported);
        }
        capturer.capture_frame();
        if broken.load(Ordering::Relaxed) {
            return Err(ScreenError::Denied);
        }
        if moved.swap(false, Ordering::Relaxed) {
            last_move = Instant::now();
        }
        thread::sleep(if wishes.glance.wish(display).is_some() {
            GLANCE_INTERVAL
        } else if last_move.elapsed() < BUSY {
            BUSY_INTERVAL
        } else {
            INTERVAL
        });
    }
    Ok(())
}

/// Takes the frames of one display.
struct Frames {
    sink: watch::Sender<Option<Frame>>,
    awake: watch::Receiver<bool>,
    glance: Glance,
    drawings: watch::Receiver<Drawings>,
    differ: FrameDiffer,
    display: Option<DisplayId>,
    /// Set once capturing does not work any more.
    broken: Arc<AtomicBool>,
    /// Set whenever something other than Dex's own drawing changed.
    moved: Arc<AtomicBool>,
}

impl DesktopCapturerCallback for Frames {
    fn on_capture_result(&mut self, result: Result<UniquePtr<DesktopFrame>, CaptureError>) {
        match result {
            Ok(frame) if frame.is_null() => debug!("an empty frame"),
            Ok(frame) => {
                if let Some(area) = self.glance.wish(self.display)
                    && let Some(picture) = glimpse(&frame, area)
                {
                    self.glance.show(picture);
                }
                let (drawn, now) = (*self.drawings.borrow(), Instant::now());
                if !*self.awake.borrow() || drawn.are_in_the_way(now) {
                    // Nobody else sees anything now, and later everything is new.
                    self.sink.send_if_modified(|latest| latest.take().is_some());
                    self.differ = FrameDiffer::default();
                    return;
                }
                self.differ.ignore(drawn.notch);
                self.differ.set_own(drawn.hands(now));
                if let Some((frame, counts)) = self.shrink_if_changed(&frame) {
                    // Whoever looks gets the newest frame, but only a real change wakes anyone.
                    self.sink.send_if_modified(|latest| {
                        *latest = Some(frame);
                        counts
                    });
                    self.moved.fetch_or(counts, Ordering::Relaxed);
                }
            }
            // Expected until the first frame is ready, and while displays change.
            Err(CaptureError::Temporary) => debug!("no frame yet"),
            Err(CaptureError::Permanent) => self.broken.store(true, Ordering::Relaxed),
        }
    }
}

impl Frames {
    /// Returns a frame with something new in it, and whether that is more than Dex's own drawing.
    fn shrink_if_changed(&mut self, frame: &DesktopFrame) -> Option<(Frame, bool)> {
        let (width, height) = (frame.width().unsigned_abs(), frame.height().unsigned_abs());
        let stride = frame.stride().unsigned_abs();
        let bgra = pixels(frame)?;
        let view = Bgra::new(bgra, width as usize, height as usize, stride as usize)?;
        let counts = match self.differ.compare(view) {
            Difference::None => return None,
            Difference::Own => false,
            Difference::Real => true,
        };
        let frame = shrink(bgra, width, height, stride);
        Some((Frame { display: self.display, ..frame }, counts))
    }
}

/// Returns how bright each part of an area is.
fn glimpse(frame: &DesktopFrame, area: Rect) -> Option<Picture> {
    let bgra = pixels(frame)?;
    let size = (frame.width().unsigned_abs() as usize, frame.height().unsigned_abs() as usize);
    grey(bgra, size, frame.stride().unsigned_abs() as usize, area)
}

fn grey(
    bgra: &[u8],
    (width, height): (usize, usize),
    stride: usize,
    area: Rect,
) -> Option<Picture> {
    /// Pixels on each side of one part that are looked at. They are spread evenly.
    const LOOKS: usize = 8;
    let place = |start: f64, length: f64, size: usize, step: usize| {
        #[expect(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a display has a few thousand pixels, and fractions are not negative"
        )]
        let pixel =
            ((start + length * (step as f64 + 0.5) / (GRID * LOOKS) as f64) * size as f64) as usize;
        pixel.min(size.saturating_sub(1))
    };
    let columns: Vec<usize> =
        (0..GRID * LOOKS).map(|step| place(area.x.get(), area.width.get(), width, step)).collect();
    let mut sums = [0_u32; GRID * GRID];
    for step in 0..GRID * LOOKS {
        let line = bgra.get(place(area.y.get(), area.height.get(), height, step) * stride..)?;
        for (at, column) in columns.iter().enumerate() {
            let pixel = line.get(column * 4..column * 4 + 3)?;
            let bright = pixel.iter().map(|part| u32::from(*part)).sum::<u32>() / 3;
            sums[step / LOOKS * GRID + at / LOOKS] += bright;
        }
    }
    let count = u32::try_from(LOOKS * LOOKS).ok()?;
    Some(sums.map(|sum| u8::try_from(sum / count).unwrap_or(u8::MAX)))
}

/// Returns the pixels of a frame, row by row.
fn pixels(frame: &DesktopFrame) -> Option<&[u8]> {
    let stride = usize::try_from(frame.stride()).ok()?;
    let length = stride.checked_mul(usize::try_from(frame.height()).ok()?)?;
    let data = frame.data();
    if data.is_null() {
        return None;
    }
    #[expect(unsafe_code, reason = "webrtc-sys hands out the pixels as a raw pointer")]
    // SAFETY: a `DesktopFrame` owns `stride * height` bytes from `data` on, all of them
    // initialised, and does not change them while it is borrowed, which the result does.
    Some(unsafe { std::slice::from_raw_parts(data, length) })
}

/// Returns the display with the menu bar, if the operating system numbers them.
#[cfg_attr(
    target_os = "macos",
    expect(clippy::unnecessary_wraps, reason = "other systems have no numbers for them")
)]
fn main_display() -> Option<DisplayId> {
    #[cfg(target_os = "macos")]
    return Some(DisplayId(objc2_core_graphics::CGMainDisplayID()));
    #[cfg(not(target_os = "macos"))]
    None
}

/// Returns whether a display is connected and in use.
fn is_there(display: DisplayId) -> bool {
    #[cfg(target_os = "macos")]
    {
        // Not `CGDisplayIsActive`: it says yes to numbers that no display has.
        const MOST: u32 = 16;
        let mut ids = [0; MOST as usize];
        let mut count = 0;
        #[expect(unsafe_code, reason = "the operating system fills in a buffer")]
        // SAFETY: `ids` has room for the `MOST` numbers the function may write, `count` is a valid
        // place for one more, and neither is used by anyone else meanwhile.
        let result = unsafe {
            objc2_core_graphics::CGGetActiveDisplayList(MOST, ids.as_mut_ptr(), &raw mut count)
        };
        // If the system does not say, trying is better than seeing nothing.
        result != objc2_core_graphics::CGError::Success
            || ids.iter().take(count as usize).any(|id| *id == display.0)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = display;
        true
    }
}

/// Scales a frame to the size models work at.
fn shrink(bgra: &[u8], width: u32, height: u32, stride: u32) -> Frame {
    let row = width as usize * 4;
    let packed: Vec<u8> = bgra
        .chunks(stride as usize)
        .take(height as usize)
        .flat_map(|line| &line[..row])
        .copied()
        .collect();
    let (to_width, to_height) = model_size(width, height);
    // `Rgba` only names the pixel layout here. Scaling treats all channels alike.
    let image = ImageBuffer::<Rgba<u8>, _>::from_raw(width, height, packed)
        .expect("the buffer holds exactly width x height pixels");
    let small = imageops::thumbnail(&image, to_width, to_height);
    Frame { width: to_width, height: to_height, bgra: small.into_raw().into(), display: None }
}

/// Returns whether the user has allowed Dex to record the screen.
#[must_use]
pub fn has_permission() -> bool {
    #[cfg(target_os = "macos")]
    return objc2_core_graphics::CGPreflightScreenCaptureAccess();
    #[cfg(not(target_os = "macos"))]
    true
}

/// Asks the operating system to show its permission prompt.
pub fn request_permission() {
    #[cfg(target_os = "macos")]
    objc2_core_graphics::CGRequestScreenCaptureAccess();
}

#[cfg(test)]
mod tests {
    use dex_core::geometry::Point;

    use super::*;

    #[test]
    fn a_glance_only_shows_how_bright_each_part_is() {
        // Black, with a white lower right quarter. The rows have some padding.
        let (width, height, stride) = (100, 60, 416);
        let mut bgra = vec![0; stride * height];
        for y in 30..height {
            bgra[y * stride + 50 * 4..y * stride + width * 4].fill(255);
        }
        let area = |from: (f64, f64), to: (f64, f64)| {
            Rect::between(Point::new(from.0, from.1).unwrap(), Point::new(to.0, to.1).unwrap())
        };
        let all = grey(&bgra, (width, height), stride, area((0.0, 0.0), (1.0, 1.0))).unwrap();
        assert_eq!((all[0], all[GRID - 1], all[GRID * GRID - 1]), (0, 0, 255));
        assert_eq!(all[GRID * 6 + 6], 255, "the first part of that quarter");
        let quarter = grey(&bgra, (width, height), stride, area((0.5, 0.5), (1.0, 1.0)));
        assert_eq!(quarter, Some([255; GRID * GRID]));
        assert_eq!(grey(&bgra[..100], (width, height), stride, area((0.0, 0.0), (1.0, 1.0))), None);
    }

    #[test]
    fn nobody_glances_for_longer_than_somebody_wants_to() {
        let glance = Glance::default();
        let area = Rect::between(Point::CENTER, Point::new(1.0, 1.0).unwrap());
        assert_eq!(glance.wish(Some(DisplayId(1))), None);
        assert_eq!(glance.at(DisplayId(1), area), None, "there is no picture yet");
        assert_eq!(glance.wish(Some(DisplayId(1))), Some(area));
        assert_eq!(glance.wish(Some(DisplayId(2))), None, "Dex looks at another display");
        glance.show([7; GRID * GRID]);
        assert_eq!(glance.at(DisplayId(1), area), Some([7; GRID * GRID]));
        let other = Rect::between(Point::new(0.0, 0.0).unwrap(), Point::CENTER);
        assert_eq!(glance.at(DisplayId(1), other), None, "that was somewhere else");
        glance.0.lock().unwrap().wish =
            Some((DisplayId(1), other, Instant::now().checked_sub(GLANCE_ENDS).unwrap()));
        assert_eq!(glance.wish(Some(DisplayId(1))), None);
    }

    #[tokio::test]
    #[ignore = "needs the permission to record the screen"]
    async fn a_picture_says_which_display_it_shows() {
        let (sink, mut frames) = watch::channel(None);
        let (_drawings, drawings) = watch::channel(Drawings::default());
        let (_awake, awake) = watch::channel(true);
        let (stage, display) = watch::channel(None);
        let glance = Glance::default();
        let _capture = ScreenCapture::start(sink, drawings, awake, display, glance, |error| {
            panic!("{error}");
        })
        .unwrap();
        let patience = Duration::from_secs(5);
        let shown = |frame: &Option<Frame>| frame.as_ref().is_some_and(|f| f.display.is_some());
        let first = tokio::time::timeout(patience, frames.wait_for(shown)).await.unwrap();
        assert_eq!(first.unwrap().as_ref().unwrap().display, main_display());

        // A display that is gone leaves no old picture behind, and does not end anything.
        stage.send_replace(Some(DisplayId(u32::MAX)));
        tokio::time::timeout(patience, frames.wait_for(Option::is_none)).await.unwrap().unwrap();
        // Nor does another one stand in for it.
        assert!(tokio::time::timeout(4 * GONE, frames.wait_for(shown)).await.is_err());
        stage.send_replace(main_display());
        tokio::time::timeout(patience, frames.wait_for(shown)).await.unwrap().unwrap();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_display_that_is_gone_is_not_captured() {
        assert!(!is_there(DisplayId(u32::MAX)));
        let (sink, _) = watch::channel(None);
        let (_, drawings) = watch::channel(Drawings::default());
        let (_awake, awake) = watch::channel(true);
        let (_stage, display) = watch::channel(None);
        let wishes = Wishes { awake, display, glance: Glance::default() };
        let ended = capture(Some(DisplayId(u32::MAX)), &|| false, &wishes, sink, drawings);
        assert_eq!(ended, Err(ScreenError::Unsupported));
    }

    #[test]
    fn padding_at_the_end_of_rows_is_removed() {
        // 2x2 image whose rows carry 8 bytes of padding.
        let mut bgra = Vec::new();
        for value in [10, 20] {
            bgra.extend([value; 8]);
            bgra.extend([99; 8]);
        }
        let frame = shrink(&bgra, 2, 2, 16);
        assert_eq!((frame.width, frame.height), (2, 2));
        assert_eq!(&frame.bgra[..8], [10; 8]);
        assert_eq!(&frame.bgra[8..], [20; 8]);
    }
}
