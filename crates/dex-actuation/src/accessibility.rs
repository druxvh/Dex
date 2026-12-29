//! Reads the UI through the operating system's accessibility API.
//!
//! Dex must not ask about its own windows from here. The system answers such a question on the
//! thread that asks, and `WebKit` ends the process if that is not the main thread. So `query`
//! refuses it, and a question that could reach Dex by surprise runs on the main thread.

#[cfg(target_os = "macos")]
pub(crate) use macos::{
    Focus, answers, ask_for_web_pages, attribute, context, element_at, focus, focused,
    front_window, has_window, is_own_focus, limit_waits, own_process, text, unpack,
};
#[cfg(target_os = "macos")]
pub use macos::{has_permission, request_permission};

#[cfg(not(target_os = "macos"))]
pub(crate) use fallback::{
    context, element_at, focus, focused, front_window, is_own_focus, limit_waits,
};
#[cfg(not(target_os = "macos"))]
pub use fallback::{has_permission, request_permission};

#[cfg(target_os = "macos")]
#[expect(unsafe_code, reason = "the accessibility API is a C interface")]
mod macos {
    use std::collections::VecDeque;
    use std::ffi::c_void;
    use std::ptr::{self, NonNull};
    use std::sync::atomic::{AtomicI32, Ordering};
    use std::time::{Duration, Instant};

    use dex_core::event::{Control, DesktopContext};
    use dex_core::geometry::{Display, Point};
    use dex_core::safety::{Owner, Place, Target};
    use dispatch2::run_on_main;
    use objc2_app_kit::{
        NSApplication, NSApplicationActivationPolicy, NSRunningApplication, NSScreen, NSWindow,
        NSWorkspace,
    };
    use objc2_application_services::{
        AXCopyMultipleAttributeOptions, AXError, AXIsProcessTrusted, AXIsProcessTrustedWithOptions,
        AXUIElement, AXValue, AXValueType, kAXTrustedCheckOptionPrompt,
    };
    use objc2_core_foundation::{
        CFArray, CFBoolean, CFDictionary, CFRetained, CFString, CFType, CGPoint, CGSize,
        ConcreteType,
    };
    use objc2_foundation::{MainThreadMarker, NSPoint, NSRect};

    /// A frozen application must not freeze Dex.
    const TIMEOUT_SECONDS: f32 = 0.25;
    /// Elements visited while looking for controls. Large web pages have many thousands.
    const MAX_VISITED: usize = 3_000;
    /// Longest time spent on that. Clicks and key presses wait behind it.
    const MAX_WALK: Duration = Duration::from_millis(500);
    /// Controls reported to the model.
    const MAX_CONTROLS: usize = 80;
    /// Those around a web page, such as tabs and bookmarks, if the page has enough of its own.
    const MAX_AROUND: usize = 25;
    /// Longest name reported. Some applications expose whole documents as a label.
    const MAX_LABEL_CHARS: usize = 80;

    /// Roles that contain other things. Their name says nothing about what a click would do.
    const CONTAINER_ROLES: &[&str] =
        &["AXApplication", "AXScrollArea", "AXSplitGroup", "AXUnknown", "AXWebArea", "AXWindow"];
    /// Roles that take text.
    const EDITABLE_ROLES: &[&str] = &["AXComboBox", "AXTextArea", "AXTextField"];
    /// How far up to look for the button around an icon or a word. Web pages nest deeply.
    const MAX_ANCESTORS: usize = 8;
    const INTERACTIVE_ROLES: &[&str] = &[
        "AXButton",
        "AXCheckBox",
        "AXComboBox",
        "AXLink",
        "AXMenuButton",
        "AXMenuItem",
        "AXPopUpButton",
        "AXRadioButton",
        "AXSlider",
        "AXTab",
        "AXTextArea",
        "AXTextField",
    ];

