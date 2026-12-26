//! Lets people click the notch to open the text field, and lets Dex see where the pointer is.
//!
//! The overlay covers the whole display, so it has to let every click through, on the notch too.
//! This is a small window of its own right above the notch, and only while that rests: nothing of it
//! is left where Dex itself could click. Opening the text field is all it can do.
//!
//! Where the pointer is goes to the overlay and nowhere else, and only while Dex has nothing better
//! to do than to follow it with its eyes.

use dex_core::geometry::{Point, Rect};
use tauri::AppHandle;

/// What the overlay is told when the pointer comes to the notch or leaves it.
const HOVER: &str = "hover";
/// The same for where it is.
const POINTER: &str = "pointer";

/// The most it covers, in points. The page says where the notch is, and whatever goes wrong
/// there, nobody may lose more of the screen to a window that they cannot see.
const LARGEST: (f64, f64) = (260.0, 84.0);

/// Where the handle goes on a display of this size: its left edge, its width and its height. It
/// always hangs from the top. Returns `None` if there is nothing to hold.
fn fit(area: Rect, display: (f64, f64)) -> Option<(f64, f64, f64)> {
    let (left, width) = (area.x.get() * display.0, area.width.get() * display.0);
    let height = (area.y.get() + area.height.get()) * display.1;
    if width < 1.0 || height < 1.0 {
        return None;
    }
    let fitting = width.min(LARGEST.0);
    Some((left + (width - fitting) / 2.0, fitting, height.min(LARGEST.1)))
}

/// Returns where a pointer is on a display of this size, as a fraction of it. One that is on another
/// display is at the edge of this one.
fn seen(left: f64, top: f64, display: (f64, f64)) -> Option<Point> {
    let fraction = |part: f64, whole: f64| (part / whole.max(1.0)).clamp(0.0, 1.0);
    Point::new(fraction(left, display.0), fraction(top, display.1)).ok()
}

