//! Follows what scrolls: where it is, how far it has come, and the buttons of a feed.
//!
//! All of it is asked through the accessibility API, on the thread of the hands.

#[cfg(not(target_os = "macos"))]
pub(crate) use fallback::{
    Followed, SPOTS, find, is_in_front, is_shown, is_writing, look, look_elsewhere, step,
};
#[cfg(target_os = "macos")]
pub(crate) use macos::{
    Followed, SPOTS, find, is_in_front, is_shown, is_writing, look, look_elsewhere, step,
};

use dex_core::scroll::Feed;

use crate::wheel::Aim;

/// What takes up most of the window in front, and can scroll.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Place {
    pub(crate) aim: Aim,
    /// What can be seen of it: the left, top, right and bottom edge on the desktop.
    pub(crate) area: [i32; 4],
    pub(crate) feed: Option<Feed>,
}

/// How it is at some moment.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Sight {
    /// On most sites, each video of a feed has an address of its own.
    pub(crate) address: Option<String>,
    /// How far the video is, from 0 to 1, if the page has a slider for that.
    pub(crate) share: Option<f32>,
    /// Something in the page and where it is. Either changes whenever the page moves. 0 is the scroll
    /// bar, which is always right.
    pub(crate) position: Option<(u32, f64)>,
}

/// How to get to another video of a feed, the best way first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// The button that the page has for it.
    Button,
    /// The arrow key up or down.
    Key,
    /// The one to the side, which some versions of Facebook take instead.
    SideKey,
}

impl Step {
    /// Returns the ways that work on a site.
    pub(crate) const fn ways(feed: Feed) -> &'static [Self] {
        match feed {
            // There, a click on the button does nothing for whoever is signed in.
            Feed::TikTok => &[Self::Key],
            Feed::Facebook => &[Self::Button, Self::Key, Self::SideKey],
            _ => &[Self::Button, Self::Key],
        }
    }
}

/// Returns whether a button leads to the next video, or to the one before. Pages choose these names,
/// so only what is known counts.
#[cfg_attr(not(target_os = "macos"), expect(dead_code, reason = "nothing scrolls there"))]
fn leads(name: &str, is_back: bool) -> bool {
    const NEXT: [&str; 8] = [
        "next video",
        "next reel",
        "next short",
        "next card",
        "navigate to next reel",
        "go to next reel",
        "go to next video",
        "down chevron",
    ];
    const BACK: [&str; 8] = [
        "previous video",
        "previous reel",
        "previous short",
        "previous card",
        "navigate to previous reel",
        "go to previous reel",
        "go to previous video",
        "up chevron",
    ];
    let name = name.trim().to_lowercase();
    if is_back { BACK } else { NEXT }.contains(&name.as_str())
}

#[cfg(target_os = "macos")]
#[expect(unsafe_code, reason = "the accessibility and window APIs are C interfaces")]
mod macos {
    use std::ptr::{self, NonNull};

    use dex_core::action::Key;
    use dex_core::kill::Generation;
    use dex_core::safety::Owner;
    use dex_core::scroll::Feed;
    use objc2_app_kit::NSWorkspace;
    use objc2_application_services::{AXError, AXUIElement, AXValueType};
    use objc2_core_foundation::{
        CFArray, CFDictionary, CFNumber, CFRetained, CFString, CFType, CFURL, CGPoint, CGRect,
        CGSize,
    };
    use objc2_core_graphics::{
        CGRectMakeWithDictionaryRepresentation, CGWindowListCopyWindowInfo, CGWindowListOption,
        kCGNullWindowID, kCGWindowBounds, kCGWindowLayer, kCGWindowNumber, kCGWindowOwnerPID,
    };

    use super::{Place, Sight, Step, leads};
    use crate::ActuationError;
    use crate::accessibility::{attribute, focused, text, unpack};
    use crate::input::Hands;
    use crate::page::{Element, Largest, front, largest, press, search};
    use crate::wheel::Aim;

    /// How far down its window a page is taken by the wheel. The middle is often a picture that can
    /// be moved by itself, such as a map.
    const HEIGHT: f64 = 0.42;
    /// Parts of the page, as shares of its size, where to look for something to follow.
    pub(crate) const SPOTS: [(f64, f64); 7] =
        [(0.5, 0.5), (0.4, 0.4), (0.6, 0.6), (0.5, 0.3), (0.35, 0.65), (0.65, 0.35), (0.5, 0.75)];