    /// Returns whether the user has allowed Dex to control the computer.
    #[must_use]
    pub fn has_permission() -> bool {
        // SAFETY: takes no arguments and only reads the caller's own trust status.
        unsafe { AXIsProcessTrusted() }
    }

    /// Asks the operating system to show its permission prompt.
    pub fn request_permission() {
        // SAFETY: the constant is an immutable string that lives as long as the process.
        let prompt = unsafe { kAXTrustedCheckOptionPrompt };
        let options = CFDictionary::from_slices(&[prompt], &[CFBoolean::new(true)]);
        // SAFETY: `options` maps a CFString to a CFBoolean, as documented for this key.
        unsafe { AXIsProcessTrustedWithOptions(Some(options.as_opaque())) };
    }

    /// Stops every later query from waiting long for a frozen application.
    pub(crate) fn limit_waits() {
        // Set on this element, the limit applies to the whole process.
        // SAFETY: the element is valid. A failure only leaves the default timeout in place.
        let _ = unsafe { system_wide().set_messaging_timeout(TIMEOUT_SECONDS) };
    }

    /// Lets a reference to an element cross threads.
    struct Handle(CFRetained<AXUIElement>);

    // SAFETY: an accessibility element is an immutable Core Foundation object that names a
    // process and something in it. Its reference count is atomic.
    unsafe impl Send for Handle {}

    /// What a question about the screen or the focus leads to.
    enum Found {
        /// One of Dex's own windows, with its edges if it has any.
        Own(Option<[i32; 4]>),
        Other(Handle),
    }

    /// Returns what a click at a point would hit, or `None` if that is unclear.
    pub(crate) fn element_at(x: i32, y: i32) -> Option<Target> {
        // No window of Dex can open between the two steps, because that needs this thread.
        let found = run_on_main(|main| {
            own_window_at(x, y, main)
                .map(|edges| Found::Own(Some(edges)))
                .or_else(|| hit_test(x, y).map(|element| Found::Other(Handle(element))))
        });
        match found? {
            Found::Own(edges) => Some(own_target(edges, false)),
            Found::Other(Handle(element)) => describe(&element).ok(),
        }
    }

    fn hit_test(x: i32, y: i32) -> Option<CFRetained<AXUIElement>> {
        let mut found: *const AXUIElement = ptr::null();
        #[expect(clippy::cast_precision_loss, reason = "screen coordinates are small")]
        // SAFETY: `found` is a valid place for one pointer and outlives the call.
        let status = unsafe {
            system_wide().copy_element_at_position(x as f32, y as f32, NonNull::from(&mut found))
        };
        if status != AXError::Success {
            return None;
        }
        let found = NonNull::new(found.cast_mut())?;
        // SAFETY: on success the API returns a reference that the caller owns.
        Some(unsafe { CFRetained::from_raw(found) })
    }

    /// What receives key presses. Two are equal if they are the same element, or the same
    /// window of Dex.
    #[derive(Debug, PartialEq)]
    pub(crate) enum Focus {
        Own(Option<[i32; 4]>),
        Other(CFRetained<AXUIElement>),
    }

    impl Focus {
        fn target(&self) -> Option<Target> {
            match self {
                // Dex does not know the field, only whether it is one for passwords.
                Self::Own(edges) => Some(own_target(*edges, IsSecureEventInputEnabled() != 0)),
                Self::Other(element) => describe(element).ok(),
            }
        }
    }

    pub(crate) fn focus() -> Option<Focus> {
        let found = run_on_main(|main| {
            let app = NSApplication::sharedApplication(main);
            let window = app.keyWindow();
            if app.isActive() || window.is_some() {
                return Some(Found::Own(
                    window.and_then(|window| screen_edges(window.frame(), main)),
                ));
            }
            let element = query(&system_wide(), "AXFocusedUIElement").ok().flatten()?;
            Some(Found::Other(Handle(element)))
        });
        Some(match found? {
            Found::Own(edges) => Focus::Own(edges),
            Found::Other(Handle(element)) => Focus::Other(element),
        })
    }

