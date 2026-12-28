//! Whether another application is playing something.
//!
//! A song sounds like someone talking, and right after "play some music" it would sound like the
//! next request.

/// Returns whether any other application is sending sound to the speakers right now.
///
/// Blocks for a few milliseconds. Returns `None` where the system does not tell, which is before
/// macOS 14.2 and on other systems.
#[must_use]
pub fn others_play() -> Option<bool> {
    #[cfg(target_os = "macos")]
    return macos::others_play();
    #[cfg(not(target_os = "macos"))]
    None
}

/// Returns whether the sound comes out of headphones with a cable, so that no microphone hears it.
/// Those without one look like any other wireless speaker.
#[must_use]
pub fn is_on_headphones() -> bool {
    #[cfg(target_os = "macos")]
    return macos::is_on_headphones();
    #[cfg(not(target_os = "macos"))]
    false
}

#[cfg(target_os = "macos")]
mod macos {
    use std::mem::size_of_val;
    use std::ptr::{NonNull, null};

    use objc2_core_audio::{
        AudioObjectGetPropertyData, AudioObjectGetPropertyDataSize, AudioObjectID,
        AudioObjectPropertyAddress, AudioObjectPropertySelector, kAudioDevicePropertyDataSource,
        kAudioHardwarePropertyDefaultOutputDevice, kAudioHardwarePropertyProcessObjectList,
        kAudioObjectPropertyElementMain, kAudioObjectPropertyScopeGlobal,
        kAudioObjectPropertyScopeOutput, kAudioObjectSystemObject,
        kAudioProcessPropertyIsRunningOutput, kAudioProcessPropertyPID,
    };

    /// What the built-in output calls its socket.
    const HEADPHONES: u32 = u32::from_be_bytes(*b"hdpn");

    /// `None` if the system does not know the property.
    pub(super) fn others_play() -> Option<bool> {
        let system = AudioObjectID::try_from(kAudioObjectSystemObject).ok()?;
        let processes = read_list(system, kAudioHardwarePropertyProcessObjectList)?;
        let own = std::process::id();
        Some(processes.into_iter().any(|process| {
            read(process, kAudioProcessPropertyIsRunningOutput) == Some(1)
                && read(process, kAudioProcessPropertyPID) != Some(own)
        }))
    }

    pub(super) fn is_on_headphones() -> bool {
        let source = || {
            let system = AudioObjectID::try_from(kAudioObjectSystemObject).ok()?;
            let speakers = read(system, kAudioHardwarePropertyDefaultOutputDevice)?;
            let address = AudioObjectPropertyAddress {
                mScope: kAudioObjectPropertyScopeOutput,
                ..global(kAudioDevicePropertyDataSource)
            };
            read_at(speakers, address)
        };
        source() == Some(HEADPHONES)
    }

    const fn global(selector: AudioObjectPropertySelector) -> AudioObjectPropertyAddress {
        AudioObjectPropertyAddress {
            mSelector: selector,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain,
        }
    }

    /// Reads a property that is one number of 32 bits.
    fn read(object: AudioObjectID, selector: AudioObjectPropertySelector) -> Option<u32> {
        read_at(object, global(selector))
    }

    fn read_at(object: AudioObjectID, address: AudioObjectPropertyAddress) -> Option<u32> {
        let mut value = [0];
        (fill(object, address, &mut value)? == 1).then_some(value[0])
    }

    fn read_list(
        object: AudioObjectID,
        selector: AudioObjectPropertySelector,
    ) -> Option<Vec<AudioObjectID>> {
        let mut size = 0_u32;
        #[expect(unsafe_code, reason = "CoreAudio has no safe interface")]
        // SAFETY: both pointers are to live values of the types that CoreAudio expects, and
        // without a qualifier its pointer may be null.
        let status = unsafe {
            AudioObjectGetPropertyDataSize(
                object,
                NonNull::from(&global(selector)),
                0,
                null(),
                NonNull::from(&mut size),
            )
        };
        if status != 0 {
            return None;
        }
        // More processes may turn up in between, so there is some room.
        let mut list = vec![0; size as usize / size_of::<AudioObjectID>() + 8];
        let count = fill(object, global(selector), &mut list)?;
        list.truncate(count);
        Some(list)
    }

    /// Reads a property into `values` and returns how many there are.
    fn fill(
        object: AudioObjectID,
        address: AudioObjectPropertyAddress,
        values: &mut [u32],
    ) -> Option<usize> {
        let mut size = u32::try_from(size_of_val(values)).ok()?;
        #[expect(unsafe_code, reason = "CoreAudio has no safe interface")]
        // SAFETY: `size` is the size of `values`, and CoreAudio writes at most that much. Any
        // bits are a valid `u32`. The other pointers are as in `read_list`.
        let status = unsafe {
            AudioObjectGetPropertyData(
                object,
                NonNull::from(&address),
                0,
                null(),
                NonNull::from(&mut size),
                NonNull::from(values).cast(),
            )
        };
        (status == 0).then_some(size as usize / size_of::<u32>())
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn an_unknown_property_is_no_answer() {
            let system = AudioObjectID::try_from(kAudioObjectSystemObject).unwrap();
            assert_eq!(read(system, 0), None);
            assert_eq!(read_list(system, 0), None);
            let _ = (others_play(), is_on_headphones()); // whatever this computer is playing
        }
    }
}
