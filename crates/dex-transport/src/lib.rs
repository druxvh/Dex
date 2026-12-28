//! Links between the desktop app and the agent: in-process or LiveKit WebRTC.
//!
//! Both kinds hand out the same two ends, made of channels. The perception and actuation
//! loops hold a [`DesktopEnd`], the agent holds an [`AgentEnd`], and neither knows
//! whether a network lies in between.

pub mod livekit;

use dex_core::event::{AgentMessage, ClientMessage};
use dex_core::media::{AudioChunk, Frame};
use tokio::sync::{mpsc, watch};

/// Messages that may wait in a link before the sender has to.
const MESSAGE_BUFFER: usize = 64;

/// Speech the agent may generate ahead of playback, in chunks.
const SPEECH_BUFFER: usize = 16;

/// What the desktop sends, in order. Speech is ordered with the messages that delimit it.
#[derive(Debug, Clone, PartialEq)]
pub enum Uplink {
    /// A control message.
    Message(ClientMessage),
    /// Microphone audio at [`dex_core::media::MIC_SAMPLE_RATE`].
    Audio(AudioChunk),
    /// What the Mac plays, at the same rate: see [`dex_core::event::Query::Sound`]. It never leaves
    /// this computer.
    Sound(AudioChunk),
}

/// The desktop's side of a link.
#[derive(Debug)]
pub struct DesktopEnd {
    /// Messages and microphone audio for the agent.
    pub uplink: mpsc::Sender<Uplink>,
    /// The latest screen. Older frames are worthless, so they are overwritten, not queued.
    pub screen: watch::Sender<Option<Frame>>,
    /// Messages from the agent.
    pub messages: mpsc::Receiver<AgentMessage>,
    /// Audio of the agent speaking.
    pub speech: mpsc::Receiver<AudioChunk>,
}

/// The agent's side of a link.
#[derive(Debug)]
pub struct AgentEnd {
    /// Messages and microphone audio from the desktop.
    pub uplink: mpsc::Receiver<Uplink>,
    /// The latest screen.
    pub screen: watch::Receiver<Option<Frame>>,
    /// Messages for the desktop.
    pub messages: mpsc::Sender<AgentMessage>,
    /// Audio to play to the user.
    pub speech: mpsc::Sender<AudioChunk>,
}

/// Connects a desktop and an agent that run in the same process.
#[must_use]
pub fn local() -> (DesktopEnd, AgentEnd) {
    let (uplink_tx, uplink_rx) = mpsc::channel(MESSAGE_BUFFER);
    let (screen_tx, screen_rx) = watch::channel(None);
    let (messages_tx, messages_rx) = mpsc::channel(MESSAGE_BUFFER);
    let (speech_tx, speech_rx) = mpsc::channel(SPEECH_BUFFER);
    (
        DesktopEnd {
            uplink: uplink_tx,
            screen: screen_tx,
            messages: messages_rx,
            speech: speech_rx,
        },
        AgentEnd { uplink: uplink_rx, screen: screen_rx, messages: messages_tx, speech: speech_tx },
    )
}