    /// Returns whether the user types into a window of Dex right now.
    pub(crate) fn is_own_focus() -> bool {
        matches!(focus(), Some(Focus::Own(_)))
    }

    #[link(name = "Carbon", kind = "framework")]
    unsafe extern "C" {
        /// Returns whether some password field keeps other applications from reading keys.
        safe fn IsSecureEventInputEnabled() -> u8;
    }

    /// Returns what key presses would go to, or `None` if that is unclear.
    pub(crate) fn focused() -> Option<Target> {
        let target = focus().and_then(|focus| focus.target());
        if target.is_none() && IsSecureEventInputEnabled() != 0 {
            // Nothing says what has the focus, but it is most likely a password field.
            return Some(Target { secure: true, ..Target::default() });
        }
        target.or_else(terminal_in_front)
    }

    /// Returns the terminal in front, if there is one. Some draw everything themselves and tell
    /// nobody what has the focus.
    fn terminal_in_front() -> Option<Target> {
        let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
        let owner = Owner::of(&app.bundleIdentifier()?.to_string());
        let process = app.processIdentifier();
        (owner == Owner::Terminal).then(|| Target {
            names: app.localizedName().map(|name| name.to_string()).into_iter().collect(),
            owner,
            place: Place { process, ..Place::default() },
            ..Target::default()
        })
    }

    /// Describes one of Dex's own windows, without a look inside.
    fn own_target(edges: Option<[i32; 4]>, secure: bool) -> Target {
        Target {
            names: vec!["Dex's own window".to_owned()],
            editable: false,
            secure,
            owner: Owner::Dex,
            place: Place { process: own_process(), role: "AXWindow".to_owned(), edges },
        }
    }

    /// Returns the edges of the window of Dex that a click at a point would reach, if any.
    fn own_window_at(x: i32, y: i32, main: MainThreadMarker) -> Option<[i32; 4]> {
        let screen = NSScreen::screens(main).firstObject()?;
        // AppKit measures from the bottom.
        let point = NSPoint::new(f64::from(x), screen.frame().size.height - f64::from(y));
        // The overlay lets clicks through, so this skips it.
        let window = NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(point, 0, main);
        let window = NSApplication::sharedApplication(main).windowWithWindowNumber(window)?;
        screen_edges(window.frame(), main)
    }

    /// Converts a frame from `AppKit`, which measures from the bottom of the main display.
    fn screen_edges(frame: NSRect, main: MainThreadMarker) -> Option<[i32; 4]> {
        let height = NSScreen::screens(main).firstObject()?.frame().size.height;
        let (left, bottom) = (frame.origin.x, height - frame.origin.y);
        let (right, top) = (left + frame.size.width, bottom - frame.size.height);
        Some(rounded([left, top, right, bottom]))
    }

    fn rounded(edges: [f64; 4]) -> [i32; 4] {
        #[expect(clippy::cast_possible_truncation, reason = "a cast of a float saturates")]
        edges.map(|edge| edge.round() as i32)
    }

    pub(crate) fn own_process() -> i32 {
        std::process::id().cast_signed()
    }

    /// Returns whether an application shows a window.
    pub(crate) fn has_window(process: i32) -> bool {
        // SAFETY: any process id is valid; for a dead process every query fails.
        let app = unsafe { AXUIElement::new_application(process) };
        attribute::<AXUIElement>(&app, "AXFocusedWindow").is_some()
    }

    /// Returns the edges of the window that the user works in.
    pub(crate) fn front_window() -> Option<[i32; 4]> {
        let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
        // SAFETY: any process id is valid; for a dead process every query fails.
        let app = unsafe { AXUIElement::new_application(app.processIdentifier()) };
        edges(&*attribute::<AXUIElement>(&app, "AXFocusedWindow")?)
    }

