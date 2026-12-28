//! Hears what the Mac plays.
//!
//! Two things need that. The echo canceller can only take a video out of what the microphone picks
//! up if it knows the video's sound. And if the user asks for it, Dex listens to that sound itself.
//!
//! macOS 14.2 and later hand it out, once the user has agreed. That is a permission of its own, next
//! to those for the microphone and the screen. Without it nothing fails, but all is silent.

use std::sync::mpsc::sync_channel;
use std::thread;

use cpal::FromSample;
use dex_core::media::{AudioChunk, MIC_SAMPLE_RATE};
use libwebrtc::native::audio_resampler::AudioResampler;

/// Samples per second. Not those of the microphone, because macOS holds back a fixed number of
/// samples at any rate.
pub const RATE: u32 = 48_000;

/// Whether Dex may hear what the Mac plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Nobody has asked the user yet.
    Unasked,
    /// The user has agreed.
    Allowed,
    /// The user has not agreed.
    Denied,
    /// This system does not share what it plays with anybody.
    Unsupported,
}

/// The Mac does not share what it plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LoopbackError {
    /// There was no way to do it before macOS 14.2.
    #[error("Dex can only hear what the Mac plays from macOS 14.2 on")]
    Unsupported,
    /// Core Audio refused.
    #[error("the Mac does not share what it plays ({0}: error {1})")]
    CoreAudio(&'static str, i32),
}