    /// What Dex follows, as the application knows it.
    pub(crate) struct Followed {
        app: Element,
        process: i32,
        window: Element,
        /// The page, the document or the list.
        part: Element,
        /// What can be seen of it, on the desktop.
        area: [f64; 4],
        /// Its scroll bar, which knows how far it is. Chromium and Firefox have none.
        bar: Option<Element>,
        /// Something in it, and which one that is.
        mark: Option<(u32, Element)>,
        marks: u32,
        /// Where to look for that first.
        spots: usize,
        /// The address for which there was a look for a slider, and what was found.
        slider: Option<(String, Option<Element>)>,
    }

    // SAFETY: an accessibility element is an immutable Core Foundation object that names a process and
    // something in it. Its reference count is atomic.
    unsafe impl Send for Followed {}

    fn frame(element: &AXUIElement) -> Option<[f64; 4]> {
        let position: CGPoint = unpack(&*attribute(element, "AXPosition")?, AXValueType::CGPoint)?;
        let size: CGSize = unpack(&*attribute(element, "AXSize")?, AXValueType::CGSize)?;
        Some([position.x, position.y, position.x + size.width, position.y + size.height])
    }

    fn common(one: [f64; 4], other: [f64; 4]) -> Option<[f64; 4]> {
        let area = [
            one[0].max(other[0]),
            one[1].max(other[1]),
            one[2].min(other[2]),
            one[3].min(other[3]),
        ];
        (area[2] - area[0] > 40.0 && area[3] - area[1] > 40.0).then_some(area)
    }

    fn number(value: &CFNumber) -> Option<f64> {
        value.as_f64()
    }

    /// Finds what takes up most of the window in front, and follows that from now on.
    pub(crate) fn find(hands: &mut Hands) -> Option<Place> {
        hands.followed = None;
        let front = front()?;
        let window = frame(&front.window)?;
        let Largest { page, field, area } = largest(front.window.clone());
        let beside = field.as_ref().map_or(0.0, |(size, _)| *size);
        let is_page = page.as_ref().is_some_and(|(size, _)| *size >= beside);
        let part = page
            .filter(|_| is_page)
            .or(field)
            .or(area)
            .map_or_else(|| front.window.clone(), |(_, part)| part);
        let area = frame(&part).and_then(|part| common(part, window)).unwrap_or(window);
        let at = (f64::midpoint(area[0], area[2]), area[1] + (area[3] - area[1]) * HEIGHT);
        let aim = aim(front.process, at)?;
        let address = is_page.then(|| address(&part)).flatten();
        let parent: Option<Element> = attribute(&part, "AXParent");
        let bar = attribute(&part, "AXVerticalScrollBar")
            .or_else(|| attribute(&*parent?, "AXVerticalScrollBar"));
        hands.followed = Some(Followed {
            app: front.app,
            process: front.process,
            window: front.window,
            part,
            area,
            bar,
            mark: None,
            marks: 0,
            spots: 0,
            slider: None,
        });
        #[expect(clippy::cast_possible_truncation, reason = "a desktop is far smaller than that")]
        let edges = area.map(|edge| edge.round() as i32);
        Some(Place { aim, area: edges, feed: address.and_then(|address| Feed::at(&address)) })
    }

    fn address(page: &AXUIElement) -> Option<String> {
        attribute::<CFURL>(page, "AXURL").map(|url| url.string().to_string())
    }

    /// Finds the number of the window of an application that is at a place.
    fn aim(process: i32, at: (f64, f64)) -> Option<Aim> {
        let options =
            CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
        let windows = CGWindowListCopyWindowInfo(options, kCGNullWindowID)?;
        // SAFETY: the system documents this as an array of dictionaries with strings as keys.
        let windows: CFRetained<CFArray<CFDictionary<CFString, CFType>>> =
            unsafe { CFRetained::cast_unchecked(windows) };
        // The one in front comes first.
        windows.iter().find_map(|window| {
            // SAFETY: these are constants of the system.
            let (owner, layer, id, bounds) =
                unsafe { (kCGWindowOwnerPID, kCGWindowLayer, kCGWindowNumber, kCGWindowBounds) };
            let number = |key| window.get(key)?.downcast::<CFNumber>().ok()?.as_i64();
            if number(owner)? != i64::from(process) || number(layer)? != 0 {
                return None;
            }
            let bounds = window.get(bounds)?.downcast::<CFDictionary>().ok()?;
            let mut area = CGRect::ZERO;
            // SAFETY: the dictionary is the one that the system has made for this purpose, and `area`
            // is a valid place for the result.
            unsafe { CGRectMakeWithDictionaryRepresentation(Some(&bounds), &raw mut area) }
                .then_some(())?;
            let corner = (area.origin.x, area.origin.y);
            let is_there = (corner.0..corner.0 + area.size.width).contains(&at.0)
                && (corner.1..corner.1 + area.size.height).contains(&at.1);
            is_there.then_some(Aim { process, window: number(id)?, at, corner })
        })
    }

