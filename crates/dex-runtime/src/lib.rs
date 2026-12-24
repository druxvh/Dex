//! Wires the four loops together: perception, agent, actuation and overlay.
//!
//! [`Engine`] is the only thing the desktop shell talks to. It starts and stops sessions,
//! publishes everything that happens on an [`EventBus`], and owns the [`KillSwitch`].

mod actuate;
mod approvals;
mod downlink;
pub mod permissions;
mod voice;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use dex_actuation::{Desktop, watch_overrides};
use dex_agent::ServiceError;
use dex_agent::agent::Agent;
use dex_agent::model::Model;
use dex_agent::speech::{Ears, Mouth};
use dex_core::action::ActionId;
use dex_core::bus::EventBus;
use dex_core::event::{AgentState, ClientMessage, Event};
use dex_core::geometry::Rect;
use dex_core::kill::KillSwitch;
use dex_core::media::Frame;
use dex_core::safety::ControlMode;
use dex_core::settings::{Connection, InvalidSettings, KeySlot, Settings, Voice as VoiceSetting};
use dex_perception::audio::{self, Audio, Heard, Speaker};
use dex_perception::screen::ScreenCapture;
use dex_transport::livekit::{JoinError, RoomConfig, join_as_desktop};
use dex_transport::{DesktopEnd, Uplink};
use secrecy::{ExposeSecret, SecretString};
use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use crate::actuate::actuate;
use crate::approvals::Approvals;
use crate::downlink::{Downlink, Voice};
use crate::voice::Narrator;

/// Time between two looks at the frontmost application: at least the pause, and then until the
/// screen changes or the patience runs out.
const CONTEXT_PAUSE: Duration = Duration::from_millis(300);
const CONTEXT_PATIENCE: Duration = Duration::from_millis(700);

/// The user's secrets, read from the OS keychain by the shell.
pub type Keys = HashMap<KeySlot, SecretString>;

