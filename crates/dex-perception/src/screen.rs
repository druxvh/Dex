//! Captures one display through the operating system's compositor.
//!
//! libwebrtc's capturer uses `ScreenCaptureKit` on macOS, `Windows.Graphics.Capture` on
//! Windows and `PipeWire` on Linux. This talks to it through `webrtc-sys`, because the `libwebrtc`
//! crate can only choose from a list of displays, and on macOS that list is empty.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use cxx::UniquePtr;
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
}

impl Drawings {
    fn hands(&self, now: Instant) -> Option<Rect> {
        self.hands.filter(|(_, until)| now < *until).map(|(area, _)| area)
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
    /// count as changes. While `awake` is false, capturing stops completely. `sink` holds nothing
    /// then, nor after a change of the display, until there is a new picture.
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
                if let Err(error) = run(&stopped, &awake, &display, &sink, &drawings) {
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

fn run(
    stop: &AtomicBool,
    awake: &watch::Receiver<bool>,
    display: &watch::Receiver<Option<DisplayId>>,
    sink: &watch::Sender<Option<Frame>>,
    drawings: &watch::Receiver<Drawings>,
) -> Result<(), ScreenError> {
    let goes_on = || !stop.load(Ordering::Relaxed);
    while goes_on() {
        if *awake.borrow() {
            let wanted = *display.borrow();
            let id = wanted.or_else(main_display);
            let stays = || goes_on() && *awake.borrow() && *display.borrow() == wanted;
            let ended = capture(id, &stays, sink.clone(), drawings.clone());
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
        thread::sleep(if last_move.elapsed() < BUSY { BUSY_INTERVAL } else { INTERVAL });
    }
    Ok(())
}

/// Takes the frames of one display.
struct Frames {
    sink: watch::Sender<Option<Frame>>,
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
                let drawn = *self.drawings.borrow();
                self.differ.ignore(drawn.notch);
                self.differ.set_own(drawn.hands(Instant::now()));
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
    use super::*;

    #[tokio::test]
    #[ignore = "needs the permission to record the screen"]
    async fn a_picture_says_which_display_it_shows() {
        let (sink, mut frames) = watch::channel(None);
        let (_drawings, drawings) = watch::channel(Drawings::default());
        let (_awake, awake) = watch::channel(true);
        let (stage, display) = watch::channel(None);
        let _capture = ScreenCapture::start(sink, drawings, awake, display, |error| {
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
        let ended = capture(Some(DisplayId(u32::MAX)), &|| false, sink, drawings);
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