    pub(crate) fn context(display: Display) -> DesktopContext {
        let Some(app) = NSWorkspace::sharedWorkspace().frontmostApplication() else {
            return DesktopContext::default();
        };
        // SAFETY: any process id is valid; for a dead process every query fails.
        let element = unsafe { AXUIElement::new_application(app.processIdentifier()) };
        ask_for_web_pages(&element);
        let window: Option<CFRetained<AXUIElement>> = attribute(&element, "AXFocusedWindow");
        DesktopContext {
            running: running(app.processIdentifier()),
            browser: None,
            is_playing: false,
            display: Some(display.id),
            app: app.localizedName().map(|name| name.to_string()),
            window: window.as_deref().and_then(|window| text(window, "AXTitle")),
            controls: window.map_or_default(|window| controls(window, display)),
        }
    }

    /// Returns the names of the other applications in the Dock that are open. What runs in the
    /// background is nothing the user could mean.
    fn running(front: i32) -> Vec<String> {
        let apps = NSWorkspace::sharedWorkspace().runningApplications();
        let others = apps.iter().filter(|app| {
            app.activationPolicy() == NSApplicationActivationPolicy::Regular
                && ![front, own_process()].contains(&app.processIdentifier())
        });
        others.filter_map(|app| Some(app.localizedName()?.to_string())).collect()
    }

    /// Browsers and applications made with web technology say what is on a page only once
    /// someone wants to know. Others ignore this.
    pub(crate) fn ask_for_web_pages(app: &AXUIElement) {
        static LAST: AtomicI32 = AtomicI32::new(0);
        let process = process(app);
        if process == own_process() || LAST.load(Ordering::Relaxed) == process {
            return;
        }
        // Chromium and Firefox notice the question.
        let role = query_text(app, "AXRole");
        if is_editor(process) {
            LAST.store(process, Ordering::Relaxed);
            return;
        }
        // Electron documents this switch for tools like Dex.
        let switch = CFString::from_static_str("AXManualAccessibility");
        // SAFETY: both arguments are valid objects, and the value is a boolean as documented.
        let status = unsafe { app.set_attribute_value(&switch, CFBoolean::new(true)) };
        if role.is_ok() && is_answer(status) {
            LAST.store(process, Ordering::Relaxed);
        }
    }

    /// Returns whether a process is one of the editors that take the switch for a screen reader.
    /// They then look different until they are started again, and say so in a message that stays.
    fn is_editor(process: i32) -> bool {
        const EDITORS: [&str; 5] = [
            "com.microsoft.VSCode",
            "com.vscodium",
            "com.todesktop.230313mzl4w4u92", // Cursor
            "com.exafunction.windsurf",
            "com.trae.app",
        ];
        let app = NSRunningApplication::runningApplicationWithProcessIdentifier(process);
        let identifier = app.and_then(|app| app.bundleIdentifier());
        identifier.is_some_and(|identifier| {
            let identifier = identifier.to_string();
            EDITORS.iter().any(|editor| identifier.starts_with(editor))
        })
    }

    /// Returns whether an application has heard a request, even if it means nothing to it. One
    /// that is still starting has not, and has to be asked again.
    fn is_answer(status: AXError) -> bool {
        !matches!(status, AXError::CannotComplete | AXError::InvalidUIElement)
    }

    /// What a walk through a window asks each element, in one go: every question takes a trip
    /// to the other application.
    const QUESTIONS: [&str; 9] = [
        "AXRole",
        "AXChildren",
        "AXPosition",
        "AXSize",
        "AXEnabled",
        "AXTitle",
        "AXDescription",
        "AXPlaceholderValue",
        "AXHelp",
    ];