    /// Returns whether the user has the window with what Dex follows in front.
    pub(crate) fn is_in_front(hands: &Hands) -> bool {
        let Some(followed) = &hands.followed else { return false };
        let front = NSWorkspace::sharedWorkspace().frontmostApplication();
        front.map(|front| front.processIdentifier()) == Some(followed.process)
            && attribute(&followed.app, "AXFocusedWindow").is_none_or(|window: Element| {
                // Not every application says which one it is.
                window == followed.window
            })
    }

    /// Returns whether the user has the page itself in front, and not only another one in the same
    /// window. That takes a moment to find out.
    pub(crate) fn is_shown(hands: &Hands) -> bool {
        let Some(followed) = &hands.followed else { return false };
        is_in_front(hands)
            && largest(followed.window.clone()).page.is_some_and(|(_, page)| page == followed.part)
    }

    /// Returns whether the user writes something right now, or enters a password.
    pub(crate) fn is_writing() -> bool {
        focused()
            .is_some_and(|target| target.editable || target.secure || target.owner != Owner::App)
    }

    /// Returns how it is now, or `None` if it is gone.
    pub(crate) fn look(hands: &mut Hands, is_feed: bool) -> Option<Sight> {
        let followed = hands.followed.as_mut()?;
        // Everything has a role, unless it is not there any more.
        text(&followed.part, "AXRole")?;
        if !is_feed {
            return Some(Sight { position: followed.position(), ..Sight::default() });
        }
        let address = address(&followed.part);
        let share = address.as_deref().and_then(|address| followed.share(address));
        Some(Sight { address, share, position: None })
    }

    /// Follows something else in the page, because the last one stays where it is.
    pub(crate) fn look_elsewhere(hands: &mut Hands) {
        if let Some(followed) = &mut hands.followed {
            followed.mark = None;
            followed.spots = (followed.spots + 1) % SPOTS.len();
        }
    }

    impl Followed {
        fn position(&mut self) -> Option<(u32, f64)> {
            if let Some(bar) = &self.bar
                && let Some(value) = attribute::<CFNumber>(bar, "AXValue")
            {
                return Some((0, number(&value)?));
            }
            let is_followed = |area: [f64; 4], element: &AXUIElement| {
                // What is larger than the window looks as if it stood still.
                frame(element).filter(|[_, top, _, bottom]| {
                    *top > area[1] + 6.0
                        && *bottom < area[3] - 6.0
                        && (4.0..(area[3] - area[1]) * 0.5).contains(&(bottom - top))
                })
            };
            if let Some((id, element)) = &self.mark
                && let Some([_, top, ..]) = is_followed(self.area, element)
            {
                return Some((*id, top));
            }
            let [left, top, right, bottom] = self.area;
            let spots = SPOTS.iter().cycle().skip(self.spots).take(SPOTS.len());
            let found = { spots }.find_map(|(x, y)| {
                let element =
                    self.element_at(left + (right - left) * x, top + (bottom - top) * y)?;
                let [_, top, ..] = is_followed(self.area, &element)?;
                Some((element, top))
            });
            let (element, top) = found?;
            self.marks += 1;
            self.mark = Some((self.marks, element));
            Some((self.marks, top))
        }

        fn element_at(&self, x: f64, y: f64) -> Option<Element> {
            let mut found: *const AXUIElement = ptr::null();
            #[expect(clippy::cast_possible_truncation, reason = "a desktop is far smaller")]
            // SAFETY: `found` is a valid place for one pointer and outlives the call. The application
            // is never Dex itself.
            let status = unsafe {
                self.app.copy_element_at_position(x as f32, y as f32, NonNull::from(&mut found))
            };
            let found = NonNull::new(found.cast_mut()).filter(|_| status == AXError::Success)?;
            // SAFETY: on success the API returns a reference that the caller owns.
            Some(unsafe { CFRetained::from_raw(found) })
        }

        /// Returns how far the video is.
        fn share(&mut self, address: &str) -> Option<f32> {
            if self.slider.as_ref().is_none_or(|(of, slider)| {
                // It can come a little later than the video.
                of != address || slider.as_ref().is_none_or(|slider| frame(slider).is_none())
            }) {
                self.slider = Some((address.to_owned(), self.find_slider()));
            }
            let slider = self.slider.as_ref()?.1.as_ref()?;
            let value = number(&*attribute::<CFNumber>(slider, "AXValue")?)?;
            let most = attribute::<CFNumber>(slider, "AXMaxValue").and_then(|most| number(&most));
            // TikTok counts from 0 to 1 and still says that 100 is the end.
            let most = if Feed::at(address) == Some(Feed::TikTok) { 1.0 } else { most? };
            #[expect(clippy::cast_possible_truncation, reason = "a share from 0 to 1")]
            let share = (value / most) as f32;
            (0.0..=1.0).contains(&share).then_some(share)
        }

