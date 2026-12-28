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

/// Returns whether what plays comes from something that plays songs and videos, and not from a call or
/// a game. The key for play and pause reaches only those: with nothing else it would start the music.
///
/// Blocks for a few milliseconds.
#[must_use]
pub fn players_play() -> bool {
    #[cfg(target_os = "macos")]
    return macos::names_of_playing().iter().any(|name| is_player(name));
    #[cfg(not(target_os = "macos"))]
    false
}

/// Returns whether an identifier belongs to a browser or a player, or to a part of one.
#[cfg_attr(not(target_os = "macos"), expect(dead_code, reason = "nothing names them"))]
fn is_player(identifier: &str) -> bool {
    const PLAYERS: [&str; 26] = [
        "ai.perplexity.comet",
        "app.zen-browser",
        "com.amazon.music",
        "com.apple.music",
        "com.apple.podcasts",
        "com.apple.quicktimeplayer",
        "com.apple.safari",
        "com.apple.tv",
        "com.apple.webkit",
        "com.brave.browser",
        "com.colliderli.iina",
        "com.deezer",
        "com.google.chrome",
        "com.kagi.kagimacos",
        "com.microsoft.edgemac",
        "com.openai.atlas",
        "com.operasoftware",
        "com.soundcloud",
        "com.spotify",
        "com.tidal",
        "com.vivaldi",
        "company.thebrowser",
        "org.chromium",
        "org.mozilla",
        "org.videolan.vlc",
        "tv.plex",
    ];
    let identifier = identifier.to_lowercase();
    PLAYERS.iter().any(|player| identifier.starts_with(player))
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
        kAudioObjectPropertyScopeOutput, kAudioObjectSystemObject, kAudioProcessPropertyBundleID,
        kAudioProcessPropertyIsRunningOutput, kAudioProcessPropertyPID,
    };

    use objc2_core_foundation::{CFRetained, CFString};

    /// What the built-in output calls its socket.
    const HEADPHONES: u32 = u32::from_be_bytes(*b"hdpn");

    /// `None` if the system does not know the property.
    pub(super) fn others_play() -> Option<bool> {
        playing().map(|playing| !playing.is_empty())
    }

    /// Returns the identifiers of all applications that play something.
    pub(super) fn names_of_playing() -> Vec<String> {
        let playing = playing().unwrap_or_default().into_iter();
        playing.filter_map(name).collect()
    }

    /// Returns what other applications play with.
    fn playing() -> Option<Vec<AudioObjectID>> {
        let system = AudioObjectID::try_from(kAudioObjectSystemObject).ok()?;
        let mut processes = read_list(system, kAudioHardwarePropertyProcessObjectList)?;
        let own = std::process::id();
        processes.retain(|&process| {
            read(process, kAudioProcessPropertyIsRunningOutput) == Some(1)
                && read(process, kAudioProcessPropertyPID) != Some(own)
        });
        Some(processes)
    }

    #[expect(unsafe_code, reason = "CoreAudio has no safe interface")]
    fn name(process: AudioObjectID) -> Option<String> {
        let mut name: *const CFString = null();
        let mut size = u32::try_from(size_of_val(&name)).ok()?;
        // SAFETY: all pointers are to live values, and this property is one reference to a text.
        let status = unsafe {
            AudioObjectGetPropertyData(
                process,
                NonNull::from(&global(kAudioProcessPropertyBundleID)),
                0,
                null(),
                NonNull::from(&mut size),
                NonNull::from(&mut name).cast(),
            )
        };
        let name = NonNull::new(name.cast_mut()).filter(|_| status == 0)?;
        // SAFETY: on success the caller owns the reference.
        Some(unsafe { CFRetained::from_raw(name) }.to_string())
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
            // Whatever this computer is playing.
            let _ = (others_play(), names_of_playing(), is_on_headphones());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_is_no_player() {
        for player in ["com.brave.Browser.helper", "com.apple.WebKit.GPU", "com.spotify.client"] {
            assert!(is_player(player), "{player}");
        }
        for other in ["us.zoom.xos", "com.microsoft.teams2", "com.apple.FaceTime", ""] {
            assert!(!is_player(other), "{other}");
        }
    }
}