    /// Collects visible, interactive elements breadth-first.
    fn controls(window: CFRetained<AXUIElement>, display: Display) -> Vec<Control> {
        let questions = QUESTIONS.map(CFString::from_static_str);
        let questions = CFArray::from_retained_objects(&questions);
        let mut queue = VecDeque::from([(window, false)]);
        // In a web page, and around it.
        let mut found = [Vec::new(), Vec::new()];
        let start = Instant::now();
        for _ in 0..MAX_VISITED {
            if start.elapsed() > MAX_WALK || found[0].len() >= MAX_CONTROLS {
                break;
            }
            let Some((element, mut is_page)) = queue.pop_front() else { break };
            let Some(answers) = answers(&element, questions.as_opaque()) else { continue };
            let text = |index: usize| {
                let answer: CFRetained<CFString> = answers.get(index)?.downcast().ok()?;
                Some(answer.to_string().trim().to_owned()).filter(|text| !text.is_empty())
            };
            let role = text(0).unwrap_or_default();
            is_page |= role == "AXWebArea";
            let area = answers.get(2).zip(answers.get(3)).and_then(|(position, size)| {
                Some((
                    unpack::<CGPoint>(&*position.downcast().ok()?, AXValueType::CGPoint)?,
                    unpack::<CGSize>(&*size.downcast().ok()?, AXValueType::CGSize)?,
                ))
            });
            let is_off = answers
                .get(4)
                .and_then(|answer| answer.downcast::<CFBoolean>().ok())
                .is_some_and(|is_on| !is_on.as_bool());
            if INTERACTIVE_ROLES.contains(&role.as_str())
                && !is_off
                && let Some(center) = area.and_then(|area| center(area, display))
            {
                let name = (5..QUESTIONS.len()).find_map(text).unwrap_or_default();
                // A field is of use without a name, but an unknown button is not.
                if !name.is_empty() || EDITABLE_ROLES.contains(&role.as_str()) {
                    let label = name.chars().take(MAX_LABEL_CHARS).collect();
                    found[usize::from(!is_page)].push(Control { role, label, center });
                }
            }
            if let Some(children) =
                answers.get(1).and_then(|answer| answer.downcast::<CFArray>().ok())
            {
                // SAFETY: arrays that applications return through this API hold CF objects.
                let children = unsafe { children.cast_unchecked::<CFType>() };
                let children = children.iter().filter_map(|child| child.downcast().ok());
                queue.extend(children.map(|child| (child, is_page)));
            }
        }
        let [mut controls, mut around] = found;
        around.truncate(MAX_AROUND.max(MAX_CONTROLS - controls.len()));
        controls.truncate(MAX_CONTROLS - around.len());
        controls.extend(around);
        controls
    }

    /// Returns one answer for each question, or something of another type where there is none.
    pub(crate) fn answers(
        element: &AXUIElement,
        questions: &CFArray,
    ) -> Option<CFRetained<CFArray<CFType>>> {
        if process(element) == own_process() {
            return None; // see the top of this file
        }
        let mut values: *const CFArray = ptr::null();
        // SAFETY: `questions` holds strings, and `values` is a valid place for one pointer that
        // outlives the call.
        let status = unsafe {
            element.copy_multiple_attribute_values(
                questions,
                AXCopyMultipleAttributeOptions::empty(),
                NonNull::from(&mut values),
            )
        };
        if status != AXError::Success {
            return None;
        }
        let values = NonNull::new(values.cast_mut())?;
        // SAFETY: on success the API returns a reference that the caller owns, to an array of CF
        // objects.
        Some(unsafe { CFRetained::cast_unchecked(CFRetained::from_raw(values)) })
    }

    /// Fails if the application does not answer, because then a password field could look
    /// like any other.
    fn describe(element: &AXUIElement) -> Result<Target, AXError> {
        let process = process(element);
        if process == own_process() {
            return Ok(own_target(None, false));
        }
        let role = query_text(element, "AXRole")?.unwrap_or_default();
        let mut names = names(element, &role)?;
        // The word or icon under the pointer belongs to the button around it.
        let mut ancestor = parent(element);
        let mut is_inside = !INTERACTIVE_ROLES.contains(&role.as_str());
        for _ in 0..MAX_ANCESTORS {
            let Some(element) = ancestor.filter(|_| is_inside) else { break };
            let role = query_text(&element, "AXRole")?.unwrap_or_default();
            if INTERACTIVE_ROLES.contains(&role.as_str()) {
                names.extend(self::names(&element, &role)?);
                is_inside = false;
            }
            ancestor = parent(&element);
        }
        Ok(Target {
            owner: owner_of(process, &names),
            names,
            editable: EDITABLE_ROLES.contains(&role.as_str()),
            secure: query_text(element, "AXSubrole")?.as_deref() == Some("AXSecureTextField"),
            place: Place { process, role, edges: edges(element) },
        })
    }

