//! Carries a link over a LiveKit room.
//!
//! The desktop publishes a screen track, a microphone track and the reliable `context`
//! data topic. The agent publishes a speech track and the reliable `actions` and
//! `transcript` topics. Each side only listens to the identity it expects, so another
//! participant in the room cannot send Dex commands.

use std::borrow::Cow;
use std::sync::Arc;
use std::time::Duration;

use dex_core::event::{AgentMessage, ClientMessage};
use dex_core::media::{AudioChunk, Frame, MIC_SAMPLE_RATE};
use futures_util::StreamExt as _;
use libwebrtc::native::yuv_helper;
use libwebrtc::prelude::*;
use livekit::options::{TrackPublishOptions, VideoCodec};
use livekit::prelude::*;
use livekit::webrtc::audio_source::native::NativeAudioSource;
use livekit::webrtc::audio_stream::native::NativeAudioStream;
use livekit::webrtc::video_source::native::NativeVideoSource;
use livekit::webrtc::video_stream::native::NativeVideoStream;
use livekit_api::access_token::{AccessToken, VideoGrants};
use tokio::sync::{mpsc, watch};
use tracing::{debug, warn};

use crate::{AgentEnd, DesktopEnd, Uplink, local};

const DESKTOP: &str = "dex-desktop";
const AGENT: &str = "dex-agent";

const CONTEXT_TOPIC: &str = "context";
const ACTIONS_TOPIC: &str = "actions";
const TRANSCRIPT_TOPIC: &str = "transcript";

/// Sample rate of the agent's speech track.
const SPEECH_SAMPLE_RATE: u32 = 24_000;

/// How long the audio of the last words may trail the message that ends an utterance:
/// audio passes a jitter buffer, data does not.
const AUDIO_LAG: Duration = Duration::from_millis(300);

/// Tokens only have to outlive the connection attempt; LiveKit refreshes them afterwards.
const TOKEN_LIFETIME: Duration = Duration::from_mins(10);

/// Where to connect and how to prove it is allowed.
#[derive(Clone)]
pub struct RoomConfig {
    /// Server address, starting with `wss://`.
    pub url: String,
    /// Room name.
    pub room: String,
    /// API key.
    pub api_key: String,
    /// API secret, used to sign a token locally. It is never sent.
    pub api_secret: String,
}

/// Hides the credentials.
impl std::fmt::Debug for RoomConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RoomConfig")
            .field("url", &self.url)
            .field("room", &self.room)
            .finish_non_exhaustive()
    }
}

