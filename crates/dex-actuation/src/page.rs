//! Reads the web page in front, and presses what is in it.
//!
//! Browsers describe a page through the accessibility API. Pressing a link there hits that link,
//! wherever it is by then, and leaves the pointer alone. It also counts as something the user did,
//! which a page needs before it may play sound.
//!
//! It also reads all of a page or a document, with what is scrolled out of sight. There is nothing to
//! copy and nothing to scroll for that: the application has the text and hands it out.
//!
//! Everything here is about another application. None of it may ever ask about Dex's own windows,
//! see `accessibility.rs`.

#[cfg(target_os = "macos")]
pub(crate) use macos::{
    Element, Largest, Player, Shows, address, front, largest, player, press, press_best,
    press_play, press_play_of, read, search, shows,
};

#[cfg(not(target_os = "macos"))]
pub(crate) use fallback::{
    Player, Shows, address, player, press_best, press_play, press_play_of, read, shows,
};

#[cfg(target_os = "macos")]
#[expect(unsafe_code, reason = "the accessibility API is a C interface")]
mod macos {
    use std::collections::VecDeque;
    use std::ptr::{self, NonNull};
    use std::thread::sleep;
    use std::time::{Duration, Instant};

    use dex_core::action::Key;
    use dex_core::kill::Generation;
    use dex_core::reading::Text;
    use dex_core::video::{self, Link, Video};
    use dex_core::web::WebAddress;
    use objc2_app_kit::{NSRunningApplication, NSWorkspace};
    use objc2_application_services::{
        AXError, AXTextMarkerRange, AXUIElement, AXValue, AXValueType,
    };
    use objc2_core_foundation::{
        CFArray, CFBoolean, CFDictionary, CFIndex, CFNumber, CFRange, CFRetained, CFString, CFType,
        CFURL, CGPoint, CGSize, ConcreteType,
    };
    use objc2_core_graphics::{
        CGWindowListCopyWindowInfo, CGWindowListOption, kCGNullWindowID, kCGWindowLayer,
        kCGWindowOwnerPID,
    };

    use crate::ActuationError;
    use crate::accessibility::{
        self, Focus, answers, ask_for_web_pages, attribute, own_process, text, unpack,
    };
    use crate::input::Hands;

    pub(crate) type Element = CFRetained<AXUIElement>;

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