    /// Returns whose element it is, as far as that matters.
    fn owner_of(process: i32, names: &[String]) -> Owner {
        // An editor has terminals in it, which go by this name.
        if names.iter().any(|name| name.starts_with("Terminal ")) {
            return Owner::Terminal;
        }
        let app = NSRunningApplication::runningApplicationWithProcessIdentifier(process);
        let identifier = app.and_then(|app| app.bundleIdentifier());
        identifier.map_or_default(|identifier| Owner::of(&identifier.to_string()))
    }

    fn process(element: &AXUIElement) -> i32 {
        let mut pid = 0;
        // SAFETY: `pid` is a valid place for one process id and outlives the call. After an
        // error it is still 0, which no application has.
        let _ = unsafe { element.pid(NonNull::from(&mut pid)) };
        pid
    }

    fn parent(element: &AXUIElement) -> Option<CFRetained<AXUIElement>> {
        attribute(element, "AXParent")
    }

    /// Returns every name an element goes by.
    fn names(element: &AXUIElement, role: &str) -> Result<Vec<String>, AXError> {
        if CONTAINER_ROLES.contains(&role) {
            return Ok(Vec::new());
        }
        let mut names = Vec::new();
        for name in ["AXTitle", "AXDescription", "AXValue", "AXPlaceholderValue", "AXHelp"] {
            // Elsewhere the value is what the user entered.
            if name == "AXValue" && role != "AXStaticText" {
                continue;
            }
            let name = query_text(element, name)?.unwrap_or_default().trim().to_owned();
            if !name.is_empty() && !names.contains(&name) {
                names.push(name);
            }
        }
        Ok(names)
    }

    fn frame(element: &AXUIElement) -> Option<(CGPoint, CGSize)> {
        let position = geometry(element, "AXPosition", AXValueType::CGPoint)?;
        Some((position, geometry(element, "AXSize", AXValueType::CGSize)?))
    }

    fn edges(element: &AXUIElement) -> Option<[i32; 4]> {
        let (position, size) = frame(element)?;
        let (right, bottom) = (position.x + size.width, position.y + size.height);
        Some(rounded([position.x, position.y, right, bottom]))
    }

    fn center((position, size): (CGPoint, CGSize), display: Display) -> Option<Point> {
        let (left, top) = (f64::from(display.x), f64::from(display.y));
        let x = (position.x + size.width / 2.0 - left) / f64::from(display.width);
        let y = (position.y + size.height / 2.0 - top) / f64::from(display.height);
        // Fails for elements scrolled out of view or on another display, as it should.
        Point::new(x, y).ok()
    }

    /// Reads a `CGPoint` or `CGSize` attribute. `kind` must describe `T`.
    fn geometry<T: Default>(element: &AXUIElement, name: &str, kind: AXValueType) -> Option<T> {
        unpack(&*attribute(element, name)?, kind)
    }

    /// Reads a `CGPoint` or `CGSize`. `kind` must describe `T`.
    pub(crate) fn unpack<T: Default>(value: &AXValue, kind: AXValueType) -> Option<T> {
        let mut out = T::default();
        // SAFETY: the API checks that the value is of type `kind` and writes only if so.
        // Every caller passes the kind that matches `T`, so the write fits into `out`.
        let copied = unsafe { value.value(kind, NonNull::from(&mut out).cast::<c_void>()) };
        copied.then_some(out)
    }

