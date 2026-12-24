//! Reads the UI through the operating system's accessibility API.

#[cfg(target_os = "macos")]
pub(crate) use macos::{context, element_at, focus, focused, limit_waits};
#[cfg(target_os = "macos")]
pub use macos::{has_permission, request_permission};

#[cfg(not(target_os = "macos"))]
pub(crate) use fallback::{context, element_at, focus, focused, limit_waits};
#[cfg(not(target_os = "macos"))]
pub use fallback::{has_permission, request_permission};

#[cfg(target_os = "macos")]
#[expect(unsafe_code, reason = "the accessibility API is a C interface")]
mod macos {
    use std::collections::VecDeque;
    use std::ffi::c_void;
    use std::ptr::{self, NonNull};
    use std::time::{Duration, Instant};

    use dex_core::event::{Control, DesktopContext};
    use dex_core::geometry::Point;
    use dex_core::safety::{Place, Target};
    use dispatch2::run_on_main;
    use objc2_app_kit::{NSApplication, NSScreen, NSWindow, NSWorkspace};
    use objc2_application_services::{
        AXError, AXIsProcessTrusted, AXIsProcessTrustedWithOptions, AXUIElement, AXValue,
        AXValueType, kAXTrustedCheckOptionPrompt,
    };
    use objc2_core_foundation::{
        CFArray, CFBoolean, CFDictionary, CFRetained, CFString, CFType, CGPoint, CGSize,
        ConcreteType,
    };
    use objc2_foundation::NSPoint;

    /// A frozen application must not freeze Dex.
    const TIMEOUT_SECONDS: f32 = 0.25;
    /// Elements visited while looking for controls. Large web pages have many thousands.
    const MAX_VISITED: usize = 600;
    /// Longest time spent on that. Clicks and key presses wait behind it.
    const MAX_WALK: Duration = Duration::from_millis(700);
    /// Controls reported to the model.
    const MAX_CONTROLS: usize = 60;
    /// Longest name reported. Some applications expose whole documents as a label.
    const MAX_LABEL_CHARS: usize = 80;

    /// Roles that contain other things. Their name says nothing about what a click would do.
    const CONTAINER_ROLES: &[&str] =
        &["AXApplication", "AXScrollArea", "AXSplitGroup", "AXUnknown", "AXWebArea", "AXWindow"];
    /// Roles that take text.
    const EDITABLE_ROLES: &[&str] = &["AXComboBox", "AXTextArea", "AXTextField"];
    /// How far up to look for the button around an icon or a word.
    const MAX_ANCESTORS: usize = 4;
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

    /// Returns what a click at a point would hit, or `None` if that is unclear.
    pub(crate) fn element_at(x: i32, y: i32) -> Option<Target> {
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
        let element = unsafe { CFRetained::from_raw(found) };
        describe(&element, is_own_window_at(x, y)).ok()
    }

    /// The element that receives key presses. Two are equal if they are the same element.
    #[derive(Debug, PartialEq)]
    pub(crate) struct Focus(CFRetained<AXUIElement>);

    impl Focus {
        pub(crate) fn target(&self) -> Option<Target> {
            describe(&self.0, has_own_focus()).ok()
        }
    }

    pub(crate) fn focus() -> Option<Focus> {
        query(&system_wide(), "AXFocusedUIElement").ok().flatten().map(Focus)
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
        target
    }

    /// Returns whether a click at a point would reach one of Dex's own windows. Web content
    /// lives in another process, so the element's owner alone does not tell.
    fn is_own_window_at(x: i32, y: i32) -> bool {
        run_on_main(|main| {
            let Some(screen) = NSScreen::screens(main).firstObject() else { return false };
            // AppKit measures from the bottom.
            let point = NSPoint::new(f64::from(x), screen.frame().size.height - f64::from(y));
            // The overlay lets clicks through, so this skips it.
            let window = NSWindow::windowNumberAtPoint_belowWindowWithWindowNumber(point, 0, main);
            NSApplication::sharedApplication(main).windowWithWindowNumber(window).is_some()
        })
    }

    fn has_own_focus() -> bool {
        run_on_main(|main| {
            let app = NSApplication::sharedApplication(main);
            app.isActive() || app.keyWindow().is_some()
        })
    }

