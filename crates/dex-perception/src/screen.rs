//! Captures the main display through the operating system's compositor.
//!
//! libwebrtc's capturer uses `ScreenCaptureKit` on macOS, `Windows.Graphics.Capture` on
//! Windows and `PipeWire` on Linux.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use dex_core::differ::{Bgra, Difference, FrameDiffer};
use dex_core::geometry::Rect;
use dex_core::media::{Frame, model_size};
use image::{ImageBuffer, Rgba, imageops};
use libwebrtc::desktop_capturer::{
    CaptureError, DesktopCaptureSourceType, DesktopCapturer, DesktopCapturerOptions, DesktopFrame,
};
use tokio::sync::watch;
use tracing::{debug, warn};

/// Time between looks at the screen. Models read screens, they do not watch films.
const INTERVAL: Duration = Duration::from_millis(200);
/// Time between looks right after something changed. The agent waits for the screen to come to
/// rest after each action, so it has to notice that soon.
const BUSY_INTERVAL: Duration = Duration::from_millis(80);
/// Time between looks at whether anyone wants to see the screen again.
const REST_INTERVAL: Duration = Duration::from_millis(40);
/// How long after a change the screen counts as busy.
const BUSY: Duration = Duration::from_millis(1_500);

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
    /// Starts capturing the main display into `sink`, skipping frames that did not change.
    ///
    /// `drawings` do not count as changes. While `awake` is false, capturing stops completely,
    /// and `sink` holds nothing, because the screen will have changed by the time it goes on.
    /// `on_failure` is called at most once, from the capture thread, if capturing stops working.
    ///
    /// # Errors
    ///
    /// Returns [`ScreenError::Denied`] without the screen recording permission.
    pub fn start(
        sink: watch::Sender<Option<Frame>>,
        drawings: watch::Receiver<Drawings>,
        awake: watch::Receiver<bool>,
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
                if let Err(error) = run(&stopped, &awake, &sink, &drawings) {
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
    sink: &watch::Sender<Option<Frame>>,
    drawings: &watch::Receiver<Drawings>,
) -> Result<(), ScreenError> {
    let goes_on = || !stop.load(Ordering::Relaxed);
    while goes_on() {
        if *awake.borrow() {
            capture(&|| goes_on() && *awake.borrow(), sink.clone(), drawings.clone())?;
            sink.send_replace(None);
        }
        thread::sleep(REST_INTERVAL);
    }
    Ok(())
}

/// Captures for as long as `goes_on` says so.
fn capture(
    goes_on: &dyn Fn() -> bool,
    sink: watch::Sender<Option<Frame>>,
    drawings: watch::Receiver<Drawings>,
) -> Result<(), ScreenError> {
    let mut options = DesktopCapturerOptions::new(DesktopCaptureSourceType::Screen);
    options.set_include_cursor(true);
    #[cfg(target_os = "macos")]
    options.set_sck_system_picker(false);
    let mut capturer = DesktopCapturer::new(options).ok_or(ScreenError::Unsupported)?;

    let broken = Arc::new(AtomicBool::new(false));
    let report = Arc::clone(&broken);
    let moved = Arc::new(AtomicBool::new(false));
    let report_move = Arc::clone(&moved);
    let mut differ = FrameDiffer::default();
    let source = capturer.get_source_list().into_iter().next();
    capturer.start_capture(source, move |result| match result {
        Ok(frame) => {
            let drawn = *drawings.borrow();
            differ.ignore(drawn.notch);
            differ.set_own(drawn.hands(Instant::now()));
            if let Some((frame, counts)) = shrink_if_changed(&frame, &mut differ) {
                // Whoever looks gets the newest frame, but only a real change wakes anyone.
                sink.send_if_modified(|latest| {
                    *latest = Some(frame);
                    counts
                });
                report_move.fetch_or(counts, Ordering::Relaxed);
            }
        }
        // Expected until the first frame is ready, and while displays change.
        Err(CaptureError::Temporary) => debug!("no frame yet"),
        Err(CaptureError::Permanent) => report.store(true, Ordering::Relaxed),
    });
    let mut last_move = Instant::now();
    while goes_on() {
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

/// Returns a frame with something new in it, and whether that is more than Dex's own drawing.
fn shrink_if_changed(frame: &DesktopFrame, differ: &mut FrameDiffer) -> Option<(Frame, bool)> {
    let (width, height) = (frame.width().unsigned_abs(), frame.height().unsigned_abs());
    let view = Bgra::new(frame.data(), width as usize, height as usize, frame.stride() as usize)?;
    let counts = match differ.compare(view) {
        Difference::None => return None,
        Difference::Own => false,
        Difference::Real => true,
    };
    Some((shrink(frame.data(), width, height, frame.stride()), counts))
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
    Frame { width: to_width, height: to_height, bgra: small.into_raw().into() }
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
