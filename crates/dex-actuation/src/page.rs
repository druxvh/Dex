//! Reads the web page in front, and presses what is in it.
//!
//! Browsers describe a page through the accessibility API. Pressing a link there hits that link,
//! wherever it is by then, and leaves the pointer alone. It also counts as something the user did,
//! which a page needs before it may play sound.
//!
//! Everything here is about another application. None of it may ever ask about Dex's own windows,
//! see `accessibility.rs`.

#[cfg(target_os = "macos")]
pub(crate) use macos::{Player, address, player, press_best, press_play};

#[cfg(not(target_os = "macos"))]
pub(crate) use fallback::{Player, address, player, press_best, press_play};

#[cfg(target_os = "macos")]
#[expect(unsafe_code, reason = "the accessibility API is a C interface")]
mod macos {
    use std::collections::VecDeque;
    use std::ptr::{self, NonNull};
    use std::thread::sleep;
    use std::time::{Duration, Instant};

    use dex_core::action::Key;
    use dex_core::kill::Generation;
    use dex_core::video::{self, Link, Video};
    use objc2_app_kit::NSWorkspace;
    use objc2_application_services::{AXError, AXUIElement, AXValueType};
    use objc2_core_foundation::{
        CFArray, CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType, CFURL, CGPoint,
        CGSize, ConcreteType,
    };

    use crate::ActuationError;
    use crate::accessibility::{
        self, Focus, answers, ask_for_web_pages, attribute, own_process, text, unpack,
    };
    use crate::input::Hands;

    type Element = CFRetained<AXUIElement>;

    /// Longest time to look for the page in its window.
    const MAX_SEARCH: Duration = Duration::from_millis(300);
    /// A page can take longer to answer than other things, because it answers for all of itself.
    const TIMEOUT_SECONDS: f32 = 1.0;
    /// Links and buttons of a page that are looked at.
    const MAX_FOUND: i32 = 80;
    /// How long a link may take to get the focus.
    const FOCUS: Duration = Duration::from_millis(400);

    /// Addresses of what belongs to the browser itself.
    const TOOLS: [&str; 3] = ["chrome:", "chrome-extension:", "devtools:"];

