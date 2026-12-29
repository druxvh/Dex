//! The three windows: the overlay with the notch, the composer and settings.

use std::sync::PoisonError;
use std::sync::atomic::Ordering;
use std::time::Duration;

use dex_core::settings::Position;
use tauri::{
    AppHandle, LogicalPosition, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder,
    WindowEvent,
};

use crate::{Dex, answer};

pub(crate) const OVERLAY: &str = "overlay";
pub(crate) const COMPOSER: &str = "composer";
pub(crate) const SETTINGS: &str = "settings";

/// Size of the composer window. The box inside grows with what it has to show, and needs room for
/// its shadow. What is left of the window cannot be seen.
const COMPOSER_SIZE: (f64, f64) = (720.0, 640.0);
/// Time until a window that was told to hide is gone from the screen.
const HIDING: Duration = Duration::from_millis(60);
/// How long the box may take to fold up before its window goes away without it.
const FOLDING: Duration = Duration::from_millis(400);

/// Creates the overlay: it covers the display that Dex works on, lets every click through and
/// can never take the focus.
pub(crate) fn create_overlay(app: &AppHandle) -> tauri::Result<()> {
    // Whether a window may ever show over an application that fills the screen is settled when it
    // is created. Leaving the Dock later is too late.
    show_in_dock(app, false)?;
    let window = WebviewWindowBuilder::new(app, OVERLAY, WebviewUrl::App("overlay.html".into()))
        .title("Dex")
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .resizable(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .focused(false)
        .focusable(false)
        .visible(false)
        .build()?;
    window.set_ignore_cursor_events(true)?;
    float(&window)?;
    window.show()
}

/// Covers the display that Dex works on, in case that is another one by now, or displays were
/// added, removed or resized.
pub(crate) fn fit_overlay(app: &AppHandle) -> tauri::Result<()> {
    app.get_webview_window(OVERLAY).map_or(Ok(()), |window| float(&window))
}

/// Shows the text field on the display where the user is, or folds it up if it is open. If it shows
/// an answer, the user can type there from now on.
pub(crate) fn toggle_composer(app: &AppHandle) -> tauri::Result<()> {
    if let Some(window) = app.get_webview_window(COMPOSER)
        && window.is_visible()?
    {
        if app.state::<Dex>().answer.is_shown() {
            return window.set_focus();
        }
        return fold_composer(app, &window);
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        // First, because after this the window in front is Dex's own.
        app.state::<Dex>().engine.come_here().await;
        let handle = app.clone();
        crate::log(app.run_on_main_thread(move || crate::log(show_composer(&handle))));
    });
    Ok(())
}

/// Creates the composer without showing it, so that it is there at once when it is wanted.
pub(crate) fn create_composer(app: &AppHandle) -> tauri::Result<()> {
    let (width, height) = COMPOSER_SIZE;
    let window = WebviewWindowBuilder::new(app, COMPOSER, WebviewUrl::App("composer.html".into()))
        .title("Ask Dex")
        .transparent(true)
        .decorations(false)
        .shadow(false)
        .resizable(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .inner_size(width, height)
        .focused(false)
        .visible(false)
        // The first click on an answer already does what it says.
        .accept_first_mouse(true)
        .build()?;
    raise(&window)?;
    let handle = app.clone();
    window.on_window_event(move |event| match event {
        WindowEvent::Focused(true) => crate::log(answer::adopt(&handle)),
        // Whoever clicks somewhere else is done with it, and has the focus where they want it.
        WindowEvent::Focused(false) => {
            if let Some(window) = handle.get_webview_window(COMPOSER)
                && window.is_visible().unwrap_or(false)
            {
                crate::log(window.hide());
                uncover(&handle);
            }
        }
        _ => {}
    });
    Ok(())
}

fn show_composer(app: &AppHandle) -> tauri::Result<()> {
    let Some(window) = app.get_webview_window(COMPOSER) else { return Ok(()) };
    if window.is_visible()? {
        return window.set_focus();
    }
    remember_focus(app);
    if let Some(place) = composer_place(app) {
        window.set_position(place)?;
    }
    // An answer lets them through.
    window.set_ignore_cursor_events(false)?;
    window.show()?;
    window.set_focus()
}

/// Lets the box fold up into the notch. Its page then asks to be hidden, and if it does not, it is
/// hidden anyway.
fn fold_composer(app: &AppHandle, window: &WebviewWindow) -> tauri::Result<()> {
    window.eval("dispatchEvent(new Event('fold'))")?;
    app.state::<Dex>().folding.store(true, Ordering::Relaxed);
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(FOLDING).await;
        if app.state::<Dex>().folding.load(Ordering::Relaxed) {
            crate::log(hide_composer(&app));
        }
    });
    Ok(())
}