/// Records what other applications play, until it is dropped.
#[derive(Debug)]
pub struct Recording(#[expect(dead_code, reason = "it only has to stay open")] Loopback);

/// Starts to record what other applications play. `sink` gets a tenth of a second at a time, at
/// [`MIC_SAMPLE_RATE`], also while nothing plays.
///
/// See [`Loopback::open`] for when to call it.
///
/// # Errors
///
/// Fails before macOS 14.2 and when Core Audio refuses.
pub fn record(
    mut sink: impl FnMut(AudioChunk) + Send + 'static,
) -> Result<Recording, LoopbackError> {
    const BLOCK: usize = RATE as usize / 100;
    const PIECE: usize = MIC_SAMPLE_RATE as usize / 10;
    // The thread of the device may not wait for anything, so another one does the work.
    let (raw, blocks) = sync_channel::<Vec<f32>>(200);
    let worker = thread::Builder::new().name("dex-recording".into()).spawn(move || {
        let mut resampler = AudioResampler::default();
        let (mut pending, mut piece) = (Vec::new(), Vec::with_capacity(PIECE * 2));
        for samples in blocks {
            pending.extend(samples.into_iter().map(i16::from_sample_));
            let whole = pending.len() / BLOCK * BLOCK;
            for block in pending.as_chunks::<BLOCK>().0 {
                piece.extend_from_slice(resampler.remix_and_resample(
                    block,
                    RATE / 100,
                    1,
                    RATE,
                    1,
                    MIC_SAMPLE_RATE,
                ));
            }
            pending.drain(..whole);
            while piece.len() >= PIECE {
                let samples: Vec<i16> = piece.drain(..PIECE).collect();
                sink(AudioChunk { sample_rate: MIC_SAMPLE_RATE, samples: samples.into() });
            }
        }
    });
    worker.map_err(|_| LoopbackError::CoreAudio("thread", 0))?;
    let own = own_process();
    let loopback = Loopback::open(own.as_slice(), move |samples| {
        // Losing a moment is better than making the audio system wait.
        let _ = raw.try_send(samples.to_vec());
    })?;
    Ok(Recording(loopback))
}

#[cfg(target_os = "macos")]
pub use macos::{Loopback, access, own_process, request};
#[cfg(not(target_os = "macos"))]
pub use nowhere::{Loopback, access, own_process, request};

#[cfg(not(target_os = "macos"))]
mod nowhere {
    use super::{Access, LoopbackError};

    /// Hears what the computer plays. There is no such thing on this system.
    #[derive(Debug)]
    pub struct Loopback(std::convert::Infallible);

    impl Loopback {
        /// Always fails on this system.
        ///
        /// # Errors
        ///
        /// Returns [`LoopbackError::Unsupported`].
        pub fn open(
            _exclude: &[u32],
            _sink: impl FnMut(&[f32]) + Send + 'static,
        ) -> Result<Self, LoopbackError> {
            Err(LoopbackError::Unsupported)
        }
    }

    /// Returns [`Access::Unsupported`].
    #[must_use]
    pub const fn access() -> Access {
        Access::Unsupported
    }

    /// Returns [`Access::Unsupported`].
    #[must_use]
    pub const fn request() -> Access {
        Access::Unsupported
    }

    /// Returns `None`.
    #[must_use]
    pub const fn own_process() -> Option<u32> {
        None
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::{CStr, c_void};
    use std::ptr::{NonNull, null};
    use std::slice;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{OnceLock, mpsc};
    use std::time::Duration;

    use block2::{Block, RcBlock};
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, Bool};
    use objc2::{AnyThread, available};
    use objc2_core_audio::{
        AudioDeviceCreateIOProcID, AudioDeviceDestroyIOProcID, AudioDeviceIOProcID,
        AudioDeviceStart, AudioDeviceStop, AudioHardwareCreateAggregateDevice,
        AudioHardwareCreateProcessTap, AudioHardwareDestroyAggregateDevice,
        AudioHardwareDestroyProcessTap, AudioObjectGetPropertyData, AudioObjectID,
        AudioObjectPropertyAddress, AudioObjectPropertySelector, AudioObjectSetPropertyData,
        CATapDescription, kAudioAggregateDeviceIsPrivateKey, kAudioAggregateDeviceNameKey,
        kAudioAggregateDeviceTapAutoStartKey, kAudioAggregateDeviceTapListKey,
        kAudioAggregateDeviceUIDKey, kAudioDevicePropertyBufferFrameSize,
        kAudioDevicePropertyNominalSampleRate, kAudioHardwarePropertyTranslatePIDToProcessObject,
        kAudioObjectPropertyElementMain, kAudioObjectPropertyScopeGlobal, kAudioObjectSystemObject,
        kAudioObjectUnknown, kAudioSubTapDriftCompensationKey, kAudioSubTapUIDKey,
    };
    use objc2_core_audio_types::{AudioBufferList, AudioTimeStamp};
    use objc2_core_foundation::{CFDictionary, CFString};
    use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString, NSUUID};

    use super::{Access, LoopbackError, RATE};

    /// Samples per callback: 10 ms.
    const FRAMES: u32 = RATE / 100;
    /// Longest time to wait for the user's answer.
    const PATIENCE: Duration = Duration::from_secs(90);

    type Sink = Box<dyn FnMut(&[f32]) + Send>;

    /// What the callback works with.
    struct State {
        sink: Sink,
        mono: Vec<f32>,
    }

    /// Hears what the Mac plays, on every output device, until dropped.
    #[derive(Debug)]
    pub struct Loopback {
        tap: AudioObjectID,
        device: AudioObjectID,
        io_proc: AudioDeviceIOProcID,
        /// Ours, but Core Audio uses it as well.
        state: *mut State,
    }

    // SAFETY: Core Audio may be called from any thread, `State` is `Send`, and nobody but `drop`
    // touches it here.
    #[expect(unsafe_code, reason = "a raw pointer is never Send by itself")]
    unsafe impl Send for Loopback {}

    impl Loopback {
        /// Starts. `sink` gets mono samples at [`RATE`], also while nothing plays, on a realtime
        /// thread. `exclude` holds the processes to leave out, such as [`own_process`].
        ///
        /// Call it only if [`access`] allows it. Otherwise it blocks for as long as the system asks
        /// the user, or every sample is zero.
        ///
        /// # Errors
        ///
        /// Fails before macOS 14.2 and when Core Audio refuses.
        pub fn open(
            exclude: &[AudioObjectID],
            sink: impl FnMut(&[f32]) + Send + 'static,
        ) -> Result<Self, LoopbackError> {
            if !available!(macos = 14.2) {
                return Err(LoopbackError::Unsupported);
            }
            let state = State { sink: Box::new(sink), mono: Vec::with_capacity(4_096) };
            // From here on, `drop` cleans up whatever there is.
            let mut this = Self {
                tap: kAudioObjectUnknown,
                device: kAudioObjectUnknown,
                io_proc: None,
                state: Box::into_raw(Box::new(state)),
            };

            let exclude: Vec<_> = exclude.iter().map(|id| NSNumber::new_u32(*id)).collect();
            #[expect(unsafe_code, reason = "CoreAudio has no safe interface")]
            // SAFETY: the array holds process objects, as this initializer wants. `tap` is a live
            // value. The function exists because of the check above.
            let (tap_uid, status) = unsafe {
                let tap = CATapDescription::initMonoGlobalTapButExcludeProcesses(
                    CATapDescription::alloc(),
                    &NSArray::from_retained_slice(&exclude),
                );
                tap.setPrivate(true);
                let status = AudioHardwareCreateProcessTap(Some(&tap), &raw mut this.tap);
                (tap.UUID().UUIDString(), status)
            };
            check("tap", status)?;

            // A tap can only be read through a device. This one has nothing else in it.
            let tap = dictionary([
                (kAudioSubTapUIDKey, tap_uid.into()),
                (kAudioSubTapDriftCompensationKey, NSNumber::new_bool(true).into()),
            ]);
            let device = dictionary([
                (kAudioAggregateDeviceNameKey, NSString::from_str("Dex").into()),
                (kAudioAggregateDeviceUIDKey, NSUUID::new().UUIDString().into()),
                (kAudioAggregateDeviceIsPrivateKey, NSNumber::new_bool(true).into()),
                (kAudioAggregateDeviceTapListKey, NSArray::from_retained_slice(&[tap]).into()),
                // It must not wait for the first sound: an echo canceller needs the silence too.
                (kAudioAggregateDeviceTapAutoStartKey, NSNumber::new_bool(false).into()),
            ]);
            #[expect(unsafe_code, reason = "CoreAudio has no safe interface")]
            // SAFETY: an NSDictionary is a CFDictionary, and this one has the keys and types that
            // Core Audio documents. `device` is a live value.
            let status = unsafe {
                AudioHardwareCreateAggregateDevice(
                    &*Retained::as_ptr(&device).cast::<CFDictionary>(),
                    NonNull::from(&mut this.device),
                )
            };
            check("device", status)?;
            set(this.device, kAudioDevicePropertyNominalSampleRate, f64::from(RATE))?;
            set(this.device, kAudioDevicePropertyBufferFrameSize, FRAMES)?;

            #[expect(unsafe_code, reason = "CoreAudio has no safe interface")]
            // SAFETY: `drop` frees `state` only once Core Audio has let go of it.
            let status = unsafe {
                AudioDeviceCreateIOProcID(
                    this.device,
                    Some(io_proc),
                    this.state.cast(),
                    NonNull::from(&mut this.io_proc),
                )
            };
            check("callback", status)?;
            #[expect(unsafe_code, reason = "CoreAudio has no safe interface")]
            // SAFETY: both come from Core Audio.
            check("start", unsafe { AudioDeviceStart(this.device, this.io_proc) })?;
            Ok(this)
        }
    }

    impl Drop for Loopback {
        #[expect(unsafe_code, reason = "CoreAudio has no safe interface")]
        fn drop(&mut self) {
            // SAFETY: the objects are ours and go in the reverse order of their creation. A stop
            // that works waits for the callback, so afterwards nobody else has the pointer to the
            // state.
            unsafe {
                let is_released = self.io_proc.is_none()
                    || (AudioDeviceStop(self.device, self.io_proc) == 0)
                        & (AudioDeviceDestroyIOProcID(self.device, self.io_proc) == 0);
                if self.device != kAudioObjectUnknown {
                    AudioHardwareDestroyAggregateDevice(self.device);
                }
                if self.tap != kAudioObjectUnknown {
                    AudioHardwareDestroyProcessTap(self.tap);
                }
                if is_released {
                    drop(Box::from_raw(self.state)); // otherwise a leak is better than a crash
                }
            }
        }
    }

    /// Takes in 10 ms. Runs on a realtime thread, so it must not wait for anything.
    #[expect(unsafe_code, reason = "called by CoreAudio")]
    unsafe extern "C-unwind" fn io_proc(
        _device: AudioObjectID,
        _now: NonNull<AudioTimeStamp>,
        input: NonNull<AudioBufferList>,
        _input_time: NonNull<AudioTimeStamp>,
        _output: NonNull<AudioBufferList>,
        _output_time: NonNull<AudioTimeStamp>,
        state: *mut c_void,
    ) -> i32 {
        // SAFETY: `state` is what `open` passed, and calls do not overlap. The list is valid during
        // the call, and always has room for one buffer.
        let (state, list) = unsafe { (&mut *state.cast::<State>(), input.as_ref()) };
        let buffer = list.mBuffers[0];
        let channels = buffer.mNumberChannels as usize;
        if list.mNumberBuffers == 0 || buffer.mData.is_null() || channels == 0 {
            return 0;
        }
        let length = buffer.mDataByteSize as usize / size_of::<f32>();
        // SAFETY: the buffer holds that many bytes, and the device has interleaved `f32`.
        let samples = unsafe { slice::from_raw_parts(buffer.mData.cast::<f32>(), length) };
        if channels == 1 {
            (state.sink)(samples);
        } else {
            // Not expected of a mono tap. `open` has made enough room.
            let frames = samples.chunks_exact(channels).take(state.mono.capacity());
            state.mono.clear();
            state.mono.extend(frames.map(|frame| frame.iter().sum::<f32>()));
            (state.sink)(&state.mono);
        }
        0
    }

    /// Returns what Core Audio calls this process. There is nothing until it has used Core Audio.
    #[must_use]
    pub fn own_process() -> Option<AudioObjectID> {
        let system = AudioObjectID::try_from(kAudioObjectSystemObject).ok()?;
        let pid = std::process::id();
        let mut object = kAudioObjectUnknown;
        #[expect(unsafe_code, reason = "CoreAudio has no safe interface")]
        // SAFETY: the qualifier is a process ID and the value an object ID, of 4 bytes each.
        let status = unsafe {
            AudioObjectGetPropertyData(
                system,
                NonNull::from(&global(kAudioHardwarePropertyTranslatePIDToProcessObject)),
                4,
                (&raw const pid).cast(),
                NonNull::from(&mut 4),
                NonNull::from(&mut object).cast(),
            )
        };
        (status == 0 && object != kAudioObjectUnknown).then_some(object)
    }

    fn dictionary<const N: usize>(
        entries: [(&CStr, Retained<AnyObject>); N],
    ) -> Retained<NSDictionary<NSString, AnyObject>> {
        let (keys, values): (Vec<_>, Vec<_>) = entries
            .into_iter()
            .map(|(key, value)| (NSString::from_str(&key.to_string_lossy()), value))
            .unzip();
        let keys: Vec<_> = keys.iter().map(|key| &**key).collect();
        NSDictionary::from_retained_objects(&keys, &values)
    }

    const fn global(selector: AudioObjectPropertySelector) -> AudioObjectPropertyAddress {
        AudioObjectPropertyAddress {
            mSelector: selector,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain,
        }
    }

    fn set<T: Copy>(
        object: AudioObjectID,
        selector: AudioObjectPropertySelector,
        mut value: T,
    ) -> Result<(), LoopbackError> {
        #[expect(clippy::cast_possible_truncation, reason = "4 or 8 bytes")]
        let size = size_of::<T>() as u32;
        #[expect(unsafe_code, reason = "CoreAudio has no safe interface")]
        // SAFETY: `value` is as long as `size` says, and Core Audio refuses any other length.
        let status = unsafe {
            AudioObjectSetPropertyData(
                object,
                NonNull::from(&global(selector)),
                0,
                null(),
                size,
                NonNull::from(&mut value).cast(),
            )
        };
        check("format", status)
    }

    const fn check(step: &'static str, status: i32) -> Result<(), LoopbackError> {
        if status == 0 { Ok(()) } else { Err(LoopbackError::CoreAudio(step, status)) }
    }

    /// What System Settings calls "System Audio Recording Only".
    const SERVICE: &str = "kTCCServiceAudioCapture";
    /// The user has agreed since Dex started. macOS may go on with its old answer until then.
    static HAS_AGREED: AtomicBool = AtomicBool::new(false);

    /// Returns 0 for yes, 1 for no and 2 if nobody has asked.
    type Preflight = unsafe extern "C-unwind" fn(&CFString, *const CFDictionary) -> isize;
    type Request =
        unsafe extern "C-unwind" fn(&CFString, *const CFDictionary, &Block<dyn Fn(Bool)>);

    /// The two functions that macOS has for this permission. They are not documented, so they may be
    /// gone one day. There is no other way to find out than to record and see whether it is silent,
    /// and that would ask the user at a time when nobody expects it.
    #[derive(Clone, Copy)]
    struct Permissions {
        preflight: Preflight,
        request: Request,
    }

    fn permissions() -> Option<Permissions> {
        static FOUND: OnceLock<Option<Permissions>> = OnceLock::new();
        *FOUND.get_or_init(|| {
            let path = c"/System/Library/PrivateFrameworks/TCC.framework/Versions/A/TCC";
            #[expect(unsafe_code, reason = "a framework of the system without an interface")]
            // SAFETY: the strings end with a zero, and the framework stays loaded. These are the
            // signatures of the two functions, as others use them since macOS 14.
            unsafe {
                let library = libc::dlopen(path.as_ptr(), libc::RTLD_LAZY);
                if library.is_null() {
                    return None;
                }
                let preflight = libc::dlsym(library, c"TCCAccessPreflight".as_ptr());
                let request = libc::dlsym(library, c"TCCAccessRequest".as_ptr());
                (!preflight.is_null() && !request.is_null()).then(|| Permissions {
                    preflight: std::mem::transmute::<*mut c_void, Preflight>(preflight),
                    request: std::mem::transmute::<*mut c_void, Request>(request),
                })
            }
        })
    }

    /// Returns whether Dex may hear what the Mac plays. Never asks the user.
    #[must_use]
    pub fn access() -> Access {
        if !available!(macos = 14.2) {
            return Access::Unsupported;
        }
        if HAS_AGREED.load(Ordering::Relaxed) {
            return Access::Allowed;
        }
        let Some(Permissions { preflight, .. }) = permissions() else {
            return Access::Unsupported;
        };
        #[expect(unsafe_code, reason = "a framework of the system without an interface")]
        // SAFETY: the name lives for the whole call, and the options may be null.
        let answer = unsafe { preflight(&CFString::from_static_str(SERVICE), null()) };
        match answer {
            0 => Access::Allowed,
            1 => Access::Denied,
            _ => Access::Unasked,
        }
    }

    /// Asks the user, unless they have answered before, and waits for the answer.
    ///
    /// The application needs an `NSAudioCaptureUsageDescription`, or macOS ends it.
    #[must_use]
    pub fn request() -> Access {
        let before = access();
        let (Access::Unasked, Some(Permissions { request, .. })) = (before, permissions()) else {
            return before;
        };
        let (answered, answer) = mpsc::channel();
        let tell = RcBlock::new(move |has_agreed: Bool| {
            let _ = answered.send(has_agreed.as_bool());
        });
        #[expect(unsafe_code, reason = "a framework of the system without an interface")]
        // SAFETY: as above. The system keeps a copy of the block for as long as it needs one, and
        // the block may be called on any thread, because a sender can be used there.
        unsafe {
            request(&CFString::from_static_str(SERVICE), null(), &tell);
        }
        match answer.recv_timeout(PATIENCE) {
            Ok(true) => {
                HAS_AGREED.store(true, Ordering::Relaxed);
                Access::Allowed
            }
            Ok(false) => Access::Denied,
            Err(_) => access(),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn asking_whether_it_is_allowed_shows_nothing_and_answers_at_once() {
            let from = std::time::Instant::now();
            assert_eq!(access(), access());
            assert!(from.elapsed() < Duration::from_secs(5));
        }
    }
}