    /// Where a video is that a page should have started.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum Player {
        /// There is none, or not yet.
        Missing,
        /// The browser did not let it start by itself, so the page asks for a click.
        Blocked,
        /// It has started, or is about to.
        Running,
    }

    /// Returns the address of the page in front.
    pub(crate) fn address() -> Option<String> {
        attribute::<CFURL>(&*page()?, "AXURL").map(|url| url.string().to_string())
    }

    /// Presses the best result for `words`, if the page in front has any. Returns which video that
    /// is, and whether it was pressed. If not, it can still be opened by its address.
    pub(crate) fn press_best(
        hands: &mut Hands,
        words: &str,
        generation: Generation,
    ) -> Result<Option<(Video, bool)>, ActuationError> {
        let Some(page) = page() else { return Ok(None) };
        let at = attribute::<CFURL>(&page, "AXURL").map(|url| url.string().to_string());
        if !at.is_some_and(|at| video::is_search(&at, words)) {
            return Ok(None);
        }
        let mut elements = search(&page, "AXLinkSearchKey");
        // Safari also returns what is inside of links.
        elements.retain(|element| text(element, "AXRole").as_deref() == Some("AXLink"));
        let links: Vec<Link> = elements.iter().map(|element| describe(element)).collect();
        let Some((index, video)) = video::best(&links, words) else { return Ok(None) };
        let pressed = press(hands, &elements[index], generation)?;
        Ok(Some((video, pressed)))
    }

    fn describe(link: &AXUIElement) -> Link {
        let name = ["AXDescription", "AXTitle"]
            .into_iter()
            .find_map(|name| text(link, name).filter(|name| !name.trim().is_empty()));
        Link {
            address: attribute::<CFURL>(link, "AXURL")
                .map_or_default(|url| url.string().to_string()),
            name: name.unwrap_or_default(),
            id: text(link, "AXDOMIdentifier").unwrap_or_default(),
        }
    }

    /// Returns how far the player of the page in front is.
    pub(crate) fn player() -> Player {
        let Some(page) = page() else { return Player::Missing };
        let buttons = search(&page, "AXButtonSearchKey");
        if buttons.iter().any(|button| is_large_play(button)) {
            return Player::Blocked;
        }
        let is_there = buttons.iter().any(|button| {
            // Only the player listens for this key, in any language.
            text(button, "AXKeyShortcutsValue").as_deref() == Some("k")
        });
        if is_there { Player::Running } else { Player::Missing }
    }

    /// Presses the large button that a page shows if the browser did not let it start. It is gone
    /// once a video has started, so this can't pause one. Returns whether there was one.
    pub(crate) fn press_play(
        hands: &mut Hands,
        generation: Generation,
    ) -> Result<bool, ActuationError> {
        let Some(page) = page() else { return Ok(false) };
        let buttons = search(&page, "AXButtonSearchKey");
        match buttons.iter().find(|button| is_large_play(button)) {
            Some(button) => press(hands, button, generation),
            None => Ok(false),
        }
    }

    fn is_large_play(button: &AXUIElement) -> bool {
        let is_large = classes(button).iter().any(|class| class == "ytp-large-play-button");
        is_large && {
            let size = attribute(button, "AXSize");
            let size: Option<CGSize> = size.and_then(|size| unpack(&size, AXValueType::CGSize));
            size.is_some_and(|size| size.width > 1.0 && size.height > 1.0)
        }
    }

    fn classes(element: &AXUIElement) -> Vec<String> {
        let classes = list::<CFString>(attribute(element, "AXDOMClassList"));
        classes.iter().map(ToString::to_string).collect()
    }

    /// Presses something in a page, and returns whether the page took it.
    ///
    /// Safari and Firefox take a press. Chromium offers that to screen readers only, but gives the
    /// focus to a link, and then the enter key is a click on it.
    fn press(
        hands: &mut Hands,
        element: &Element,
        generation: Generation,
    ) -> Result<bool, ActuationError> {
        hands.check(generation)?;
        if offers(element, "AXPress") {
            // SAFETY: the element and the name are valid objects.
            let status = unsafe { element.perform_action(&CFString::from_static_str("AXPress")) };
            return Ok(status == AXError::Success);
        }
        let focus = CFString::from_static_str("AXFocused");
        // SAFETY: both arguments are valid objects, and the value is a boolean as documented.
        let _ = unsafe { element.set_attribute_value(&focus, CFBoolean::new(true)) };
        let start = Instant::now();
        while accessibility::focus() != Some(Focus::Other(element.clone())) {
            if start.elapsed() > FOCUS {
                return Ok(false);
            }
            sleep(Duration::from_millis(20));
        }
        hands.press(&[], Key::Enter, generation)?;
        Ok(true)
    }

    fn offers(element: &AXUIElement, action: &str) -> bool {
        let mut names: *const CFArray = ptr::null();
        // SAFETY: `names` is a valid place for one pointer and outlives the call.
        let status = unsafe { element.copy_action_names(NonNull::from(&mut names)) };
        let names = list::<CFString>(owned(status, names.cast()));
        names.iter().any(|name| name.to_string() == action)
    }

    /// Returns the page that takes up most of the window in front.
    fn page() -> Option<Element> {
        let front = NSWorkspace::sharedWorkspace().frontmostApplication()?;
        let process = front.processIdentifier();
        if process == own_process() {
            return None;
        }
        // SAFETY: any process id is valid; for a dead process every question fails.
        let app = unsafe { AXUIElement::new_application(process) };
        ask_for_web_pages(&app);
        let window: Element = attribute(&app, "AXFocusedWindow")?;
        let page = largest_page(window)?;
        // SAFETY: the element is valid. The limit holds for this object only.
        let _ = unsafe { page.set_messaging_timeout(TIMEOUT_SECONDS) };
        Some(page)
    }

    fn largest_page(window: Element) -> Option<Element> {
        let questions = ["AXRole", "AXChildren", "AXPosition", "AXSize", "AXURL"]
            .map(CFString::from_static_str);
        let questions = CFArray::from_retained_objects(&questions);
        let mut queue = VecDeque::from([window]);
        let (start, mut frame) = (Instant::now(), None);
        let mut largest: Option<(f64, Element)> = None;
        while let Some(element) = queue.pop_front().filter(|_| start.elapsed() < MAX_SEARCH) {
            let Some(answers) = answers(&element, questions.as_opaque()) else { continue };
            let role = answers.get(0).and_then(|role| role.downcast::<CFString>().ok());
            let role = role.map_or_default(|role| role.to_string());
            let area = answers.get(2).zip(answers.get(3)).and_then(|(position, size)| {
                let position =
                    unpack::<CGPoint>(&*position.downcast().ok()?, AXValueType::CGPoint)?;
                let size = unpack::<CGSize>(&*size.downcast().ok()?, AXValueType::CGSize)?;
                Some([position.x, position.y, position.x + size.width, position.y + size.height])
            });
            let window = *frame.get_or_insert(area.unwrap_or_default());
            if role == "AXWebArea" {
                let address = answers.get(4).and_then(|url| url.downcast::<CFURL>().ok());
                let address = address.map_or_default(|url| url.string().to_string());
                let seen = area.map_or(0.0, |area| overlap(area, window));
                if !TOOLS.iter().any(|tool| address.starts_with(tool))
                    && largest.as_ref().is_none_or(|(other, _)| seen > *other)
                {
                    largest = Some((seen, element));
                }
                continue; // frames belong to the page around them
            }
            // Mail has thousands of rows next to its page.
            if !["AXTable", "AXOutline", "AXToolbar", "AXMenuBar"].contains(&role.as_str()) {
                queue.extend(list(answers.get(1).and_then(|list| list.downcast().ok())));
            }
        }
        largest.map(|(_, page)| page)
    }

    /// Returns how much of one area is in another.
    fn overlap(area: [f64; 4], other: [f64; 4]) -> f64 {
        let width = area[2].min(other[2]) - area[0].max(other[0]);
        let height = area[3].min(other[3]) - area[1].max(other[1]);
        width.max(0.0) * height.max(0.0)
    }

    /// Returns all elements of a kind in a page, in the order of the page, with one question.
    ///
    /// Firefox needs both a limit and a direction, and `WebKit` returns one element without a limit.
    fn search(page: &AXUIElement, kind: &'static str) -> Vec<Element> {
        let [key, direction, limit, kind, next] =
            ["AXSearchKey", "AXDirection", "AXResultsLimit", kind, "AXDirectionNext"]
                .map(CFString::from_static_str);
        let most = CFNumber::new_i32(MAX_FOUND);
        let values: [&CFType; 3] = [&kind, &next, &most];
        let question = CFDictionary::from_slices(&[&*key, &*direction, &*limit], &values);
        list(ask(page, "AXUIElementsForSearchPredicate", question.as_opaque()))
    }

    /// Asks something about something else, such as the elements of a kind in a page.
    fn ask<T: ConcreteType>(
        element: &AXUIElement,
        name: &'static str,
        parameter: &CFType,
    ) -> Option<CFRetained<T>> {
        let (name, mut value) = (CFString::from_static_str(name), ptr::null());
        // SAFETY: `parameter` is a valid object whose type the application checks, and `value` is a
        // valid place for one pointer that outlives the call.
        let status = unsafe {
            element.copy_parameterized_attribute_value(&name, parameter, NonNull::from(&mut value))
        };
        owned(status, value)
    }

    fn owned<T: ConcreteType>(status: AXError, value: *const CFType) -> Option<CFRetained<T>> {
        let value = NonNull::new(value.cast_mut()).filter(|_| status == AXError::Success)?;
        // SAFETY: on success these functions return a reference that the caller owns.
        unsafe { CFRetained::from_raw(value) }.downcast().ok()
    }

    /// Returns everything of a kind that is in an array from an application.
    fn list<T: ConcreteType>(array: Option<CFRetained<CFArray>>) -> Vec<CFRetained<T>> {
        let Some(array) = array else { return Vec::new() };
        // SAFETY: arrays that applications return through this API hold CF objects.
        let array: CFRetained<CFArray<CFType>> = unsafe { CFRetained::cast_unchecked(array) };
        array.iter().filter_map(|item| item.downcast().ok()).collect()
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn only_what_can_be_seen_of_a_page_counts() {
            let window = [100.0, 100.0, 1_100.0, 900.0];
            let area = |area| overlap(area, window);
            assert!((area(window) - 800_000.0).abs() < 1.0);
            assert!((area([600.0, 500.0, 2_000.0, 2_000.0]) - 200_000.0).abs() < 1.0);
            assert!(area([2_000.0, 0.0, 3_000.0, 900.0]).abs() < 1.0, "next to it");
        }
    }
}

/// Nobody describes a page on other systems so far.
#[cfg(not(target_os = "macos"))]
mod fallback {
    use dex_core::kill::Generation;
    use dex_core::video::Video;

    use crate::ActuationError;
    use crate::input::Hands;

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum Player {
        Missing,
        #[expect(dead_code, reason = "nothing can tell")]
        Blocked,
        #[expect(dead_code, reason = "nothing can tell")]
        Running,
    }

    pub(crate) fn address() -> Option<String> {
        None
    }

    pub(crate) fn player() -> Player {
        Player::Missing
    }

    #[expect(clippy::unnecessary_wraps, reason = "the same as on macOS")]
    pub(crate) fn press_best(
        _hands: &mut Hands,
        _words: &str,
        _generation: Generation,
    ) -> Result<Option<(Video, bool)>, ActuationError> {
        Ok(None)
    }

    #[expect(clippy::unnecessary_wraps, reason = "the same as on macOS")]
    pub(crate) fn press_play(
        _hands: &mut Hands,
        _generation: Generation,
    ) -> Result<bool, ActuationError> {
        Ok(false)
    }
}