/// Returns where the composer goes: to the top of the display, on the side the user chose, because
/// its box grows out of the notch.
pub(crate) fn composer_place(app: &AppHandle) -> Option<LogicalPosition<f64>> {
    let (corner, width) = stage(app)?;
    let room = width - COMPOSER_SIZE.0;
    let dex = app.state::<Dex>();
    let position = dex.appearance.lock().unwrap_or_else(PoisonError::into_inner).position;
    let x = match position {
        Position::Left => 0.0,
        Position::Center => room / 2.0,
        Position::Right => room,
    };
    Some(LogicalPosition::new(corner.x + x, corner.y))
}

/// Returns the upper left corner and the width of the display that Dex works on.
///
/// The overlay may still be on its way there, so this does not ask where that is.
#[cfg(target_os = "macos")]
fn stage(app: &AppHandle) -> Option<(LogicalPosition<f64>, f64)> {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSScreen;

    let marker = MainThreadMarker::new()?;
    // Without a session nobody looks where the user is, but the system knows it roughly.
    let is_active = app.state::<Dex>().engine.is_active();
    let screen = if is_active { screen(app, marker) } else { NSScreen::mainScreen(marker) };
    let main = NSScreen::screens(marker).firstObject()?;
    let frame = screen?.frame();
    let top = from_top(frame.origin.y, frame.size.height, main.frame().size.height);
    Some((LogicalPosition::new(frame.origin.x, top), frame.size.width))
}

#[cfg(not(target_os = "macos"))]
fn stage(app: &AppHandle) -> Option<(LogicalPosition<f64>, f64)> {
    let overlay = app.get_webview_window(OVERLAY)?;
    let scale = overlay.scale_factor().ok()?;
    let corner = overlay.outer_position().ok()?.to_logical(scale);
    Some((corner, overlay.outer_size().ok()?.to_logical::<f64>(scale).width))
}

/// `AppKit` measures from the bottom of the main display upwards, and everybody else from its top
/// downwards.
#[cfg(target_os = "macos")]
fn from_top(bottom: f64, height: f64, main_height: f64) -> f64 {
    main_height - (bottom + height)
}

/// Hides the text field and gives the focus back to the application the user was in.
pub(crate) fn hide_composer(app: &AppHandle) -> tauri::Result<()> {
    app.state::<Dex>().folding.store(false, Ordering::Relaxed);
    // An answer never had the focus.
    if answer::dismiss(app)? {
        return Ok(());
    }
    let Some(window) = app.get_webview_window(COMPOSER) else { return Ok(()) };
    if !window.is_visible()? {
        // The user is somewhere else already.
        return Ok(());
    }
    window.hide()?;
    uncover(app);
    release_focus(app)
}

/// Lets Dex look at the screen again, once the box has really gone from it.
pub(crate) fn uncover(app: &AppHandle) {
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(HIDING).await;
        let dex = app.state::<Dex>();
        if !dex.answer.is_shown() {
            dex.engine.set_card(false);
        }
    });
}

