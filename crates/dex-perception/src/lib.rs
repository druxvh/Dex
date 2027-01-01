//! Screen capture, microphone capture and voice activity detection.

pub mod audio;
mod canceller;
pub mod gate;
pub mod loopback;
pub mod playback;
pub mod screen;
mod silero;
mod spectrum;

pub use silero::MODEL as VOICE_MODEL;