/// Tells the overlay where the pointer is whenever it moves, or stops with that.
#[cfg(target_os = "macos")]
pub(crate) fn watch_pointer(app: &AppHandle, is_wanted: bool) -> tauri::Result<()> {
    let handle = app.clone();
    app.run_on_main_thread(move || macos::watch_pointer(&handle, is_wanted))
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn watch_pointer(_app: &AppHandle, _is_wanted: bool) -> tauri::Result<()> {
    Ok(())
}

/// Puts the handle where the notch rests on the display of the overlay, or takes it away.
#[cfg(target_os = "macos")]
pub(crate) fn place(app: &AppHandle, area: Option<Rect>) -> tauri::Result<()> {
    let handle = app.clone();
    app.run_on_main_thread(move || macos::place(&handle, area))
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn place(_app: &AppHandle, _area: Option<Rect>) -> tauri::Result<()> {
    Ok(())
}

#[cfg(target_os = "macos")]
mod macos {
    use std::cell::{Cell, RefCell};
    use std::ptr::NonNull;
    use std::time::{Duration, Instant};

    use block2::RcBlock;
    use dex_core::geometry::Rect;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{AnyThread as _, MainThreadMarker, MainThreadOnly as _};
    use objc2_app_kit::{
        NSBackingStoreType, NSColor, NSEvent, NSEventMask, NSEventType, NSPanel,
        NSStatusWindowLevel, NSTrackingArea, NSTrackingAreaOptions, NSWindow,
        NSWindowCollectionBehavior, NSWindowStyleMask,
    };
    use objc2_foundation::{NSPoint, NSRect, NSSize};
    use tauri::{AppHandle, Emitter as _, Manager as _};

    use super::{HOVER, POINTER, fit, seen};
    use crate::windows;

    /// A window without any colour lets clicks through. Nobody sees this much of it.
    const ALMOST_NOTHING: f64 = 0.02;

    /// The window, and what listens for clicks on it for as long as it is kept.
    struct Handle {
        panel: Retained<NSPanel>,
        _clicks: Option<Retained<AnyObject>>,
    }

    /// The pointer moves a hundred times a second. Eyes need less, and the animation between two
    /// looks hides that.
    const PACE: Duration = Duration::from_millis(60);

    thread_local! {
        /// AppKit's windows stay on the main thread, so there is one on that thread only.
        static HANDLE: RefCell<Option<Handle>> = const { RefCell::new(None) };
        /// What listens for the pointer while somebody wants to know.
        static WATCH: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
        /// When the overlay was last told.
        static TOLD: Cell<Option<Instant>> = const { Cell::new(None) };
    }

    pub(super) fn watch_pointer(app: &AppHandle, is_wanted: bool) {
        if MainThreadMarker::new().is_none() {
            return;
        }
        WATCH.with_borrow_mut(|watch| match (watch.take(), is_wanted) {
            (Some(monitor), true) => *watch = Some(monitor),
            (Some(monitor), false) => {
                #[expect(unsafe_code, reason = "AppKit does not check what it is given")]
                // SAFETY: this is what AppKit returned for the monitor, and it is removed once.
                unsafe {
                    NSEvent::removeMonitor(&monitor);
                }
            }
            (None, true) => {
                let app = app.clone();
                // Of other applications. What happens above the notch arrives in `listen`.
                let mask = NSEventMask::MouseMoved | NSEventMask::LeftMouseDragged;
                let react = RcBlock::new(move |_: NonNull<NSEvent>| tell(&app));
                *watch = NSEvent::addGlobalMonitorForEventsMatchingMask_handler(mask, &react);
            }
            (None, false) => {}
        });
    }

    /// Tells the overlay where the pointer is, unless it has just heard.
    fn tell(app: &AppHandle) {
        let now = Instant::now();
        if TOLD.get().is_some_and(|told| now < told + PACE) {
            return;
        }
        TOLD.set(Some(now));
        let Some(display) = display(app) else { return };
        let pointer = NSEvent::mouseLocation();
        // `AppKit` measures from the bottom upwards.
        let top = display.origin.y + display.size.height - pointer.y;
        let size = (display.size.width, display.size.height);
        if let Some(at) = seen(pointer.x - display.origin.x, top, size) {
            crate::log(app.emit_to(windows::OVERLAY, POINTER, at));
        }
    }

    pub(super) fn place(app: &AppHandle, area: Option<Rect>) {
        let Some(marker) = MainThreadMarker::new() else { return };
        HANDLE.with_borrow_mut(|kept| {
            let Some(frame) = area.and_then(|area| frame(app, area)) else {
                if let Some(handle) = kept {
                    handle.panel.orderOut(None);
                }
                return;
            };
            let handle = kept.get_or_insert_with(|| create(app, frame, marker));
            handle.panel.setFrame_display(frame, false);
            handle.panel.orderFrontRegardless();
        });
    }

    /// Returns the display that the overlay covers. Only for the main thread.
    fn display(app: &AppHandle) -> Option<NSRect> {
        MainThreadMarker::new()?;
        let overlay = app.get_webview_window(windows::OVERLAY)?;
        let pointer = overlay.ns_window().ok()?;
        #[expect(unsafe_code, reason = "Tauri hands out the window as a raw pointer")]
        // SAFETY: `ns_window` returns the live NSWindow behind `overlay`, which outlives this
        // function, and that only gets here on the main thread.
        let window = unsafe { &*pointer.cast::<NSWindow>() };
        Some(window.frame())
    }

    /// `AppKit` measures from the bottom upwards.
    fn frame(app: &AppHandle, area: Rect) -> Option<NSRect> {
        let display = display(app)?;
        let (left, width, height) = fit(area, (display.size.width, display.size.height))?;
        let top = display.origin.y + display.size.height;
        let corner = NSPoint::new(display.origin.x + left, top - height);
        Some(NSRect::new(corner, NSSize::new(width, height)))
    }

    fn create(app: &AppHandle, frame: NSRect, marker: MainThreadMarker) -> Handle {
        // A click on it must not make Dex the active application: whoever clicks still is where
        // they were, and the text field gives the focus back to that place.
        let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(marker),
            frame,
            style,
            NSBackingStoreType::Buffered,
            false,
        );
        panel.setOpaque(false);
        panel.setHasShadow(false);
        let colour = NSColor::blackColor().colorWithAlphaComponent(ALMOST_NOTHING);
        panel.setBackgroundColor(Some(&colour));
        panel.setIgnoresMouseEvents(false);
        // Above the overlay and below the text field.
        panel.setLevel(NSStatusWindowLevel + 2);
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        // Dex is hardly ever the active application, and hides itself to give the focus back.
        panel.setHidesOnDeactivate(false);
        panel.setCanHide(false);
        notice_pointer(&panel);
        let clicks = listen(app, &panel);
        Handle { panel, _clicks: clicks }
    }

    /// Asks for an event whenever the pointer comes, goes or moves.
    fn notice_pointer(panel: &NSPanel) {
        let Some(view) = panel.contentView() else { return };
        let options = NSTrackingAreaOptions::MouseEnteredAndExited
            | NSTrackingAreaOptions::MouseMoved
            | NSTrackingAreaOptions::ActiveAlways
            | NSTrackingAreaOptions::InVisibleRect;
        #[expect(unsafe_code, reason = "the types of the owner and its data are not checked")]
        // SAFETY: the owner is a view, which takes such events like any other responder. It owns
        // the area in turn, so it is alive for as long as that is. There is no data.
        let area = unsafe {
            NSTrackingArea::initWithRect_options_owner_userInfo(
                NSTrackingArea::alloc(),
                NSRect::default(),
                options,
                Some(&view),
                None,
            )
        };
        view.addTrackingArea(&area);
    }

    /// Reacts to what happens to the panel, and to nothing else.
    fn listen(app: &AppHandle, panel: &NSPanel) -> Option<Retained<AnyObject>> {
        let (app, number) = (app.clone(), panel.windowNumber());
        let react = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
            #[expect(unsafe_code, reason = "AppKit hands out the event as a raw pointer")]
            // SAFETY: the event is alive until this returns.
            let (kind, window) =
                unsafe { (event.as_ref().r#type(), event.as_ref().windowNumber()) };
            if window != number {
                return event.as_ptr();
            }
            match kind {
                NSEventType::LeftMouseDown => crate::log(windows::toggle_composer(&app)),
                NSEventType::MouseEntered | NSEventType::MouseExited => {
                    let is_near = kind == NSEventType::MouseEntered;
                    crate::log(app.emit_to(windows::OVERLAY, HOVER, is_near));
                }
                // It only gets that while somebody wants to know.
                NSEventType::MouseMoved if WATCH.with_borrow(Option::is_some) => tell(&app),
                _ => {}
            }
            event.as_ptr()
        });
        let mask = NSEventMask::LeftMouseDown
            | NSEventMask::MouseEntered
            | NSEventMask::MouseExited
            | NSEventMask::MouseMoved;
        #[expect(unsafe_code, reason = "AppKit trusts the block to return an event or nothing")]
        // SAFETY: the block returns the event that it got.
        unsafe {
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(mask, &react)
        }
    }
}

#[cfg(test)]
mod tests {
    use dex_core::geometry::{Point, Rect};

    use super::{LARGEST, fit, seen};

    /// An area from one corner to the other, in fractions of the display.
    fn area(from: (f64, f64), to: (f64, f64)) -> Rect {
        Rect::between(Point::new(from.0, from.1).unwrap(), Point::new(to.0, to.1).unwrap())
    }

    #[test]
    fn the_handle_is_where_the_notch_is() {
        let (left, width, height) = fit(area((0.45, 0.0), (0.55, 0.04)), (1000.0, 1000.0)).unwrap();
        assert!((left - 450.0).abs() < 0.1 && (width - 100.0).abs() < 0.1);
        assert!((height - 40.0).abs() < 0.1);
    }

    #[test]
    fn the_pointer_is_seen_wherever_it_is() {
        let at = |left, top| seen(left, top, (1440.0, 900.0)).map(|at| (at.x.get(), at.y.get()));
        assert_eq!(at(720.0, 225.0), Some((0.5, 0.25)));
        assert_eq!(at(-300.0, 2_000.0), Some((0.0, 1.0)), "on the display next to it");
        assert_eq!(seen(5.0, 5.0, (0.0, 0.0)).map(|at| at.x.get()), Some(1.0), "no display at all");
    }

    #[test]
    fn no_page_can_cover_the_screen_with_it() {
        let whole = fit(area((0.0, 0.0), (1.0, 1.0)), (1440.0, 900.0)).unwrap();
        assert!(whole.1 <= LARGEST.0 && whole.2 <= LARGEST.1, "{whole:?}");
        assert!((whole.0 - (1440.0 - LARGEST.0) / 2.0).abs() < 0.1, "it stays in the middle");
        assert_eq!(fit(area((0.5, 0.0), (0.5, 0.0)), (1440.0, 900.0)), None);
    }
}
