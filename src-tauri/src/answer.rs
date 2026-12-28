//! Shows in the box what was asked aloud, or what Dex has read, without taking the keyboard from
//! anybody.
//!
//! The user goes on working in another application meanwhile, and the window is larger than the box
//! in it. So every click goes through, except right above the box: this follows the pointer for as
//! long as an answer shows. A click on the box makes it the one that a key opens.
//!
//! It is gone before Dex begins with another request, so that Dex never clicks on it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use dex_core::action::{Action, ActionId};
use dex_core::event::ActionStatus;
use dex_core::geometry::Rect;
use dex_core::reading::Sheet;
use serde::Deserialize;
use tauri::async_runtime::spawn;
use tauri::{AppHandle, Manager as _, WebviewWindow};

use crate::Dex;
use crate::windows::{self, COMPOSER};

/// Time between two looks at the pointer. Nobody clicks sooner after getting somewhere.
const PACE: Duration = Duration::from_millis(40);

/// Where the box is in its window, in points from the upper left corner.
#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize)]
pub(crate) struct Area {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// The answer that shows, if any.
#[derive(Debug, Default)]
pub(crate) struct Answer {
    area: Mutex<Option<Area>>,
    /// The pointer is above it, so that it gets the clicks.
    catches: AtomicBool,
}

impl Answer {
    fn area(&self) -> Option<Area> {
        *self.area.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Returns what was there before.
    fn set(&self, area: Option<Area>) -> Option<Area> {
        std::mem::replace(&mut *self.area.lock().unwrap_or_else(PoisonError::into_inner), area)
    }

    pub(crate) fn is_shown(&self) -> bool {
        self.area().is_some()
    }
}

/// Hands a question to the page of the box, which calls `answered`.
pub(crate) fn look_up(app: &AppHandle, id: ActionId, text: &str) {
    let detail = serde_json::json!({ "id": id, "text": text });
    let script = format!("dispatchEvent(new CustomEvent('lookup', {{ detail: {detail} }}))");
    let asked = app.get_webview_window(COMPOSER).map(|window| window.eval(script));
    if !matches!(asked, Some(Ok(()))) {
        app.state::<Dex>().engine.answer(id, None);
    }
}

/// Hands the page of the box what is new of something to read, and shows it when that begins.
pub(crate) fn read_out(app: &AppHandle, part: &Sheet) -> tauri::Result<()> {
    let Some(window) = app.get_webview_window(COMPOSER) else { return Ok(()) };
    let detail = serde_json::json!(part);
    window.eval(format!("dispatchEvent(new CustomEvent('sheet', {{ detail: {detail} }}))"))?;
    let &Sheet::Begins { goes_on, .. } = part else { return Ok(()) };
    // Only that thread knows the displays, and so where the box goes.
    let handle = app.clone();
    app.run_on_main_thread(move || {
        crate::log(show(&handle));
        let dex = handle.state::<Dex>();
        if goes_on && dex.answer.is_shown() {
            // Dex still works on the request, and has to see what it does.
            dex.engine.set_card(false);
        }
    })
}

/// Dex has nothing more to do. Whoever asks for something next means what is behind the answer.
pub(crate) fn settle(app: &AppHandle) -> tauri::Result<()> {
    let handle = app.clone();
    // After the answer that has come just now.
    app.run_on_main_thread(move || {
        let dex = handle.state::<Dex>();
        if dex.answer.is_shown() {
            dex.engine.set_card(true);
        }
    })
}

/// Returns whether an action needs the place where an answer shows. The question about one shows
/// there, and Dex must not click on its own box.
pub(crate) const fn is_in_the_way(action: &Action, status: &ActionStatus) -> bool {
    match status {
        ActionStatus::AwaitingApproval { .. } => true,
        ActionStatus::Running => matches!(
            action,
            Action::Click { .. }
                | Action::Type { .. }
                | Action::Hotkey { .. }
                | Action::Scroll { .. }
                | Action::AutoScroll { .. }
        ),
        _ => false,
    }
}

/// Takes an answer away if it covers what Dex points at.
pub(crate) fn make_room(app: &AppHandle, area: Rect) -> tauri::Result<()> {
    let handle = app.clone();
    app.run_on_main_thread(move || {
        if card(&handle).is_some_and(|card| overlap(card, area)) {
            crate::log(dismiss(&handle).map(drop));
        }
    })
}

/// Returns the edges of the box as fractions of its display, while it shows an answer: left, top,
/// right and bottom. Only for the main thread.
fn card(app: &AppHandle) -> Option<[f64; 4]> {
    let Area { x, y, width, height } = app.state::<Dex>().answer.area()?;
    let window = app.get_webview_window(COMPOSER)?;
    let (display, corner) = (window.current_monitor().ok()??, window.outer_position().ok()?);
    let scale = display.scale_factor();
    let left = f64::from(corner.x - display.position().x) / scale + x;
    let top = f64::from(corner.y - display.position().y) / scale + y;
    let size = display.size().to_logical::<f64>(scale);
    Some([
        left / size.width,
        top / size.height,
        (left + width) / size.width,
        (top + height) / size.height,
    ])
}

fn overlap([left, top, right, bottom]: [f64; 4], area: Rect) -> bool {
    let (x, y) = (area.x.get(), area.y.get());
    x < right && x + area.width.get() > left && y < bottom && y + area.height.get() > top
}

/// Tells the page of the box what somebody is saying to Dex while it shows an answer, or that they
/// have stopped.
pub(crate) fn hear(app: &AppHandle, text: Option<&str>) -> tauri::Result<()> {
    if !app.state::<Dex>().answer.is_shown() {
        return Ok(());
    }
    let Some(window) = app.get_webview_window(COMPOSER) else { return Ok(()) };
    let detail = serde_json::json!(text);
    window.eval(format!("dispatchEvent(new CustomEvent('hearing', {{ detail: {detail} }}))"))
}

/// Brings the box to the front with an answer in it. Does nothing if the user is typing there. Only
/// for the main thread.
pub(crate) fn show(app: &AppHandle) -> tauri::Result<()> {
    let Some(window) = app.get_webview_window(COMPOSER) else { return Ok(()) };
    let answer = &app.state::<Dex>().answer;
    if window.is_visible()? && !answer.is_shown() {
        return Ok(());
    }
    windows::remember_focus(app);
    if let Some(place) = windows::composer_place(app) {
        window.set_position(place)?;
    }
    app.state::<Dex>().engine.set_card(true);
    let before = answer.set(Some(Area::default()));
    answer.catches.store(false, Ordering::Relaxed);
    window.set_ignore_cursor_events(true)?;
    order_front(&window)?;
    if before.is_none() {
        spawn(watch(app.clone()));
    }
    Ok(())
}

/// Learns where the box is now, while it shows an answer.
pub(crate) fn fit(app: &AppHandle, area: Area) {
    let dex = app.state::<Dex>();
    if let Some(now) = &mut *dex.answer.area.lock().unwrap_or_else(PoisonError::into_inner) {
        *now = area;
    }
}

/// Takes an answer away at once. Returns whether there was one.
pub(crate) fn dismiss(app: &AppHandle) -> tauri::Result<bool> {
    if app.state::<Dex>().answer.set(None).is_none() {
        return Ok(false);
    }
    if let Some(window) = app.get_webview_window(COMPOSER) {
        window.hide()?;
        windows::uncover(app);
        // Whoever opens it with a key wants to click in it.
        window.set_ignore_cursor_events(false)?;
        // Next time it folds out of the notch again.
        window.eval("dispatchEvent(new Event('blur'))")?;
    }
    Ok(true)
}

/// Makes it the box that a key opens, because the user has clicked on it or wants to type.
pub(crate) fn adopt(app: &AppHandle) -> tauri::Result<()> {
    let dex = app.state::<Dex>();
    if dex.answer.set(None).is_some()
        && let Some(window) = app.get_webview_window(COMPOSER)
    {
        window.set_ignore_cursor_events(false)?;
        // From now on it is there because the user wants that, and Dex sees it like any other window.
        dex.engine.set_card(false);
    }
    Ok(())
}

/// Lets clicks through wherever the box is not, until the answer is gone.
async fn watch(app: AppHandle) {
    while app.state::<Dex>().answer.is_shown() {
        let handle = app.clone();
        crate::log(app.run_on_main_thread(move || crate::log(follow(&handle))));
        tokio::time::sleep(PACE).await;
    }
}

fn follow(app: &AppHandle) -> tauri::Result<()> {
    let answer = &app.state::<Dex>().answer;
    let (Some(window), Some(area)) = (app.get_webview_window(COMPOSER), answer.area()) else {
        return Ok(());
    };
    let is_above = pointer_in(&window).is_some_and(|pointer| contains(area, pointer));
    if answer.catches.swap(is_above, Ordering::Relaxed) != is_above {
        window.set_ignore_cursor_events(!is_above)?;
    }
    Ok(())
}

fn contains(Area { x, y, width, height }: Area, (left, top): (f64, f64)) -> bool {
    (x..x + width).contains(&left) && (y..y + height).contains(&top)
}

/// Returns where the pointer is in a window, in points from its upper left corner. Only for the main
/// thread.
#[cfg(target_os = "macos")]
fn pointer_in(window: &WebviewWindow) -> Option<(f64, f64)> {
    let frame = windows::appkit(window)?.frame();
    let pointer = objc2_app_kit::NSEvent::mouseLocation();
    // `AppKit` measures from the bottom upwards.
    let top = frame.origin.y + frame.size.height - pointer.y;
    Some((pointer.x - frame.origin.x, top))
}

#[cfg(not(target_os = "macos"))]
fn pointer_in(window: &WebviewWindow) -> Option<(f64, f64)> {
    let (pointer, corner) = (window.cursor_position().ok()?, window.outer_position().ok()?);
    let scale = window.scale_factor().ok()?;
    Some(((pointer.x - f64::from(corner.x)) / scale, (pointer.y - f64::from(corner.y)) / scale))
}

/// Shows a window without making Dex the active application.
#[cfg(target_os = "macos")]
fn order_front(window: &WebviewWindow) -> tauri::Result<()> {
    let target = window.clone();
    window.run_on_main_thread(move || {
        if let Some(window) = windows::appkit(&target) {
            window.orderFrontRegardless();
        }
    })
}

#[cfg(not(target_os = "macos"))]
fn order_front(window: &WebviewWindow) -> tauri::Result<()> {
    window.show()
}

#[cfg(test)]
mod tests {
    use dex_core::geometry::Point;
    use dex_core::safety::Reason;

