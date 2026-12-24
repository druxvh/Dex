//! Finds the key that types a character.

#![expect(unsafe_code, reason = "keyboard layouts are only available through a C interface")]

use std::ffi::c_void;
use std::ptr::NonNull;

use dispatch2::run_on_main;
use objc2_core_foundation::{CFData, CFRetained, CFString, CFType};

/// `kUCKeyActionDisplay`: what a key shows, without the state of earlier dead keys.
const ACTION_DISPLAY: u16 = 3;
/// `kUCKeyTranslateNoDeadKeysMask`.
const NO_DEAD_KEYS: u32 = 1;
/// `shiftKey`, shifted down by 8 bits as `UCKeyTranslate` wants it.
const SHIFT: u32 = 0x02;
/// Virtual key codes that exist.
const CODES: std::ops::Range<u16> = 0..128;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    static kTISPropertyUnicodeKeyLayoutData: &'static CFString;

    fn TISCopyCurrentASCIICapableKeyboardLayoutInputSource() -> *mut CFType;
    fn TISGetInputSourceProperty(source: &CFType, key: &CFString) -> *const c_void;
    fn LMGetKbdType() -> u8;
    fn UCKeyTranslate(
        layout: *const u8,
        key: u16,
        action: u16,
        modifiers: u32,
        keyboard: u32,
        options: u32,
        dead_keys: &mut u32,
        capacity: usize,
        length: &mut usize,
        text: *mut u16,
    ) -> i32;
}

/// Returns the code of the key that types `character`, and whether that takes Shift.
///
/// Looks at the Latin layout that shortcuts use, which stays the same while the user writes
/// in Cyrillic or Japanese. Must not be called before the application runs its main loop.
pub(crate) fn find(character: char) -> Option<(u16, bool)> {
    let wanted = character.to_lowercase().to_string();
    // The system ends a process that asks for keyboard layouts on any other thread.
    run_on_main(|_| {
        // SAFETY: takes no arguments, and returns a reference that the caller owns.
        let source =
            NonNull::new(unsafe { TISCopyCurrentASCIICapableKeyboardLayoutInputSource() })?;
        // SAFETY: `source` is that reference.
        let source = unsafe { CFRetained::from_raw(source) };
        // SAFETY: the constant is an immutable string that lives as long as the process.
        let property = unsafe { kTISPropertyUnicodeKeyLayoutData };
        // SAFETY: both arguments are valid, and for this property the result is data that
        // belongs to `source`, which outlives this function's use of it.
        let layout =
            unsafe { TISGetInputSourceProperty(&source, property).cast::<CFData>().as_ref()? };
        [0, SHIFT].into_iter().find_map(|modifiers| {
            let code = CODES.into_iter().find(|code| types(layout, *code, modifiers) == wanted)?;
            Some((code, modifiers == SHIFT))
        })
    })
}

/// Returns the text that a key types, or nothing for a key without any.
fn types(layout: &CFData, code: u16, modifiers: u32) -> String {
    let mut text = [0_u16; 4];
    let mut length = 0;
    // SAFETY: `layout` holds a keyboard layout as the system returned it, and the function
    // writes at most `text.len()` units into `text`.
    let status = unsafe {
        UCKeyTranslate(
            layout.byte_ptr(),
            code,
            ACTION_DISPLAY,
            modifiers,
            u32::from(LMGetKbdType()),
            NO_DEAD_KEYS,
            &mut 0,
            text.len(),
            &mut length,
            text.as_mut_ptr(),
        )
    };
    let written = text.get(..length).filter(|_| status == 0).unwrap_or_default();
    String::from_utf16_lossy(written)
}