#[cfg(target_os = "macos")]
pub(crate) fn remember_focus(app: &AppHandle) {
    let front = objc2_app_kit::NSWorkspace::sharedWorkspace().frontmostApplication();
    let dex = app.state::<Dex>();
    *dex.previous_app.lock().unwrap_or_else(PoisonError::into_inner) =
        front.map(|app| app.processIdentifier());
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn remember_focus(_app: &AppHandle) {}

/// Returns the window behind one of Tauri's. Only for the main thread, `None` everywhere else.
#[cfg(target_os = "macos")]
pub(crate) fn appkit(
    window: &WebviewWindow,
) -> Option<objc2::rc::Retained<objc2_app_kit::NSWindow>> {
    objc2::MainThreadMarker::new()?;
    let pointer = window.ns_window().ok()?;
    #[expect(unsafe_code, reason = "Tauri hands out the window as a raw pointer")]
    // SAFETY: `ns_window` returns the live NSWindow behind `window`, and AppKit may only be used on
    // the main thread, which is where this is. The result keeps it alive.
    unsafe {
        objc2::rc::Retained::retain(pointer.cast())
    }
}

/// Lets the user go on where they were, once one of Dex's windows is gone.
#[cfg(target_os = "macos")]
fn release_focus(app: &AppHandle) -> tauri::Result<()> {
    use objc2::runtime::NSObjectProtocol as _;
    use objc2::{MainThreadMarker, sel};
    use objc2_app_kit::{NSApplication, NSApplicationActivationOptions, NSRunningApplication};

    let is_open = |label| {
        app.get_webview_window(label).is_some_and(|window| window.is_visible().unwrap_or(false))
    };
    // Hiding the application is how macOS activates the previous one. The overlay opts out.
    if !is_open(SETTINGS) && !is_open(COMPOSER) {
        return app.hide();
    }
    let dex = app.state::<Dex>();
    let previous = dex.previous_app.lock().unwrap_or_else(PoisonError::into_inner).take();
    let Some(previous) = previous else { return Ok(()) };
    app.run_on_main_thread(move || {
        let Some(marker) = MainThreadMarker::new() else { return };
        let Some(previous) =
            NSRunningApplication::runningApplicationWithProcessIdentifier(previous)
        else {
            return;
        };
        // Since macOS 14 the active application has to agree.
        let app = NSApplication::sharedApplication(marker);
        if app.respondsToSelector(sel!(yieldActivationToApplication:)) {
            app.yieldActivationToApplication(&previous);
        }
        previous.activateWithOptions(NSApplicationActivationOptions::empty());
    })
}

#[cfg(not(target_os = "macos"))]
fn release_focus(_app: &AppHandle) -> tauri::Result<()> {
    Ok(())
}

/// Shows Dex in the Dock and the app switcher, or only in the menu bar.
///
/// Only an application without a Dock icon may draw over another one that fills the screen. See
/// [`create_overlay`] and [`belongs_in_dock`].
#[cfg(target_os = "macos")]
fn show_in_dock(app: &AppHandle, shown: bool) -> tauri::Result<()> {
    use tauri::ActivationPolicy::{Accessory, Regular};

    app.set_activation_policy(if shown { Regular } else { Accessory })
}

#[cfg(not(target_os = "macos"))]
fn show_in_dock(_app: &AppHandle, _shown: bool) -> tauri::Result<()> {
    Ok(())
}

/// Settings is a window like any other. But while Dex works, its questions have to show over an
/// application that fills the screen, so then it steps back as soon as the user is elsewhere.
const fn belongs_in_dock(is_open: bool, has_focus: bool, is_running: bool) -> bool {
    is_open && (has_focus || !is_running)
}

/// Updates the Dock after a session started or ended.
pub(crate) fn follow_session(app: &AppHandle, is_running: bool) -> tauri::Result<()> {
    let Some(window) = app.get_webview_window(SETTINGS) else { return Ok(()) };
    let is_open = window.is_visible()? || window.is_minimized()?;
    show_in_dock(app, belongs_in_dock(is_open, window.is_focused()?, is_running))
}

/// Shows settings, creating the window the first time.
pub(crate) fn open_settings(app: &AppHandle) -> tauri::Result<()> {
    show_in_dock(app, true)?;
    if let Some(window) = app.get_webview_window(SETTINGS) {
        window.show()?;
        window.unminimize()?;
        return window.set_focus();
    }
    let builder = WebviewWindowBuilder::new(app, SETTINGS, WebviewUrl::App("settings.html".into()))
        .title("Dex")
        .inner_size(880.0, 640.0)
        .min_inner_size(720.0, 520.0)
        .center();
    // The page draws up to the upper edge, around the buttons that close the window.
    #[cfg(target_os = "macos")]
    let builder = builder
        .title_bar_style(tauri::TitleBarStyle::Overlay)
        .hidden_title(true)
        .traffic_light_position(LogicalPosition::new(18.0, 22.0));
    let window = builder.build()?;
    let handle = app.clone();
    window.on_window_event(move |event| {
        let Some(window) = handle.get_webview_window(SETTINGS) else { return };
        match event {
            // Only hidden, so that whatever has not been saved is still there next time.
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                let hidden = window
                    .hide()
                    .and_then(|()| release_focus(&handle))
                    .and_then(|()| show_in_dock(&handle, false));
                crate::log(hidden);
            }
            WindowEvent::Focused(has_focus) => {
                let is_running = handle.state::<Dex>().engine.is_active();
                let shown = window.is_visible().and_then(|is_visible| {
                    let is_open = is_visible || window.is_minimized()?;
                    show_in_dock(&handle, belongs_in_dock(is_open, *has_focus, is_running))
                });
                crate::log(shown);
            }
            _ => {}
        }
    });
    window.set_focus()
}