        /// The one along the lower edge of the video. Another one may be there for the volume.
        fn find_slider(&self) -> Option<Element> {
            let middle = f64::midpoint(self.area[1], self.area[3]);
            let sliders = search(&self.part, "AXControlSearchKey").into_iter().filter(|control| {
                let name = ["AXDescription", "AXTitle"].map(|name| text(control, name));
                let is_volume =
                    name.iter().flatten().any(|name| name.to_lowercase().contains("volume"));
                text(control, "AXRole").as_deref() == Some("AXSlider") && !is_volume
            });
            let seen = sliders.filter_map(|slider| {
                let [left, top, right, _] = common(frame(&slider)?, self.area).or_else(|| {
                    // It is only a few points high.
                    frame(&slider)
                        .filter(|slider| slider[1] < self.area[3] && slider[3] > self.area[1])
                })?;
                (top > middle && right - left > 80.0).then_some((right - left, slider))
            });
            seen.max_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, slider)| slider)
        }
    }

    /// Goes to another video of a feed. Returns whether there was a way to do that. Whether the page
    /// has taken it shows afterwards.
    pub(crate) fn step(
        hands: &mut Hands,
        way: Step,
        is_back: bool,
        generation: Generation,
    ) -> Result<bool, ActuationError> {
        hands.check(generation)?;
        let key = match (way, is_back) {
            (Step::Button, _) => {
                let Some(followed) = &hands.followed else { return Ok(false) };
                let buttons = search(&followed.part, "AXButtonSearchKey");
                let button = buttons.iter().find(|button| {
                    let names = ["AXDescription", "AXTitle"].map(|name| text(button, name));
                    let is_off = attribute::<objc2_core_foundation::CFBoolean>(button, "AXEnabled")
                        .is_some_and(|enabled| !enabled.as_bool());
                    !is_off && names.iter().flatten().any(|name| leads(name, is_back))
                });
                let Some(button) = button.cloned() else { return Ok(false) };
                return press(hands, &button, generation);
            }
            (Step::Key, false) => Key::Down,
            (Step::Key, true) => Key::Up,
            (Step::SideKey, false) => Key::Right,
            (Step::SideKey, true) => Key::Left,
        };
        // Anywhere else it would move the cursor in what somebody writes.
        let is_safe = is_shown(hands) && !is_writing();
        if is_safe {
            hands.press(&[], key, generation)?;
        }
        Ok(is_safe)
    }
}

/// Nothing scrolls by itself on other systems so far.
#[cfg(not(target_os = "macos"))]
mod fallback {
    use dex_core::kill::Generation;

    use super::{Place, Sight, Step};
    use crate::ActuationError;
    use crate::input::Hands;

    pub(crate) struct Followed;

    pub(crate) const SPOTS: [(f64, f64); 0] = [];

    pub(crate) fn is_shown(_hands: &Hands) -> bool {
        false
    }

    pub(crate) fn is_writing() -> bool {
        false
    }

    pub(crate) fn find(_hands: &mut Hands) -> Option<Place> {
        None
    }

    pub(crate) fn is_in_front(_hands: &Hands) -> bool {
        false
    }

    pub(crate) fn look(_hands: &mut Hands, _is_feed: bool) -> Option<Sight> {
        None
    }

    pub(crate) fn look_elsewhere(_hands: &mut Hands) {}

    #[expect(clippy::unnecessary_wraps, reason = "the same as on macOS")]
    pub(crate) fn step(
        _hands: &mut Hands,
        _way: Step,
        _is_back: bool,
        _generation: Generation,
    ) -> Result<bool, ActuationError> {
        Ok(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_buttons_lead_to_another_video() {
        for name in ["Next video", " next reel ", "Down chevron", "Next card"] {
            assert!(leads(name, false) && !leads(name, true), "{name}");
        }
        for name in ["Previous video", "Navigate to previous reel"] {
            assert!(leads(name, true) && !leads(name, false), "{name}");
        }
        // A page can call its buttons whatever it likes.
        for name in ["", "Next", "Next: buy now", "Follow", "Next video and subscribe", "Like"] {
            assert!(!leads(name, false) && !leads(name, true), "{name}");
        }
    }

    #[test]
    fn every_feed_has_a_way() {
        let feeds = [Feed::YouTube, Feed::Instagram, Feed::Facebook, Feed::TikTok, Feed::Snapchat];
        assert!(feeds.into_iter().all(|feed| !Step::ways(feed).is_empty()));
    }
}