    pub(crate) fn context(display: (u32, u32)) -> DesktopContext {
        let Some(app) = NSWorkspace::sharedWorkspace().frontmostApplication() else {
            return DesktopContext::default();
        };
        // SAFETY: any process id is valid; for a dead process every query fails.
        let element = unsafe { AXUIElement::new_application(app.processIdentifier()) };
        let window: Option<CFRetained<AXUIElement>> = attribute(&element, "AXFocusedWindow");
        DesktopContext {
            app: app.localizedName().map(|name| name.to_string()),
            window: window.as_deref().and_then(|window| text(window, "AXTitle")),
            controls: window.map_or_default(|window| controls(window, display)),
        }
    }

    /// Collects named, visible, interactive elements breadth-first.
    fn controls(window: CFRetained<AXUIElement>, display: (u32, u32)) -> Vec<Control> {
        let mut queue = VecDeque::from([window]);
        let mut found = Vec::new();
        let start = Instant::now();
        for _ in 0..MAX_VISITED {
            if start.elapsed() > MAX_WALK {
                break;
            }
            let Some(element) = queue.pop_front() else { break };
            if let Some(role) = text(&element, "AXRole")
                && INTERACTIVE_ROLES.contains(&role.as_str())
                && let Some(name) = names(&element, &role).unwrap_or_default().first()
                && let Some(center) = center(&element, display)
            {
                let label = name.chars().take(MAX_LABEL_CHARS).collect();
                found.push(Control { role, label, center });
                if found.len() == MAX_CONTROLS {
                    break;
                }
            }
            if let Some(children) = attribute::<CFArray>(&element, "AXChildren") {
                // SAFETY: arrays that applications return through this API hold CF objects.
                let children = unsafe { children.cast_unchecked::<CFType>() };
                queue.extend(children.iter().filter_map(|child| child.downcast().ok()));
            }
        }
        found
    }

    /// Fails if the application does not answer, because then a password field could look
    /// like any other.
    fn describe(element: &AXUIElement, own_window: bool) -> Result<Target, AXError> {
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
        let process = process(element);
        Ok(Target {
            names,
            editable: EDITABLE_ROLES.contains(&role.as_str()),
            secure: query_text(element, "AXSubrole")?.as_deref() == Some("AXSecureTextField"),
            own: own_window || u32::try_from(process) == Ok(std::process::id()),
            place: Place { process, role, edges: edges(element) },
        })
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
        #[expect(clippy::cast_possible_truncation, reason = "a cast of a float saturates")]
        Some([position.x, position.y, right, bottom].map(|edge| edge.round() as i32))
    }

    fn center(element: &AXUIElement, display: (u32, u32)) -> Option<Point> {
        let (position, size) = frame(element)?;
        let x = (position.x + size.width / 2.0) / f64::from(display.0);
        let y = (position.y + size.height / 2.0) / f64::from(display.1);
        // Fails for elements scrolled out of view or on another display, as it should.
        Point::new(x, y).ok()
    }

    /// Reads a `CGPoint` or `CGSize` attribute. `kind` must describe `T`.
    fn geometry<T: Default>(element: &AXUIElement, name: &str, kind: AXValueType) -> Option<T> {
        let value: CFRetained<AXValue> = attribute(element, name)?;
        let mut out = T::default();
        // SAFETY: the API checks that the value is of type `kind` and writes only if so.
        // Both callers pass the kind that matches `T`, so the write fits into `out`.
        let copied = unsafe { value.value(kind, NonNull::from(&mut out).cast::<c_void>()) };
        copied.then_some(out)
    }

    fn text(element: &AXUIElement, name: &str) -> Option<String> {
        query_text(element, name).ok().flatten()
    }

    fn query_text(element: &AXUIElement, name: &str) -> Result<Option<String>, AXError> {
        Ok(query::<CFString>(element, name)?.map(|value| value.to_string()))
    }

    fn attribute<T: ConcreteType>(element: &AXUIElement, name: &str) -> Option<CFRetained<T>> {
        query(element, name).ok().flatten()
    }

    /// Reads an attribute. `None` means that the element has none of this type; an error that
    /// nobody knows.
    fn query<T: ConcreteType>(
        element: &AXUIElement,
        name: &str,
    ) -> Result<Option<CFRetained<T>>, AXError> {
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
}

/// Without an accessibility backend the safety gate treats every target as unknown and
/// asks the user before each click.
#[cfg(not(target_os = "macos"))]
mod fallback {
    use dex_core::event::DesktopContext;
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

    pub(crate) fn context(_display: (u32, u32)) -> DesktopContext {
        DesktopContext::default()
    }
}