/// Returns the screen that Dex works on. The first one is the one with the menu bar, while
/// `mainScreen` follows the focus.
#[cfg(target_os = "macos")]
fn screen(
    app: &AppHandle,
    marker: objc2::MainThreadMarker,
) -> Option<objc2::rc::Retained<objc2_app_kit::NSScreen>> {
    use objc2_app_kit::NSScreen;
    use objc2_foundation::{NSNumber, ns_string};

    let screens = NSScreen::screens(marker);
    let wanted = app.try_state::<Dex>().and_then(|dex| dex.engine.display());
    let is_wanted = |screen: &NSScreen| {
        let number = screen.deviceDescription().objectForKey(ns_string!("NSScreenNumber"));
        let number = number.and_then(|number| number.downcast::<NSNumber>().ok());
        number.map(|number| number.unsignedIntValue()) == wanted.map(|display| display.0)
    };
    screens.iter().find(|screen| is_wanted(screen)).or_else(|| screens.firstObject())
}

/// Puts the composer above the menu bar, the notch and its handle, on every space.
#[cfg(target_os = "macos")]
fn raise(window: &WebviewWindow) -> tauri::Result<()> {
    use objc2_app_kit::{NSStatusWindowLevel, NSWindowCollectionBehavior};

    let target = window.clone();
    window.run_on_main_thread(move || {
        let Some(window) = appkit(&target) else { return };
        window.setLevel(NSStatusWindowLevel + 3);
        window.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
    })
}

#[cfg(not(target_os = "macos"))]
fn raise(_window: &WebviewWindow) -> tauri::Result<()> {
    Ok(())
}

/// Covers a whole display with a window, above the menu bar and on every space.
#[cfg(target_os = "macos")]
fn float(window: &WebviewWindow) -> tauri::Result<()> {
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSStatusWindowLevel, NSWindowCollectionBehavior};

    let target = window.clone();
    window.run_on_main_thread(move || {
        let Some(marker) = MainThreadMarker::new() else { return };
        let Some(window) = appkit(&target) else { return };
        window.setLevel(NSStatusWindowLevel + 1);
        window.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );
        // Stays when `hide_composer` hides the rest of the application.
        window.setCanHide(false);
        // Position and size at once: AppKit measures from the bottom left, so setting them one
        // after the other leaves the window in the wrong place.
        if let Some(screen) = screen(target.app_handle(), marker) {
            window.setFrame_display(screen.frame(), true);
        }
    })
}

#[cfg(not(target_os = "macos"))]
fn float(window: &WebviewWindow) -> tauri::Result<()> {
    let Some(monitor) = window.primary_monitor()? else { return Ok(()) };
    window.set_size(*monitor.size())?;
    window.set_position(*monitor.position())
}

/// Returns the height of the camera housing at the top of the display that Dex works on, in points.
#[cfg(target_os = "macos")]
pub(crate) fn safe_area_top(app: &AppHandle) -> f64 {
    use std::sync::mpsc::channel;

    use objc2::MainThreadMarker;

    fn read(app: &AppHandle, marker: MainThreadMarker) -> f64 {
        screen(app, marker).map_or(0.0, |screen| screen.safeAreaInsets().top)
    }
    if let Some(marker) = MainThreadMarker::new() {
        return read(app, marker);
    }
    let (send, receive) = channel();
    let handle = app.clone();
    let asked = app.run_on_main_thread(move || {
        if let Some(marker) = MainThreadMarker::new() {
            let _ = send.send(read(&handle, marker));
        }
    });
    asked.ok().and_then(|()| receive.recv().ok()).unwrap_or(0.0)
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn safe_area_top(_app: &AppHandle) -> f64 {
    0.0
}

#[cfg(test)]
mod tests {
    use super::belongs_in_dock;

    #[cfg(target_os = "macos")]
    #[test]
    fn the_top_of_a_display_is_measured_from_the_main_one() {
        use super::from_top;
        assert!(from_top(0.0, 900.0, 900.0).abs() < f64::EPSILON, "the main one itself");
        assert!((from_top(900.0, 1080.0, 900.0) + 1080.0).abs() < f64::EPSILON, "above it");
        assert!((from_top(-180.0, 1080.0, 900.0)).abs() < f64::EPSILON, "beside it, same top");
    }

    #[test]
    fn dex_leaves_the_dock_when_a_question_may_have_to_show_over_another_app() {
        assert!(belongs_in_dock(true, false, false), "open settings can be switched to");
        assert!(belongs_in_dock(true, true, true));
        assert!(!belongs_in_dock(true, false, true), "the user works in another app");
        assert!(!belongs_in_dock(false, false, false));
    }
}