    /// What the browser shows after one of the results of a search was pressed.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum Shows {
        /// The results, as if nothing had happened.
        Results,
        /// The video.
        Video,
        /// Something else, or nobody can tell.
        Other,
    }

    /// Returns the address of the page in front.
    pub(crate) fn address() -> Option<String> {
        address_of(&*page()?)
    }

    fn address_of(page: &AXUIElement) -> Option<String> {
        attribute::<CFURL>(page, "AXURL").map(|url| url.string().to_string())
    }

    /// Returns what the browser shows, wherever the user is.
    pub(crate) fn shows(video: &Video) -> Shows {
        let address = browser_page().and_then(|page| address_of(&page)).unwrap_or_default();
        if Video::at(&address).as_ref() == Some(video) {
            Shows::Video
        } else if video::has_results(&address) {
            Shows::Results
        } else {
            Shows::Other
        }
    }

    /// Presses the best result for `words`, if the browser shows any. Returns which video that
    /// is, and whether it was pressed. If not, it can still be opened by its address.
    pub(crate) fn press_best(
        hands: &mut Hands,
        words: &str,
        generation: Generation,
    ) -> Result<Option<(Video, bool)>, ActuationError> {
        let Some(page) = browser_page() else { return Ok(None) };
        if !address_of(&page).is_some_and(|at| video::is_search(&at, words)) {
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

    /// Returns how far the player of a video is, if the browser shows that one.
    pub(crate) fn player(video: &Video) -> Player {
        let Some(page) = page_of(video) else { return Player::Missing };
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

    /// Presses the large button that the page of a video shows if the browser did not let it start.
    /// Returns whether there was one.
    pub(crate) fn press_play_of(
        hands: &mut Hands,
        video: &Video,
        generation: Generation,
    ) -> Result<bool, ActuationError> {
        page_of(video).map_or(Ok(false), |page| press_large_play(hands, &page, generation))
    }

    /// The same for whatever video is in front. Other websites have such a button for a video among
    /// other things, and any page can call one of its own like that.
    pub(crate) fn press_play(
        hands: &mut Hands,
        generation: Generation,
    ) -> Result<bool, ActuationError> {
        let page = page()
            .filter(|page| address_of(page).is_some_and(|address| Video::at(&address).is_some()));
        page.map_or(Ok(false), |page| press_large_play(hands, &page, generation))
    }

    /// The button is gone once a video has started, so this can't pause one.
    fn press_large_play(
        hands: &mut Hands,
        page: &Element,
        generation: Generation,
    ) -> Result<bool, ActuationError> {
        let buttons = search(page, "AXButtonSearchKey");
        match buttons.iter().find(|button| is_large_play(button)) {
            Some(button) => press(hands, button, generation),
            None => Ok(false),
        }
    }

    /// Returns the page of a video, if the browser shows it.
    fn page_of(video: &Video) -> Option<Element> {
        let page = browser_page()?;
        (Video::at(&address_of(&page)?).as_ref() == Some(video)).then_some(page)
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
    pub(crate) fn press(
        hands: &mut Hands,
        element: &Element,
        generation: Generation,
    ) -> Result<bool, ActuationError> {
        let can_press = offers(element, "AXPress");
        hands.check(generation)?;
        if can_press {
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

    /// The application in front, which is never Dex, and its window.
    pub(crate) struct Front {
        name: String,
        pub(crate) process: i32,
        pub(crate) app: Element,
        pub(crate) window: Element,
    }

    pub(crate) fn front() -> Option<Front> {
        front_window_of(&*NSWorkspace::sharedWorkspace().frontmostApplication()?)
    }

    fn is_own_in_front() -> bool {
        let front = NSWorkspace::sharedWorkspace().frontmostApplication();
        front.is_some_and(|front| front.processIdentifier() == own_process())
    }

    /// The same for the first window that is not Dex's own, whatever has the focus.
    fn behind() -> Option<Front> {
        let process = owners().into_iter().find(|process| *process != own_process())?;
        front_window_of(&*NSRunningApplication::runningApplicationWithProcessIdentifier(process)?)
    }

    /// Returns to whom the windows on the screen belong, those in front first. Nobody has to allow that.
    fn owners() -> Vec<i32> {
        let options =
            CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements;
        let Some(windows) = CGWindowListCopyWindowInfo(options, kCGNullWindowID) else {
            return Vec::new();
        };
        // SAFETY: the system documents this as an array of dictionaries with strings as keys.
        let windows: CFRetained<CFArray<CFDictionary<CFString, CFType>>> =
            unsafe { CFRetained::cast_unchecked(windows) };
        let owner = |window: CFRetained<CFDictionary<CFString, CFType>>| {
            // SAFETY: these are constants of the system.
            let (owner, layer) = unsafe { (kCGWindowOwnerPID, kCGWindowLayer) };
            let number = |key| window.get(key)?.downcast::<CFNumber>().ok()?.as_i64();
            // Menus, the Dock and the notch are on other layers.
            (number(layer)? == 0).then(|| i32::try_from(number(owner)?).ok()).flatten()
        };
        windows.iter().filter_map(owner).collect()
    }

    fn front_window_of(front: &NSRunningApplication) -> Option<Front> {
        let process = front.processIdentifier();
        if process == own_process() {
            return None;
        }
        // SAFETY: any process id is valid; for a dead process every question fails.
        let app = unsafe { AXUIElement::new_application(process) };
        ask_for_web_pages(&app);
        let window: Element =
            attribute(&app, "AXFocusedWindow").or_else(|| attribute(&app, "AXMainWindow"))?;
        let name = front.localizedName().map_or_default(|name| name.to_string());
        Some(Front { name, process, app, window })
    }

    /// Returns the page that takes up most of the window in front.
    fn page() -> Option<Element> {
        largest(front()?.window).page.map(|(_, page)| page)
    }

    /// The same for the window that the user's browser has in front, which can be behind others.
    fn browser_page() -> Option<Element> {
        let process = crate::apps::browser_process()?;
        // SAFETY: any process id is valid; for a dead process every question fails.
        let app = unsafe { AXUIElement::new_application(process) };
        ask_for_web_pages(&app);
        let window: Element =
            attribute(&app, "AXFocusedWindow").or_else(|| attribute(&app, "AXMainWindow"))?;
        largest(window).page.map(|(_, page)| page)
    }

    /// What takes up most of a window, of each kind, and how much of it that is.
    #[derive(Default)]
    pub(crate) struct Largest {
        pub(crate) page: Option<(f64, Element)>,
        /// Something to write in, such as a document or a terminal.
        pub(crate) field: Option<(f64, Element)>,
        /// Anything else that scrolls, such as a PDF or a list.
        pub(crate) area: Option<(f64, Element)>,
    }

    pub(crate) fn largest(window: Element) -> Largest {
        let questions = ["AXRole", "AXChildren", "AXPosition", "AXSize", "AXURL"]
            .map(CFString::from_static_str);
        let questions = CFArray::from_retained_objects(&questions);
        let mut queue = VecDeque::from([window]);
        let (start, mut frame) = (Instant::now(), None);
        let mut found = Largest::default();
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
            let seen = area.map_or(0.0, |area| overlap(area, window));
            let address = answers.get(4).and_then(|url| url.downcast::<CFURL>().ok());
            let address = address.map_or_default(|url| url.string().to_string());
            let place = match role.as_str() {
                "AXWebArea" if !TOOLS.iter().any(|tool| address.starts_with(tool)) => {
                    Some(&mut found.page)
                }
                "AXTextArea" => Some(&mut found.field),
                "AXScrollArea" => Some(&mut found.area),
                _ => None,
            };
            if let Some(place) = place
                && place.as_ref().is_none_or(|(other, _)| seen > *other)
            {
                *place = Some((seen, element.clone()));
            }
            // Frames belong to the page around them, and Mail has thousands of rows next to its page.
            let is_closed = ["AXWebArea", "AXTable", "AXOutline", "AXToolbar", "AXMenuBar"];
            if !is_closed.contains(&role.as_str()) {
                queue.extend(list(answers.get(1).and_then(|list| list.downcast().ok())));
            }
        }
        if let Some((_, page)) = &found.page {
            // One answer can hold all of a page.
            // SAFETY: the element is valid. The limit holds for this object only.
            let _ = unsafe { page.set_messaging_timeout(TIMEOUT_SECONDS) };
        }
        found
    }

    /// Returns how much of one area is in another.
    fn overlap(area: [f64; 4], other: [f64; 4]) -> f64 {
        let width = area[2].min(other[2]) - area[0].max(other[0]);
        let height = area[3].min(other[3]) - area[1].max(other[1]);
        width.max(0.0) * height.max(0.0)
    }

    /// Longest text that is read, in bytes. It becomes part of a request to the model.
    const MAX_TEXT: usize = 60_000;
    /// How long an application may take until it says what is on its page. Chromium and Firefox only
    /// begin with that once somebody wants to know.
    const MAX_START: Duration = Duration::from_secs(3);
    /// Longest time to go through a page, and most elements.
    const MAX_WALK: Duration = Duration::from_millis(1_500);
    const MAX_ELEMENTS: usize = 20_000;
    /// How long the system may take to hand over to another application, after the user has typed
    /// something into Dex's box. Dex itself is in front until then.
    const HANDOVER: Duration = Duration::from_millis(900);

    /// What is around the text of a page.
    const AROUND: [&str; 5] = [
        "AXLandmarkBanner",
        "AXLandmarkComplementary",
        "AXLandmarkContentInfo",
        "AXLandmarkNavigation",
        "AXLandmarkSearch",
    ];
    /// Controls, and columns, which repeat the cells of the rows. What is in a field is what the user
    /// has typed, and nobody asked about that.
    const SKIPPED: [&str; 14] = [
        "AXButton",
        "AXCheckBox",
        "AXColumn",
        "AXComboBox",
        "AXImage",
        "AXMenu",
        "AXMenuBar",
        "AXMenuButton",
        "AXPopUpButton",
        "AXRadioButton",
        "AXScrollBar",
        "AXSlider",
        "AXTextField",
        "AXToolbar",
    ];

    /// Returns all of the text of the page or document in front, also what is out of sight.
    ///
    /// Blocks, for up to a few seconds if a browser begins with this only now.
    pub(crate) fn read() -> Option<Text> {
        let (start, mut before) = (Instant::now(), None);
        loop {
            let front = match front() {
                Some(front) => front,
                None if start.elapsed() < HANDOVER => {
                    sleep(Duration::from_millis(80));
                    continue;
                }
                // Dex's settings are open, and nobody wants to have those read to them. Another
                // application without a window shows nothing to read, whatever is behind it.
                None if is_own_in_front() => behind()?,
                None => return None,
            };
            let (text, address) = window_text(&front.window);
            // Two answers of the same length mean that a page is complete.
            let is_done = !text.trim().is_empty() && before == Some(text.len());
            if is_done || start.elapsed() > MAX_START {
                let is_cut = text.len() >= MAX_TEXT;
                let site = address.and_then(|address| WebAddress::parse(&address).ok());
                let title = self::text(&front.window, "AXTitle").filter(|title| !title.is_empty());
                return (!text.trim().is_empty()).then(|| Text {
                    title: title.unwrap_or(front.name),
                    site: site.map(|site| site.site().to_owned()),
                    text,
                    is_cut,
                });
            }
            before = Some(text.len());
            sleep(Duration::from_millis(80));
        }
    }

    /// Returns the text of whatever takes up most of a window, and its address if it is a page.
    fn window_text(window: &Element) -> (String, Option<String>) {
        let Largest { page, field, area } = largest(window.clone());
        let beside = field.as_ref().map_or(0.0, |(size, _)| *size);
        let mut address = None;
        let mut text = match (page.filter(|(size, _)| *size >= beside), field, area) {
            (Some((_, page)), ..) => {
                address = attribute::<CFURL>(&page, "AXURL").map(|url| url.string().to_string());
                page_text(&page)
            }
            (None, Some((_, field)), _) => field_text(&field).unwrap_or_default(),
            (None, None, Some((_, area))) => walk(&area).0,
            (None, None, None) => walk(window).0,
        };
        text.truncate(text.floor_char_boundary(MAX_TEXT));
        (text, address)
    }

    /// Returns what is in a document, such as one of `TextEdit`, Notes or Pages. Of a terminal it is
    /// the end, because that is what matters there.
    fn field_text(field: &AXUIElement) -> Option<String> {
        let most = CFIndex::try_from(MAX_TEXT).ok()?;
        let length =
            CFIndex::try_from(attribute::<CFNumber>(field, "AXNumberOfCharacters")?.as_i64()?);
        let length = length.ok()?;
        if length <= most {
            return text(field, "AXValue");
        }
        let is_terminal = text(field, "AXRoleDescription").is_some_and(|it| it.contains("shell"));
        // The answer is empty for a range that reaches beyond the text.
        let range = CFRange { location: if is_terminal { length - most } else { 0 }, length: most };
        // SAFETY: `range` is of the given type, and the call copies it.
        let range = unsafe { AXValue::new(AXValueType::CFRange, NonNull::from(&range).cast()) }?;
        Some(ask::<CFString>(field, "AXStringForRange", &range)?.to_string())
    }

    fn page_text(page: &Element) -> String {
        let part = main_part(page).unwrap_or_else(|| page.clone());
        // Only `WebKit` counts layouts, and only `WebKit` breaks lines between paragraphs if it hands
        // out all of the text at once.
        if attribute::<CFNumber>(page, "AXLayoutCount").is_some() {
            return webkit_text(page, &part);
        }
        match walk(&part) {
            (text, true) => text,
            (text, false) => text_of(page, &part).unwrap_or(text), // "One paragraph.The next"
        }
    }

    /// Returns the main part of a page, or the article that makes up most of it.
    fn main_part(page: &AXUIElement) -> Option<Element> {
        let mut longest: [Option<(i64, Element)>; 2] = [None, None];
        // Articles are landmarks in Chromium, and have a key of their own elsewhere.
        let parts = search(page, "AXLandmarkSearchKey");
        for part in parts.into_iter().chain(search(page, "AXArticleSearchKey")) {
            let subrole = text(&part, "AXSubrole").unwrap_or_default();
            let kinds = ["AXLandmarkMain", "AXDocumentArticle"];
            let Some(kind) = kinds.iter().position(|kind| *kind == subrole) else { continue };
            let length = length_of(page, &part);
            if longest[kind].as_ref().is_none_or(|(other, _)| length > *other) {
                longest[kind] = Some((length, part));
            }
        }
        let whole = length_of(page, page);
        let [main, article] = longest;
        let main = main.filter(|(length, _)| length * 5 > whole);
        let around = main.as_ref().map_or(whole, |(length, _)| *length);
        article.filter(|(length, _)| length * 2 > around).or(main).map(|(_, part)| part)
    }

    /// Asks a page something about the text of a part of it.
    fn about<T: ConcreteType>(
        page: &AXUIElement,
        part: &AXUIElement,
        name: &'static str,
    ) -> Option<CFRetained<T>> {
        let range: CFRetained<AXTextMarkerRange> =
            ask(page, "AXTextMarkerRangeForUIElement", part)?;
        ask(page, name, &range)
    }

    fn text_of(page: &AXUIElement, part: &AXUIElement) -> Option<String> {
        let text = about::<CFString>(page, part, "AXStringForTextMarkerRange")?;
        Some(text.to_string().replace('\u{fffc}', "")) // stands for pictures and controls
    }

    fn length_of(page: &AXUIElement, part: &AXUIElement) -> i64 {
        let length = about::<CFNumber>(page, part, "AXLengthForTextMarkerRange");
        length.and_then(|length| length.as_i64()).unwrap_or(0)
    }

    /// Takes the text in one answer, and what is around it out again.
    fn webkit_text(page: &AXUIElement, part: &AXUIElement) -> String {
        let mut all = text_of(page, part).unwrap_or_default();
        for landmark in search(part, "AXLandmarkSearchKey") {
            if text(&landmark, "AXSubrole").is_some_and(|name| AROUND.contains(&name.as_str()))
                && let Some(noise) = text_of(page, &landmark).filter(|noise| noise.len() > 3)
                && let Some(at) = all.find(&noise)
            {
                all.replace_range(at..at + noise.len(), "");
            }
        }
        // The answer for a page leaves out the text of its frames.
        for frame in search(part, "AXFrameSearchKey") {
            all.extend(text_of(&frame, &frame).filter(|inner| inner.len() > 500));
        }
        all
    }

    /// Where an element was found.
    #[derive(Debug, Clone, Copy, Default)]
    struct Place {
        in_article: bool,
        in_table: bool,
        in_header: bool,
    }

    /// What is next on the way through a page.
    enum Step {
        Visit(Element, Place),
        End(&'static str),
        /// Takes the text since this position out again if it only asks for consent.
        Judge(usize),
    }

    /// Collects the text of a page in the order it is read. Returns whether that is all of it.
    fn walk(root: &Element) -> (String, bool) {
        let questions = ["AXRole", "AXSubrole", "AXChildren", "AXValue", "AXDescription"]
            .map(CFString::from_static_str);
        let questions = CFArray::from_retained_objects(&questions);
        let (start, mut visited, mut out) = (Instant::now(), 0, String::new());
        let mut steps = vec![Step::Visit(root.clone(), Place::default())];
        while let Some(step) = steps.pop() {
            let (element, place) = match step {
                Step::Visit(element, place) => (element, place),
                Step::End(end) => {
                    separate(&mut out, end);
                    continue;
                }
                Step::Judge(from) => {
                    if is_consent(out.get(from..).unwrap_or_default()) {
                        out.truncate(from);
                    }
                    continue;
                }
            };
            if out.len() > MAX_TEXT {
                break;
            }
            if visited >= MAX_ELEMENTS || start.elapsed() > MAX_WALK {
                return (out, false);
            }
            visited += 1;
            let Some(answers) = answers(&element, questions.as_opaque()) else { continue };
            let text = |index: usize| {
                let text = answers.get(index).and_then(|text| text.downcast::<CFString>().ok());
                text.map_or_default(|text| text.to_string())
            };
            let (role, subrole) = (text(0), text(1));
            if ["AXStaticText", "AXTextArea", "AXListMarker"].contains(&role.as_str()) {
                out.push_str(&text(3)); // also the single spaces between words
                continue;
            }
            let is_article = subrole == "AXDocumentArticle";
            let is_noise = SKIPPED.contains(&role.as_str())
                || AROUND.contains(&subrole.as_str())
                || (is_article && place.in_article) // a comment, going by the HTML standard
                || (role == "AXCell" && place.in_header) // repeats the first row
                || (subrole == "AXLandmarkRegion" && text(4).to_lowercase().contains("comment"));
            if is_noise && visited > 1 {
                continue;
            }
            let children: Vec<Element> =
                list(answers.get(2).and_then(|children| children.downcast().ok()));
            if children.is_empty() && role != "AXWebArea" {
                out.push_str(text(4).trim()); // iPad applications have a whole message here
                separate(&mut out, "\n"); // and Chromium has a line break as an empty group
                continue;
            }
            let end = match role.as_str() {
                "AXCell" => "\t",
                "AXLink" => "",
                _ if subrole.ends_with("StyleGroup") => "", // a word in bold or italics
                _ => "\n",
            };
            if end == "\n" {
                separate(&mut out, end);
            }
            if subrole.ends_with("Dialog") || subrole == "AXLandmarkRegion" {
                steps.push(Step::Judge(out.len()));
            }
            if role == "AXHeading" {
                out.push_str("\n## ");
            }
            steps.push(Step::End(end));
            let place = Place {
                in_article: place.in_article || is_article,
                in_table: role == "AXTable",
                in_header: place.in_table && role == "AXGroup",
            };
            steps.extend(children.into_iter().rev().map(|child| Step::Visit(child, place)));
        }
        (out, true)
    }

    /// Returns whether a part of a page only wants to be allowed to keep cookies.
    fn is_consent(text: &str) -> bool {
        let text = text.to_lowercase();
        text.len() < 3_000 && (text.contains("cookie") || text.contains("consent"))
    }

    /// Ends a line or a cell, once.
    fn separate(out: &mut String, end: &str) {
        if end == "\n" && out.ends_with('\t') {
            out.pop();
        }
        if !out.is_empty() && !out.ends_with(['\n', '\t']) {
            out.push_str(end);
        }
    }

    /// Returns all elements of a kind in a page, in the order of the page, with one question.
    ///
    /// Firefox needs both a limit and a direction, and `WebKit` returns one element without a limit.
    pub(crate) fn search(page: &AXUIElement, kind: &'static str) -> Vec<Element> {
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

        #[test]
        fn lines_and_cells_end_once() {
            let mut out = String::new();
            for (text, end) in
                [("", "\n"), ("a", "\t"), ("b", "\t"), ("", "\n"), ("c", "\n"), ("", "\n")]
            {
                out.push_str(text);
                separate(&mut out, end);
            }
            assert_eq!(out, "a\tb\nc\n");
        }

        #[test]
        fn a_banner_about_cookies_is_no_text() {
            assert!(is_consent("We value your privacy. Accept all cookies?"));
            assert!(!is_consent("A recipe with flour and sugar"));
            assert!(!is_consent(&format!("How cookies work. {}", "They do. ".repeat(500))));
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

    pub(crate) fn read() -> Option<dex_core::reading::Text> {
        None
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum Shows {
        #[expect(dead_code, reason = "nothing can tell")]
        Results,
        #[expect(dead_code, reason = "nothing can tell")]
        Video,
        Other,
    }

    pub(crate) fn shows(_video: &Video) -> Shows {
        Shows::Other
    }

    pub(crate) fn player(_video: &Video) -> Player {
        Player::Missing
    }

    #[expect(clippy::unnecessary_wraps, reason = "the same as on macOS")]
    pub(crate) fn press_play_of(
        _hands: &mut Hands,
        _video: &Video,
        _generation: Generation,
    ) -> Result<bool, ActuationError> {
        Ok(false)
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