/// A session could not start.
#[derive(Debug, thiserror::Error)]
pub enum StartError {
    /// The settings are incomplete.
    #[error("{0}. Open Settings to fix it")]
    Settings(#[from] InvalidSettings),
    /// The connection needs a key that is not there.
    #[error("add your LiveKit API key and secret in Settings")]
    MissingLivekitKey,
    /// The room could not be joined.
    #[error(transparent)]
    Join(#[from] JoinError),
    /// The model or speech service cannot be used.
    #[error(transparent)]
    Service(#[from] ServiceError),
}

/// State that outlives a session.
#[derive(Debug, Default)]
struct Shared {
    bus: EventBus,
    kill: KillSwitch,
    approvals: Approvals,
    session: Mutex<Option<Session>>,
}

/// Handles into the running session.
#[derive(Debug, Clone)]
struct Session {
    runtime: Handle,
    uplink: mpsc::Sender<Uplink>,
    speaker: Option<Speaker>,
    ended: CancellationToken,
}

impl Shared {
    fn session(&self) -> Option<Session> {
        let session = self.session.lock().unwrap_or_else(PoisonError::into_inner);
        session.clone().filter(|session| !session.ended.is_cancelled())
    }

    /// The kill switch: callable from any thread, never waits.
    fn stop_now(&self) {
        self.kill.trigger();
        let Some(session) = self.session() else { return };
        if let Some(speaker) = &session.speaker {
            speaker.silence();
        }
        self.bus.publish(Event::Killed);
        session.runtime.spawn(async move {
            // Even if this never arrives, the agent's actions are already stale.
            let _ = session.uplink.send(Uplink::Message(ClientMessage::Cancel)).await;
        });
    }
}

/// Runs Dex.
#[derive(Debug, Default)]
pub struct Engine {
    shared: Arc<Shared>,
    /// Where the notch is, so that its animation does not count as a screen change.
    notch: watch::Sender<Option<Rect>>,
    /// Held while a session starts, so that two of them cannot start at once.
    starting: tokio::sync::Mutex<()>,
}

impl Engine {
    /// Returns the bus that carries everything worth showing.
    #[must_use]
    pub fn bus(&self) -> &EventBus {
        &self.shared.bus
    }

    /// Returns whether a session is running.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.shared.session().is_some()
    }

    /// Starts a session, replacing any that is running.
    ///
    /// Missing permissions and devices do not stop it. Dex reports them as problems and
    /// carries on with what is left: it can always be typed to and always show captions.
    ///
    /// # Errors
    ///
    /// Fails if the settings are incomplete or the agent cannot be reached.
    pub async fn start(&self, settings: &Settings, keys: &Keys) -> Result<(), StartError> {
        let _starting = self.starting.lock().await;
        self.stop();
        settings.validate()?;

        let mut loops = JoinSet::new();
        let end = match &settings.connection {
            Connection::Local => {
                let agent = agent(settings, keys)?;
                let (desktop_end, agent_end) = dex_transport::local();
                loops.spawn(agent.run(agent_end));
                desktop_end
            }
            Connection::Livekit { url, room } => {
                let (Some(key), Some(secret)) =
                    (keys.get(&KeySlot::LivekitKey), keys.get(&KeySlot::LivekitSecret))
                else {
                    return Err(StartError::MissingLivekitKey);
                };
                join_as_desktop(&RoomConfig {
                    url: url.clone(),
                    room: room.clone(),
                    api_key: key.expose_secret().to_owned(),
                    api_secret: secret.expose_secret().to_owned(),
                })
                .await?
            }
        };
        self.connect(settings, end, loops).await;
        info!(remote = settings.connection != Connection::Local, "session started");
        Ok(())
    }

    /// Ends the session. Does nothing if none is running.
    pub fn stop(&self) {
        self.shared.kill.trigger();
        if let Some(session) = self.shared.session() {
            session.ended.cancel();
        }
    }

    /// Cancels everything Dex is saying or doing, but keeps the session.
    ///
    /// Safe to call from any thread.
    pub fn stop_now(&self) {
        self.shared.stop_now();
    }

    /// Sends a typed request. Returns `false` if no session is running.
    pub async fn ask(&self, text: String) -> bool {
        let Some(session) = self.shared.session() else { return false };
        if let Some(speaker) = &session.speaker {
            speaker.silence();
        }
        let generation = self.shared.kill.trigger();
        let message = ClientMessage::Text { text, generation };
        session.uplink.send(Uplink::Message(message)).await.is_ok()
    }

    /// Approves or rejects the action the user is being asked about.
    ///
    /// Returns `false` if that question is no longer open.
    pub fn resolve(&self, id: ActionId, approve: bool) -> bool {
        self.shared.approvals.resolve(id, approve)
    }

    /// Tells screen capture which part of the screen the notch covers.
    pub fn set_notch(&self, area: Option<Rect>) {
        self.notch.send_replace(area);
    }

    /// Starts every loop on the desktop's side.
    async fn connect(&self, settings: &Settings, end: DesktopEnd, mut loops: JoinSet<()>) {
        let shared = &self.shared;
        let DesktopEnd { uplink, screen, messages, speech } = end;
        let remote = settings.connection != Connection::Local;
        // The scripted demo looks at nothing, so it does not get to see anything.
        let sees = remote || settings.model.is_some();
        // A remote agent brings its own speech recognition.
        let hears = remote || settings.transcriber.is_some();
        let speaks = settings.voice != VoiceSetting::Silent;

        let (voice_tx, voice_rx) = mpsc::channel(64);
        let audio =
            if hears || speaks { self.open_audio(hears.then_some(voice_tx)).await } else { None };
        let speaker = audio.as_ref().map(|audio| audio.speaker.clone());
        let (state, shown) = watch::channel(AgentState::Idle);
        if let Some(speaker) = &speaker {
            loops.spawn(hear(Arc::clone(shared), voice_rx, uplink.clone(), speaker.clone(), shown));
        }

        let capture = if sees { self.watch_screen(&screen) } else { None };
        let desktop = if sees { self.open_desktop(settings.control) } else { None };
        if let Some(desktop) = &desktop {
            loops.spawn(describe(desktop.clone(), uplink.clone(), screen.subscribe()));
        }
        let (acts, acts_rx) = mpsc::channel(16);
        let mode = settings.control;
        loops.spawn(actuate(Arc::clone(shared), mode, desktop, acts_rx, uplink.clone()));

        let voice = match (&settings.voice, &speaker) {
            (VoiceSetting::System, Some(speaker)) => {
                let (narrator, work) = Narrator::new(Arc::clone(shared), speaker.clone());
                loops.spawn(work);
                Voice::Narrated(narrator)
            }
            (VoiceSetting::Server { .. }, _) => Voice::Received,
            _ => Voice::None,
        };

        let killer = Arc::clone(shared);
        let overrides = watch_overrides(move || killer.stop_now());

        let ended = CancellationToken::new();
        let session =
            Session { runtime: Handle::current(), uplink, speaker: speaker.clone(), ended };
        let ended = session.ended.clone();
        *shared.session.lock().unwrap_or_else(PoisonError::into_inner) = Some(session);
        shared.bus.publish(Event::Session { active: true });

        let downlink = Downlink { shared: Arc::clone(shared), acts, state, speaker, voice };
        let shared = Arc::clone(shared);
        tokio::spawn(async move {
            // Dropping these closes the devices.
            let _devices = (audio, capture, overrides, screen);
            tokio::select! {
                () = ended.cancelled() => {}
                () = downlink.run(messages, speech) => {}
            }
            loops.shutdown().await;
            ended.cancel();
            shared.bus.publish(Event::State { state: AgentState::Idle });
            shared.bus.publish(Event::Session { active: false });
            info!("session ended");
        });
    }

    fn report(&self, problem: &dyn std::error::Error) {
        warn!(%problem);
        self.shared.bus.publish(Event::Problem { message: problem.to_string() });
    }

    async fn open_audio(&self, heard: Option<mpsc::Sender<Heard>>) -> Option<Audio> {
        // Opening a device can block until the user answers the permission prompt.
        let opened = tokio::task::spawn_blocking(move || audio::open(heard)).await;
        match opened {
            Ok(Ok(audio)) => Some(audio),
            Ok(Err(error)) => {
                self.report(&error);
                None
            }
            Err(error) => {
                self.report(&error);
                None
            }
        }
    }

    fn watch_screen(&self, sink: &watch::Sender<Option<Frame>>) -> Option<ScreenCapture> {
        let bus = self.shared.bus.clone();
        let on_failure = move |error: dex_perception::screen::ScreenError| {
            bus.publish(Event::Problem { message: error.to_string() });
        };
        ScreenCapture::start(sink.clone(), self.notch.subscribe(), on_failure)
            .inspect_err(|error| self.report(error))
            .ok()
    }

    fn open_desktop(&self, mode: ControlMode) -> Option<Desktop> {
        match Desktop::open(self.shared.kill.clone()) {
            Ok(desktop) => Some(desktop),
            // Pointing works without the permission, so there is nothing to complain about.
            Err(_) if mode == ControlMode::Guide => None,
            Err(error) => {
                self.report(&error);
                None
            }
        }
    }
}

/// Builds the agent that runs inside the app.
fn agent(settings: &Settings, keys: &Keys) -> Result<Agent, ServiceError> {
    // Saves entering the same OpenAI key twice, without sending it to anyone else.
    let speech_key = |base_url: &str| {
        keys.get(&KeySlot::Speech)
            .or_else(|| {
                let is_openai = base_url.starts_with("https://api.openai.com/");
                keys.get(&KeySlot::Openai).filter(|_| is_openai)
            })
            .cloned()
    };
    Ok(Agent {
        model: match &settings.model {
            Some(choice) => Model::new(choice, keys.get(&choice.provider.into()))?,
            None => Model::Demo,
        },
        ears: settings.transcriber.as_ref().map(|transcriber| {
            let url = &transcriber.base_url;
            Ears::new(url, &transcriber.model, speech_key(url))
        }),
        mouth: match &settings.voice {
            VoiceSetting::Server { base_url, model, voice } => {
                Some(Mouth::new(base_url, model, voice, speech_key(base_url)))
            }
            VoiceSetting::Silent | VoiceSetting::System => None,
        },
    })
}

/// Forwards speech to the agent, and stops everything the moment the user speaks up.
async fn hear(
    shared: Arc<Shared>,
    mut heard: mpsc::Receiver<Heard>,
    uplink: mpsc::Sender<Uplink>,
    speaker: Speaker,
    state: watch::Receiver<AgentState>,
) {
    while let Some(event) = heard.recv().await {
        let message = match event {
            Heard::Started => {
                let generation = shared.kill.trigger();
                speaker.silence();
                if *state.borrow() != AgentState::Idle {
                    shared.bus.publish(Event::BargeIn);
                }
                Uplink::Message(ClientMessage::SpeechStarted { generation })
            }
            Heard::Speech(chunk) => Uplink::Audio(chunk),
            Heard::Ended => Uplink::Message(ClientMessage::SpeechEnded),
        };
        if uplink.send(message).await.is_err() {
            return;
        }
    }
}

/// Tells the agent which application is in front and what is in it, whenever that changes.
async fn describe(
    desktop: Desktop,
    uplink: mpsc::Sender<Uplink>,
    mut screen: watch::Receiver<Option<Frame>>,
) {
    let mut last = None;
    loop {
        let now = desktop.context().await;
        if last.as_ref() != Some(&now) {
            let message = ClientMessage::Context(now.clone());
            if uplink.send(Uplink::Message(message)).await.is_err() {
                return;
            }
            last = Some(now);
        }
        tokio::time::sleep(CONTEXT_PAUSE).await;
        // A changed screen is a good moment to look again. So is the timeout.
        let _ = tokio::time::timeout(CONTEXT_PATIENCE, screen.changed()).await;
    }
}

#[cfg(test)]
mod tests {
    use dex_core::event::{Caption, Speaker as Who};
    use dex_core::settings::{ModelChoice, Provider};

    use super::*;

    fn silent() -> Settings {
        Settings { voice: VoiceSetting::Silent, ..Settings::default() }
    }

    #[tokio::test(start_paused = true)]
    async fn the_demo_runs_from_request_to_idle() {
        let engine = Engine::default();
        assert!(!engine.ask("hello".into()).await, "no session yet");
        let mut events = engine.bus().subscribe();
        engine.start(&silent(), &Keys::new()).await.unwrap();
        assert!(engine.ask("where is it?".into()).await);

        let (mut said, mut states) = (String::new(), Vec::new());
        while states.last() != Some(&AgentState::Idle) {
            match events.recv().await.unwrap() {
                Event::Caption(Caption { speaker: Who::Agent, delta, .. }) => said += &delta,
                Event::State { state } => states.push(state),
                Event::Problem { message } => panic!("{message}"),
                _ => {}
            }
        }
        assert!(said.contains("scripted demo"), "{said}");
        assert!(states.contains(&AgentState::Thinking) && states.contains(&AgentState::Speaking));
        let log = engine.bus().recent_actions();
        assert_eq!(log.len(), 2, "one highlight, then cleared: {log:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn stopping_ends_the_session_once() {
        let engine = Engine::default();
        let mut events = engine.bus().subscribe();
        engine.start(&silent(), &Keys::new()).await.unwrap();
        engine.stop();
        engine.stop();
        assert!(!engine.is_active());
        while events.recv().await.unwrap() != (Event::Session { active: false }) {}
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert!(events.try_recv().is_err(), "nothing happens after the end");
    }

    #[tokio::test]
    async fn problems_with_settings_are_reported_before_anything_starts() {
        let choice = |provider, model: &str| {
            Some(ModelChoice { provider, model: model.into(), base_url: None })
        };
        let engine = Engine::default();
        let incomplete = Settings { model: choice(Provider::Openai, " "), ..silent() };
        let error = engine.start(&incomplete, &Keys::new()).await.unwrap_err();
        assert!(matches!(error, StartError::Settings(InvalidSettings::MissingModel)));

        let no_key = Settings { model: choice(Provider::Anthropic, "some-model"), ..silent() };
        let error = engine.start(&no_key, &Keys::new()).await.unwrap_err();
        assert!(matches!(error, StartError::Service(ServiceError::Unauthorized { .. })));
        assert!(!engine.is_active());
    }
}
