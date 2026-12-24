//! Reads the UI through the operating system's accessibility API.

#[cfg(target_os = "macos")]
pub(crate) use macos::{context, element_at, focused_element};
#[cfg(target_os = "macos")]
pub use macos::{has_permission, request_permission};

#[cfg(not(target_os = "macos"))]
pub(crate) use fallback::{context, element_at, focused_element};
#[cfg(not(target_os = "macos"))]
pub use fallback::{has_permission, request_permission};

#[cfg(target_os = "macos")]
#[expect(unsafe_code, reason = "the accessibility API is a C interface")]
mod macos {
    use std::collections::VecDeque;
    use std::ffi::c_void;
    use std::ptr::{self, NonNull};

    use dex_core::event::{Control, DesktopContext};
    use dex_core::geometry::Point;
    use dex_core::safety::Target;
    use objc2_app_kit::NSWorkspace;
    use objc2_application_services::{
        AXError, AXIsProcessTrusted, AXIsProcessTrustedWithOptions, AXUIElement, AXValue,
        AXValueType, kAXTrustedCheckOptionPrompt,
    };
    use objc2_core_foundation::{
        CFArray, CFBoolean, CFDictionary, CFRetained, CFString, CFType, CGPoint, CGSize,
        ConcreteType,
    };

    /// A frozen application must not freeze Dex.
    const TIMEOUT_SECONDS: f32 = 0.25;
    /// Elements visited while looking for controls. Large web pages have many thousands.
    const MAX_VISITED: usize = 600;
    /// Controls reported to the model.
    const MAX_CONTROLS: usize = 60;
    /// Longest name reported. Some applications expose whole documents as a label.
    const MAX_LABEL_CHARS: usize = 80;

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

    pub(crate) fn element_at(x: i32, y: i32) -> Option<Target> {
        let system = system_wide();
        let mut found: *const AXUIElement = ptr::null();
        #[expect(clippy::cast_precision_loss, reason = "screen coordinates are small")]
        // SAFETY: `found` is a valid place for one pointer and outlives the call.
        let status = unsafe {
            system.copy_element_at_position(x as f32, y as f32, NonNull::from(&mut found))
        };
        if status != AXError::Success {
            return None;
        }
        let found = NonNull::new(found.cast_mut())?;
        // SAFETY: on success the API returns a reference that the caller owns.
        let element = unsafe { CFRetained::from_raw(found) };
        Some(describe(&element))
    }

    pub(crate) fn focused_element() -> Option<Target> {
        let element: CFRetained<AXUIElement> = attribute(&system_wide(), "AXFocusedUIElement")?;
        Some(describe(&element))
    }

    pub(crate) fn context(display: (u32, u32)) -> DesktopContext {
        let Some(app) = NSWorkspace::sharedWorkspace().frontmostApplication() else {
            return DesktopContext::default();
        };
        // SAFETY: any process id is valid; for a dead process every query fails.
        let element = unsafe { AXUIElement::new_application(app.processIdentifier()) };
        limit_wait(&element);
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
        for _ in 0..MAX_VISITED {
            let Some(element) = queue.pop_front() else { break };
            if let Some(role) = text(&element, "AXRole")
                && INTERACTIVE_ROLES.contains(&role.as_str())
                && let Some(label) = label(&element)
                && let Some(center) = center(&element, display)
            {
                found.push(Control { role, label, center });
                if found.len() == MAX_CONTROLS {
                    break;
                }
            }
            if let Some(children) = attribute::<CFArray>(&element, "AXChildren") {
                // SAFETY: the API documents this attribute as an array of UI elements.
                let children = unsafe { children.cast_unchecked::<AXUIElement>() };
                queue.extend(children.iter());
            }
        }
        found
    }

    fn describe(element: &AXUIElement) -> Target {
        Target {
            label: label(element),
            secure: text(element, "AXSubrole").as_deref() == Some("AXSecureTextField"),
            own: is_own(element),
        }
    }

    fn is_own(element: &AXUIElement) -> bool {
        let mut pid = 0;
        // SAFETY: `pid` is a valid place for one process id and outlives the call.
        let status = unsafe { element.pid(NonNull::from(&mut pid)) };
        status == AXError::Success && u32::try_from(pid) == Ok(std::process::id())
    }

    /// Returns the first non-empty name an element goes by.
    fn label(element: &AXUIElement) -> Option<String> {
        ["AXTitle", "AXDescription", "AXPlaceholderValue", "AXHelp"]
            .into_iter()
            .filter_map(|name| text(element, name))
            .map(|name| name.trim().chars().take(MAX_LABEL_CHARS).collect::<String>())
            .find(|name| !name.is_empty())
    }

    fn center(element: &AXUIElement, display: (u32, u32)) -> Option<Point> {
        let position: CGPoint = geometry(element, "AXPosition", AXValueType::CGPoint)?;
        let size: CGSize = geometry(element, "AXSize", AXValueType::CGSize)?;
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
        attribute::<CFString>(element, name).map(|value| value.to_string())
    }

    fn attribute<T: ConcreteType>(element: &AXUIElement, name: &str) -> Option<CFRetained<T>> {
        let mut value: *const CFType = ptr::null();
        // SAFETY: `value` is a valid place for one pointer and outlives the call.
        let status = unsafe {
            element.copy_attribute_value(&CFString::from_str(name), NonNull::from(&mut value))
        };
        if status != AXError::Success {
            return None;
        }
        let value = NonNull::new(value.cast_mut())?;
        // SAFETY: on success the API returns a reference that the caller owns.
        unsafe { CFRetained::from_raw(value) }.downcast().ok()
    }

    fn system_wide() -> CFRetained<AXUIElement> {
        // SAFETY: takes no arguments and returns a new object.
        let element = unsafe { AXUIElement::new_system_wide() };
        limit_wait(&element);
        element
    }

    fn limit_wait(element: &AXUIElement) {
        // SAFETY: the element is valid. A failure only leaves the default timeout in place.
        let _ = unsafe { element.set_messaging_timeout(TIMEOUT_SECONDS) };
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

    pub(crate) fn element_at(_x: i32, _y: i32) -> Option<Target> {
        None
    }

    pub(crate) fn focused_element() -> Option<Target> {
        None
    }

    pub(crate) fn context(_display: (u32, u32)) -> DesktopContext {
        DesktopContext::default()
    }
}
