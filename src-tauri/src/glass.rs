//! Real frosted glass: a system view behind the web page that blurs what other applications
//! show there. A web view cannot do that itself.

use serde::Deserialize;
use tauri::WebviewWindow;

/// Where the page wants glass, in points from the top left corner of its window.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub(crate) struct Pane {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
    radius: f64,
    opacity: f64,
}

/// Whether this system can blur what is behind a window.
pub(crate) const AVAILABLE: bool = cfg!(target_os = "macos");

/// Puts the glass behind the page, moves it, or takes it away. Only works on the main thread.
#[cfg(target_os = "macos")]
pub(crate) fn place(window: &WebviewWindow, pane: Option<Pane>) -> tauri::Result<()> {
    use objc2::{MainThreadMarker, MainThreadOnly as _};
    use objc2_app_kit::{
        NSAppearance, NSAppearanceCustomization as _, NSAppearanceNameVibrantDark, NSView,
        NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState,
        NSVisualEffectView, NSWindow, NSWindowOrderingMode,
    };
    use objc2_foundation::{NSPoint, NSRect, NSSize};

    let Some(marker) = MainThreadMarker::new() else { return Ok(()) };
    let pointer = window.ns_window()?;
    #[expect(unsafe_code, reason = "Tauri hands out the window as a raw pointer")]
    // SAFETY: `ns_window` returns the live NSWindow behind `window`, which outlives this
    // function, and `marker` proves that this is the main thread.
    let native = unsafe { &*pointer.cast::<NSWindow>() };
    let Some(content) = native.contentView() else { return Ok(()) };
    let existing = content
        .subviews()
        .iter()
        .find_map(|view: objc2::rc::Retained<NSView>| view.downcast::<NSVisualEffectView>().ok());

    let Some(pane) = pane.filter(|pane| pane.width >= 1.0 && pane.height >= 1.0) else {
        if let Some(view) = existing {
            view.removeFromSuperview();
        }
        return Ok(());
    };
    let view = existing.unwrap_or_else(|| {
        let view =
            NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(marker), NSRect::default());
        view.setMaterial(NSVisualEffectMaterial::HUDWindow);
        view.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
        // The overlay is never the active window, and the glass should not turn grey for it.
        view.setState(NSVisualEffectState::Active);
        #[expect(unsafe_code, reason = "reading a constant that AppKit defines")]
        // SAFETY: AppKit sets this constant before any of its code runs, and never changes it.
        let dark = unsafe { NSAppearanceNameVibrantDark };
        // Text on the glass is white, whatever the system's theme.
        view.setAppearance(NSAppearance::appearanceNamed(dark).as_deref());
        content.addSubview_positioned_relativeTo(&view, NSWindowOrderingMode::Below, None);
        view
    });
    let radius = pane.radius.clamp(0.0, pane.width.min(pane.height) / 2.0).round();
    #[expect(clippy::float_cmp, reason = "both are the same whole number, or they differ")]
    let same_corners = view.maskImage().is_some_and(|mask| mask.capInsets().left == radius);
    if !same_corners {
        view.setMaskImage(Some(&rounded(radius)));
    }
    // AppKit measures from the bottom unless a view is flipped.
    let y = if content.isFlipped() {
        pane.y
    } else {
        content.bounds().size.height - pane.y - pane.height
    };
    view.setFrame(NSRect::new(NSPoint::new(pane.x, y), NSSize::new(pane.width, pane.height)));
    view.setAlphaValue(pane.opacity.clamp(0.0, 1.0));
    Ok(())
}

/// Returns a mask with round corners that stretches to any size.
#[cfg(target_os = "macos")]
fn rounded(radius: f64) -> objc2::rc::Retained<objc2_app_kit::NSImage> {
    use objc2::runtime::Bool;
    use objc2_app_kit::{NSBezierPath, NSColor, NSImage, NSImageResizingMode};
    use objc2_foundation::{NSEdgeInsets, NSRect, NSSize};

    let side = radius * 2.0 + 1.0;
    let draw = block2::RcBlock::new(move |area: NSRect| {
        NSColor::blackColor().set();
        NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(area, radius, radius).fill();
        Bool::YES
    });
    let mask = NSImage::imageWithSize_flipped_drawingHandler(NSSize::new(side, side), false, &draw);
    mask.setCapInsets(NSEdgeInsets { top: radius, left: radius, bottom: radius, right: radius });
    mask.setResizingMode(NSImageResizingMode::Stretch);
    mask
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn place(_window: &WebviewWindow, _pane: Option<Pane>) -> tauri::Result<()> {
    Ok(())
}