    pub(crate) fn text(element: &AXUIElement, name: &str) -> Option<String> {
        query_text(element, name).ok().flatten()
    }

    fn query_text(element: &AXUIElement, name: &str) -> Result<Option<String>, AXError> {
        Ok(query::<CFString>(element, name)?.map(|value| value.to_string()))
    }

    pub(crate) fn attribute<T: ConcreteType>(
        element: &AXUIElement,
        name: &str,
    ) -> Option<CFRetained<T>> {
        query(element, name).ok().flatten()
    }

    /// Reads an attribute. `None` means that the element has none of this type; an error that
    /// nobody knows. Always fails for Dex's own elements, see the top of this file.
    fn query<T: ConcreteType>(
        element: &AXUIElement,
        name: &str,
    ) -> Result<Option<CFRetained<T>>, AXError> {
        if process(element) == own_process() {
            return Err(AXError::CannotComplete);
        }
        let mut value: *const CFType = ptr::null();
        // SAFETY: `value` is a valid place for one pointer and outlives the call.
        let status = unsafe {
            element.copy_attribute_value(&CFString::from_str(name), NonNull::from(&mut value))
        };
        match status {
            AXError::Success => {}
            AXError::NoValue | AXError::AttributeUnsupported => return Ok(None),
            error => return Err(error),
        }
        let Some(value) = NonNull::new(value.cast_mut()) else { return Ok(None) };
        // SAFETY: on success the API returns a reference that the caller owns.
        Ok(unsafe { CFRetained::from_raw(value) }.downcast().ok())
    }

    fn system_wide() -> CFRetained<AXUIElement> {
        // SAFETY: takes no arguments and returns a new object.
        unsafe { AXUIElement::new_system_wide() }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        /// The process of this test stands in for Dex.
        fn own_element() -> CFRetained<AXUIElement> {
            // SAFETY: any process id is valid.
            unsafe { AXUIElement::new_application(own_process()) }
        }

        #[test]
        fn dex_never_asks_about_its_own_windows() {
            let role = query::<CFString>(&own_element(), "AXRole");
            assert_eq!(role.err(), Some(AXError::CannotComplete), "the system was asked");
        }

        #[test]
        fn an_application_that_did_not_hear_is_asked_again() {
            assert!(is_answer(AXError::Success) && is_answer(AXError::AttributeUnsupported));
            assert!(!is_answer(AXError::CannotComplete), "it is still starting");
        }

        #[test]
        fn what_belongs_to_dex_is_recognised() {
            let target = describe(&own_element()).unwrap();
            assert_eq!(target.owner, Owner::Dex, "{target:?}");
        }
    }
}

/// Without an accessibility backend the safety gate treats every target as unknown and
/// asks the user before each click.
#[cfg(not(target_os = "macos"))]
mod fallback {
    use dex_core::event::DesktopContext;
    use dex_core::geometry::Display;
    use dex_core::safety::Target;

    /// Returns whether Dex may control the computer. Other systems have no such permission.
    #[must_use]
    pub fn has_permission() -> bool {
        true
    }

    /// Does nothing on this system.
    pub fn request_permission() {}

    pub(crate) fn limit_waits() {}

    pub(crate) fn element_at(_x: i32, _y: i32) -> Option<Target> {
        None
    }

    #[derive(Debug, PartialEq)]
    pub(crate) struct Focus;

    impl Focus {
        pub(crate) fn target(&self) -> Option<Target> {
            None
        }
    }

    pub(crate) fn focus() -> Option<Focus> {
        None
    }

    pub(crate) fn focused() -> Option<Target> {
        focus()?.target()
    }

    pub(crate) fn is_own_focus() -> bool {
        false
    }

    pub(crate) fn front_window() -> Option<[i32; 4]> {
        None
    }

    pub(crate) fn context(_display: Display) -> DesktopContext {
        DesktopContext::default()
    }
}