/// Connecting to a room failed.
#[derive(Debug, thiserror::Error)]
pub enum JoinError {
    /// The key or secret cannot sign a token.
    #[error("the LiveKit API key or secret is not valid")]
    Token(#[from] livekit_api::access_token::AccessTokenError),
    /// The server refused the connection or could not be reached.
    #[error("could not join the LiveKit room: {0}")]
    Room(#[from] RoomError),
}

/// Joins as the desktop. The room is left when the returned end is dropped.
///
/// # Errors
///
/// Fails if the credentials are malformed or the server cannot be reached.
pub async fn join_as_desktop(config: &RoomConfig) -> Result<DesktopEnd, JoinError> {
    let (room, events) = connect(config, DESKTOP).await?;
    let (desktop, agent) = local();

    let mic = NativeAudioSource::new(AudioSourceOptions::default(), MIC_SAMPLE_RATE, 1, 200);
    let track =
        LocalAudioTrack::create_audio_track("microphone", RtcAudioSource::Native(mic.clone()));
    publish(&room, LocalTrack::Audio(track), TrackSource::Microphone).await?;

    tokio::spawn(bridge_desktop(room, events, agent, mic));
    Ok(desktop)
}

/// Joins as the agent. The room is left when the returned end is dropped.
///
/// # Errors
///
/// Fails if the credentials are malformed or the server cannot be reached.
pub async fn join_as_agent(config: &RoomConfig) -> Result<AgentEnd, JoinError> {
    let (room, events) = connect(config, AGENT).await?;
    let (desktop, agent) = local();

    let voice = NativeAudioSource::new(AudioSourceOptions::default(), SPEECH_SAMPLE_RATE, 1, 1_000);
    let track =
        LocalAudioTrack::create_audio_track("speech", RtcAudioSource::Native(voice.clone()));
    publish(&room, LocalTrack::Audio(track), TrackSource::Microphone).await?;

    tokio::spawn(bridge_agent(room, events, desktop, voice));
    Ok(agent)
}

async fn connect(
    config: &RoomConfig,
    identity: &str,
) -> Result<(Room, mpsc::UnboundedReceiver<RoomEvent>), JoinError> {
    let token = AccessToken::with_api_key(&config.api_key, &config.api_secret)
        .with_identity(identity)
        .with_ttl(TOKEN_LIFETIME)
        .with_grants(VideoGrants {
            room_join: true,
            room: config.room.clone(),
            ..VideoGrants::default()
        })
        .to_jwt()?;
    Ok(Room::connect(&config.url, &token, RoomOptions::default()).await?)
}

async fn publish(room: &Room, track: LocalTrack, source: TrackSource) -> Result<(), RoomError> {
    let options = TrackPublishOptions {
        source,
        // Hardware encoders for H.264 exist on every desktop platform.
        video_codec: VideoCodec::H264,
        // The agent needs legible text, not a low-resolution fallback layer.
        simulcast: false,
        ..TrackPublishOptions::default()
    };
    room.local_participant().publish_track(track, options).await?;
    Ok(())
}

/// Desktop side: forwards our uplink into the room and the agent's messages out of it.
async fn bridge_desktop(
    room: Room,
    mut events: mpsc::UnboundedReceiver<RoomEvent>,
    mut end: AgentEnd,
    mic: NativeAudioSource,
) {
    let screen = tokio::spawn(publish_screen(room.local_participant(), end.screen.clone()));
    loop {
        tokio::select! {
            uplink = end.uplink.recv() => match uplink {
                Some(Uplink::Message(message)) => send(&room, CONTEXT_TOPIC, &message).await,
                Some(Uplink::Audio(chunk)) => play_into(&mic, &chunk).await,
                None => break, // the session dropped its end
            },
            event = events.recv() => match event {
                Some(RoomEvent::DataReceived { payload, topic: Some(topic), participant, .. })
                    if is_from(participant.as_ref(), AGENT)
                        && [ACTIONS_TOPIC, TRANSCRIPT_TOPIC].contains(&topic.as_str()) =>
                {
                    match serde_json::from_slice::<AgentMessage>(&payload) {
                        Ok(message) => if end.messages.send(message).await.is_err() { break },
                        Err(error) => warn!(%error, "ignored a malformed message from the agent"),
                    }
                }
                Some(RoomEvent::TrackSubscribed { track: RemoteTrack::Audio(track), participant, .. })
                    if is_from(Some(&participant), AGENT) =>
                {
                    tokio::spawn(record_from(track, SPEECH_SAMPLE_RATE, end.speech.clone()));
                }
                Some(RoomEvent::Disconnected { reason }) => {
                    let message = format!("Lost the LiveKit connection ({reason:?}). Start Dex again to reconnect.");
                    let _ = end.messages.send(AgentMessage::Problem { message }).await;
                    break;
                }
                Some(_) => {}
                None => break,
            },
        }
    }
    screen.abort();
    if let Err(error) = room.close().await {
        debug!(%error, "closing the room failed");
    }
}

/// Agent side: forwards the desktop's uplink to the agent and its replies into the room.
async fn bridge_agent(
    room: Room,
    mut events: mpsc::UnboundedReceiver<RoomEvent>,
    mut end: DesktopEnd,
    voice: NativeAudioSource,
) {
    let (audio_tx, mut audio_rx) = mpsc::channel::<AudioChunk>(64);
    let screen = Arc::new(end.screen);
    loop {
        tokio::select! {
            message = end.messages.recv() => match message {
                Some(message) => {
                    let topic = match message {
                        AgentMessage::Act { .. } => ACTIONS_TOPIC,
                        _ => TRANSCRIPT_TOPIC,
                    };
                    send(&room, topic, &message).await;
                }
                None => break, // the agent dropped its end
            },
            Some(chunk) = end.speech.recv() => play_into(&voice, &chunk).await,
            Some(chunk) = audio_rx.recv() => {
                if end.uplink.send(Uplink::Audio(chunk)).await.is_err() { break }
            }
            event = events.recv() => match event {
                Some(RoomEvent::DataReceived { payload, topic: Some(topic), participant, .. })
                    if topic == CONTEXT_TOPIC && is_from(participant.as_ref(), DESKTOP) =>
                {
                    let message = match serde_json::from_slice::<ClientMessage>(&payload) {
                        Ok(message) => message,
                        Err(error) => {
                            warn!(%error, "ignored a malformed message from the desktop");
                            continue;
                        }
                    };
                    match message {
                        ClientMessage::SpeechStarted { .. } | ClientMessage::Cancel => voice.clear_buffer(),
                        ClientMessage::SpeechEnded => {
                            // Let the last words arrive first. Other messages can wait too.
                            let deadline = tokio::time::Instant::now() + AUDIO_LAG;
                            while let Ok(Some(chunk)) =
                                tokio::time::timeout_at(deadline, audio_rx.recv()).await
                            {
                                if end.uplink.send(Uplink::Audio(chunk)).await.is_err() { return }
                            }
                        }
                        _ => {}
                    }
                    if end.uplink.send(Uplink::Message(message)).await.is_err() { break }
                }
                Some(RoomEvent::TrackSubscribed { track, participant, .. })
                    if is_from(Some(&participant), DESKTOP) =>
                {
                    match track {
                        RemoteTrack::Audio(track) => {
                            tokio::spawn(record_from(track, MIC_SAMPLE_RATE, audio_tx.clone()));
                        }
                        RemoteTrack::Video(track) => {
                            tokio::spawn(watch_screen(track, Arc::clone(&screen)));
                        }
                    }
                }
                Some(RoomEvent::Disconnected { .. }) | None => break,
                Some(_) => {}
            },
        }
    }
    if let Err(error) = room.close().await {
        debug!(%error, "closing the room failed");
    }
}

fn is_from(participant: Option<&RemoteParticipant>, identity: &str) -> bool {
    participant.is_some_and(|participant| participant.identity().as_str() == identity)
}

async fn send<M: serde::Serialize + Sync>(room: &Room, topic: &str, message: &M) {
    let payload = match serde_json::to_vec(message) {
        Ok(payload) => payload,
        Err(error) => return warn!(%error, "could not encode a message"),
    };
    let packet = DataPacket {
        payload,
        topic: Some(topic.to_owned()),
        reliable: true,
        ..DataPacket::default()
    };
    if let Err(error) = room.local_participant().publish_data(packet).await {
        warn!(%error, topic, "could not send a message");
    }
}

/// Feeds a chunk into a published audio track, 10 ms at a time as WebRTC expects.
async fn play_into(source: &NativeAudioSource, chunk: &AudioChunk) {
    if chunk.sample_rate != source.sample_rate() {
        return warn!(rate = chunk.sample_rate, "dropped audio with an unexpected sample rate");
    }
    for samples in chunk.samples.chunks_exact(chunk.sample_rate as usize / 100) {
        let frame = AudioFrame {
            data: Cow::Borrowed(samples),
            sample_rate: chunk.sample_rate,
            num_channels: 1,
            samples_per_channel: chunk.sample_rate / 100,
        };
        if let Err(error) = source.capture_frame(&frame).await {
            return debug!(%error, "dropped audio");
        }
    }
}

async fn record_from(track: RemoteAudioTrack, sample_rate: u32, sink: mpsc::Sender<AudioChunk>) {
    let mut stream = NativeAudioStream::new(track.rtc_track(), sample_rate.cast_signed(), 1);
    while let Some(frame) = stream.next().await {
        let chunk = AudioChunk { sample_rate, samples: frame.data.as_ref().into() };
        if sink.send(chunk).await.is_err() {
            break;
        }
    }
}

/// Publishes the screen once its size is known and pushes every new frame.
async fn publish_screen(participant: LocalParticipant, mut frames: watch::Receiver<Option<Frame>>) {
    let mut published: Option<NativeVideoSource> = None;
    while frames.changed().await.is_ok() {
        let Some(frame) = frames.borrow_and_update().clone() else { continue };
        let source = if let Some(source) = &published {
            source.clone()
        } else {
            let resolution = VideoResolution { width: frame.width, height: frame.height };
            let source = NativeVideoSource::new(resolution, true);
            let track = LocalVideoTrack::create_video_track(
                "screen",
                RtcVideoSource::Native(source.clone()),
            );
            let options = TrackPublishOptions {
                source: TrackSource::Screenshare,
                video_codec: VideoCodec::H264,
                simulcast: false,
                ..TrackPublishOptions::default()
            };
            if let Err(error) = participant.publish_track(LocalTrack::Video(track), options).await {
                return warn!(%error, "could not share the screen");
            }
            published.insert(source).clone()
        };
        source.capture_frame(&VideoFrame::new(VideoRotation::VideoRotation0, to_i420(&frame)));
    }
}

async fn watch_screen(track: RemoteVideoTrack, screen: Arc<watch::Sender<Option<Frame>>>) {
    let mut stream = NativeVideoStream::new(track.rtc_track());
    while let Some(video) = stream.next().await {
        screen.send_replace(Some(from_video(video.buffer.as_ref())));
    }
}

fn to_i420(frame: &Frame) -> I420Buffer {
    let (width, height) = (frame.width.cast_signed(), frame.height.cast_signed());
    let mut buffer = I420Buffer::new(frame.width, frame.height);
    let (stride_y, stride_u, stride_v) = buffer.strides();
    let (y, u, v) = buffer.data_mut();
    // libyuv names formats by their value in a little-endian register: "ARGB" is B, G, R, A.
    yuv_helper::argb_to_i420(
        &frame.bgra,
        frame.width * 4,
        y,
        stride_y,
        u,
        stride_u,
        v,
        stride_v,
        width,
        height,
    );
    buffer
}

fn from_video(video: &dyn VideoBuffer) -> Frame {
    let (width, height) = (video.width(), video.height());
    let buffer = video.to_i420();
    let (stride_y, stride_u, stride_v) = buffer.strides();
    let (y, u, v) = buffer.data();
    let mut bgra = vec![0; width as usize * height as usize * 4];
    yuv_helper::i420_to_argb(
        y,
        stride_y,
        u,
        stride_u,
        v,
        stride_v,
        &mut bgra,
        width * 4,
        width.cast_signed(),
        height.cast_signed(),
    );
    Frame { width, height, bgra: bgra.into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_survive_the_trip_through_yuv() {
        let orange = [40_u8, 140, 230, 255];
        let frame = Frame { width: 64, height: 32, bgra: orange.repeat(64 * 32).into() };
        let back = from_video(&to_i420(&frame));
        assert_eq!((back.width, back.height), (64, 32));
        for (channel, expected) in orange.iter().enumerate() {
            let got = back.bgra[channel];
            assert!(got.abs_diff(*expected) <= 6, "channel {channel}: {got} vs {expected}");
        }
    }

    #[test]
    fn credentials_never_show_up_in_logs() {
        let config = RoomConfig {
            url: "wss://example.test".into(),
            room: "desk".into(),
            api_key: "key-123".into(),
            api_secret: "secret-456".into(),
        };
        let shown = format!("{config:?}");
        assert!(!shown.contains("key-123") && !shown.contains("secret-456"), "{shown}");
    }
}