    use super::*;

    #[test]
    fn only_the_box_itself_catches_clicks() {
        let area = Area { x: 40.0, y: 0.0, width: 640.0, height: 200.0 };
        for (point, is_above) in [
            ((360.0, 100.0), true),
            ((40.0, 0.0), true),
            ((39.0, 100.0), false),
            ((681.0, 100.0), false),
            ((360.0, 201.0), false),
            ((360.0, -1.0), false),
        ] {
            assert_eq!(contains(area, point), is_above, "{point:?}");
        }
        assert!(!contains(Area::default(), (0.0, 0.0)), "until the page says where it is");
    }

    #[test]
    fn a_question_and_whatever_happens_on_the_screen_need_the_place() {
        let asks = ActionStatus::AwaitingApproval { reason: Reason::RiskyTarget };
        let open = Action::OpenApp { name: "Notes".into() };
        let typing = Action::Type { text: "a".into() };
        assert!(is_in_the_way(&open, &asks) && is_in_the_way(&typing, &ActionStatus::Running));
        assert!(!is_in_the_way(&open, &ActionStatus::Running), "nothing is clicked for that");
        assert!(!is_in_the_way(&typing, &ActionStatus::Done));
    }

    #[test]
    fn what_dex_points_at_can_be_next_to_the_box() {
        // 640 points in the middle of the top of a display with 1440 by 900.
        let card = [400.0 / 1440.0, 0.0, 1040.0 / 1440.0, 300.0 / 900.0];
        for (corners, is_covered) in [
            ([0.4, 0.05, 0.45, 0.1], true),
            ([0.2, 0.2, 0.3, 0.5], true),
            ([0.1, 0.05, 0.2, 0.1], false),
            ([0.4, 0.4, 0.5, 0.5], false),
        ] {
            let [left, top, right, bottom] = corners;
            let corner = |x, y| Point::new(x, y).unwrap();
            let area = Rect::between(corner(left, top), corner(right, bottom));
            assert_eq!(overlap(card, area), is_covered, "{corners:?}");
        }
    }

    #[test]
    fn it_shows_until_somebody_takes_it_away() {
        let answer = Answer::default();
        assert!(!answer.is_shown());
        assert_eq!(answer.set(Some(Area::default())), None);
        assert!(answer.is_shown());
        assert_eq!(answer.set(None), Some(Area::default()));
        assert!(!answer.is_shown());
    }
}
