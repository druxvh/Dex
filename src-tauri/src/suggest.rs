//! Suggests applications to whoever types into the composer, with their icons.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use dex_runtime::apps::AppSearch;
use serde::Serialize;

/// More of them would push the rest of the list out of sight.
const MOST: usize = 4;
/// Nobody types more of a name.
const LONGEST: usize = 60;
/// Width and height of an icon in pixels, enough for the sharpest screens.
#[cfg(target_os = "macos")]
const ICON: u16 = 64;

/// An application as the composer shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Suggestion {
    name: String,
    /// The icon as a `data:` address.
    icon: Option<String>,
}

/// Finds applications and keeps their icons, because drawing them takes longer than finding them.
#[derive(Debug, Default)]
pub(crate) struct Suggestions {
    search: AppSearch,
    icons: HashMap<PathBuf, Option<String>>,
}

impl Suggestions {
    /// Returns the applications whose names `text` begins. Reads folders and draws icons, so it
    /// may only be called where it can block.
    pub(crate) fn find(&mut self, text: &str) -> Vec<Suggestion> {
        if text.chars().count() > LONGEST {
            return Vec::new();
        }
        let found = self.search.find(text, MOST);
        found
            .into_iter()
            .map(|app| {
                let icon = self.icons.entry(app.path).or_insert_with_key(|path| icon(path));
                Suggestion { name: app.name, icon: icon.clone() }
            })
            .collect()
    }
}

/// Draws the icon that the Finder shows for a file.
#[cfg(target_os = "macos")]
fn icon(path: &Path) -> Option<String> {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;

    // Safari is only a link in the usual folder, and the icon of a link has an arrow on it.
    let path = path.canonicalize().ok()?;
    // This runs on a thread that nobody cleans up after.
    let png = objc2::rc::autoreleasepool(|_| draw(&path))?;
    Some(format!("data:image/png;base64,{}", STANDARD.encode(png)))
}

/// Returns a picture of the icon, as PNG.
#[cfg(target_os = "macos")]
fn draw(path: &Path) -> Option<Vec<u8>> {
    use objc2::AnyThread as _;
    use objc2_app_kit::{
        NSBitmapImageFileType, NSBitmapImageRep, NSDeviceRGBColorSpace, NSGraphicsContext,
        NSWorkspace,
    };
    use objc2_foundation::{NSDictionary, NSPoint, NSRect, NSSize, NSString};

    let image = NSWorkspace::sharedWorkspace().iconForFile(&NSString::from_str(path.to_str()?));
    let pixels = isize::try_from(ICON).ok()?;
    #[expect(unsafe_code, reason = "AppKit makes room for the picture itself if it gets no place")]
    // SAFETY: the pointer to the planes may be null, and the other numbers describe a picture with
    // four channels of eight bits each. The name of the colour space is a constant of AppKit.
    let picture = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            pixels,
            pixels,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            0,
            0,
        )
    }?;
    // Each thread has a context of its own, so this disturbs nobody who draws elsewhere.
    let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&picture)?;
    NSGraphicsContext::saveGraphicsState_class();
    NSGraphicsContext::setCurrentContext(Some(&context));
    let size = NSSize::new(f64::from(ICON), f64::from(ICON));
    image.drawInRect(NSRect::new(NSPoint::new(0.0, 0.0), size));
    NSGraphicsContext::restoreGraphicsState_class();
    #[expect(unsafe_code, reason = "the types of the properties are not checked")]
    // SAFETY: there are no properties.
    let png = unsafe {
        picture.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
    }?;
    Some(png.to_vec())
}

#[cfg(not(target_os = "macos"))]
fn icon(_path: &Path) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn applications_come_with_their_icons() {
        let mut suggestions = Suggestions::default();
        let found = suggestions.find("finder");
        let finder = found.iter().find(|app| app.name == "Finder").expect("every Mac has it");
        let icon = finder.icon.as_ref().expect("and it has an icon");
        assert!(icon.starts_with("data:image/png;base64,iVBOR"), "{}", &icon[..40]);
        assert!(icon.len() > 1_000, "it is not empty");
        assert_eq!(suggestions.find("finder"), found, "the second time it is kept");
    }

    #[test]
    fn nothing_and_whole_letters_suggest_nothing() {
        let mut suggestions = Suggestions::default();
        for text in ["", "  ", &"a".repeat(LONGEST + 1)] {
            assert_eq!(suggestions.find(text), [], "{text}");
        }
    }
}
