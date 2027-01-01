//! Wires the four loops together: perception, agent, actuation and overlay.
//!
//! [`Engine`] is the only thing the desktop shell talks to. It starts and stops sessions,
//! publishes everything that happens on an [`EventBus`], and owns the [`KillSwitch`].

mod actuate;
mod approvals;
pub mod apps;
mod downlink;
mod lookups;
mod media;
pub mod permissions;
mod say;
mod sound;
mod voice;

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use dex_actuation::{Desktop, Lookout, Manner, watch_overrides};
use dex_agent::ServiceError;
use dex_agent::agent::Agent;
use dex_agent::built_in::BuiltIn;
use dex_agent::model::Model;
use dex_agent::packs::Packs;
use dex_agent::speech::{Ears, Mouth};
use dex_core::action::ActionId;
use dex_core::bus::EventBus;
use dex_core::event::{
    Abilities, AgentState, Attention, Caption, ClientMessage, Cue, DesktopContext, Event, Finding,
    Query, Speaker as Who,
};
use dex_core::geometry::{DisplayId, Rect};
use dex_core::kill::{Generation, KillSwitch};
use dex_core::media::Frame;
use dex_core::safety::{ControlMode, Rules};
use dex_core::scroll::Motion;
use dex_core::settings::{
    Connection, InvalidSettings, KeySlot, Listening, Settings, Transcriber, Voice as VoiceSetting,
};
use dex_perception::VOICE_MODEL;
use dex_perception::audio::{self, Audio, Heard, Speaker};
use dex_perception::gate::Start;
use dex_perception::playback;
use dex_perception::screen::{Drawings, Glance, ScreenCapture};
use dex_transport::livekit::{JoinError, RoomConfig, join_as_desktop};
use dex_transport::{DesktopEnd, Uplink};
use secrecy::{ExposeSecret, SecretString};
use tokio::runtime::Handle;
use tokio::sync::{mpsc, watch};
use tokio::task::{JoinHandle, JoinSet};
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use crate::actuate::actuate;
use crate::approvals::Approvals;
use crate::downlink::{Downlink, Voice};
use crate::lookups::Lookups;
use crate::voice::Narrator;

/// Time between two looks at the frontmost application: at least the pause, and then until the
/// screen changes or the patience runs out.
const CONTEXT_PAUSE: Duration = Duration::from_millis(120);
const CONTEXT_PATIENCE: Duration = Duration::from_millis(700);

/// Time between two looks at whether an application was added or removed. It takes no more than
/// asking a few folders when they changed.
const APPS_PAUSE: Duration = Duration::from_secs(5);
/// Longest list of applications, so that it fits into one message to a remote agent.
const MAX_APPS_BYTES: usize = 8_000;

/// Longest text of a page for a remote agent, for the same reason. Its letters can take twice as
/// much on the way.
const MAX_REMOTE_TEXT: usize = 6_000;

/// Longest time to find out where the user is. Somebody waits for a window.
const COMING: Duration = Duration::from_millis(250);

/// Longest time that an answer covers the screen.
const CARD: Duration = Duration::from_mins(3);

/// How many of the last things that the user said can be meant by what Dex does now.
const SAID: usize = 3;
/// How long the user can go on without Dex's name after it has done something.
const FOLLOW_UP: Duration = Duration::from_secs(8);
/// How long Dex keeps looking at the screen once it is idle.
const REST_AFTER: Duration = Duration::from_secs(12);

/// Room around the pointer, as fractions of the screen, for the marks the overlay draws there.
const MARK: (f64, f64) = (0.06, 0.08);
/// Room around a field that Dex types into.
const FIELD_MARK: (f64, f64) = (0.01, 0.015);
/// How long a mark stays once the hands are still. The overlay is a little faster than that.
const FADE: Duration = Duration::from_millis(400);
/// Longer than any action takes.
const WHILE_BUSY: Duration = Duration::from_secs(60);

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
    /// The language that the user speaks was not fetched yet.
    #[error("Dex does not have {0} yet. Choose it again under Voice in Settings to fetch it")]
    MissingLanguage(&'static str),
    /// The room could not be joined.
    #[error(transparent)]
    Join(#[from] JoinError),
    /// The model or speech service cannot be used.
    #[error(transparent)]
    Service(#[from] ServiceError),
    /// The user changed their mind while it was starting.
    #[error("stopped before it was ready")]
    Stopped,
}

/// State that outlives a session.
#[derive(Debug, Default)]
struct Shared {
    bus: EventBus,
    kill: KillSwitch,
    /// How often Dex was silenced. What it was about to say then is not said any more.
    hushes: AtomicU64,
    /// Dex has asked something since the user last spoke to it.
    asks: AtomicBool,
    /// The last few things that the user has said or written to Dex.
    said: Mutex<VecDeque<String>>,
    approvals: Approvals,
    lookups: Lookups,
    /// What the Mac plays, on its way to the agent.
    listening: sound::Listening,
    session: Mutex<Option<Session>>,
    /// The display that Dex looks at and draws on. `None` is the main one.
    display: watch::Sender<Option<DisplayId>>,
    /// Something is being done on that display, so Dex stays there.
    stays: Mutex<bool>,
}

/// Keeps Dex on a display until it is dropped.
struct Stay<'a>(&'a Mutex<bool>);

impl Drop for Stay<'_> {
    fn drop(&mut self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = false;
    }
}

/// Handles into the running session.
#[derive(Debug, Clone)]
struct Session {
    runtime: Handle,
    uplink: mpsc::Sender<Uplink>,
    speaker: Option<Speaker>,
    desktop: Option<Desktop>,
    /// The agent is somewhere else.
    is_remote: bool,
    ended: CancellationToken,
}

impl Shared {
    fn session(&self) -> Option<Session> {
        let session = self.session.lock().unwrap_or_else(PoisonError::into_inner);
        session.clone().filter(|session| !session.ended.is_cancelled())
    }

    /// Goes on with a display. Returns whether that is another one than before.
    fn work_on(&self, display: DisplayId) -> bool {
        let is_new = self.display.send_if_modified(|current| {
            let is_new = *current != Some(display);
            *current = Some(display);
            is_new
        });
        if is_new {
            self.bus.publish(Event::Display { id: display });
        }
        is_new
    }

    /// Goes with the user to a display, unless something is being done on another one.
    fn follow(&self, display: DisplayId) {
        // Held until it is done, so that nothing can begin in between.
        let stays = self.stays.lock().unwrap_or_else(PoisonError::into_inner);
        if !*stays {
            self.work_on(display);
        }
    }

    /// Stays on the display of an action. [`Self::follow`] does nothing until the result is dropped.
    fn stay(&self) -> Stay<'_> {
        *self.stays.lock().unwrap_or_else(PoisonError::into_inner) = true;
        Stay(&self.stays)
    }

    /// Finds out something for the agent, and sends it back. The session goes on meanwhile.
    fn find(self: &Arc<Self>, id: ActionId, query: Query) {
        let Some(session) = self.session() else { return };
        let shared = Arc::clone(self);
        session.runtime.clone().spawn(async move {
            let finding = shared.found(&session, id, query).await.unwrap_or_default();
            let _ =
                session.uplink.send(Uplink::Message(ClientMessage::Found { id, finding })).await;
        });
    }

    async fn found(
        self: &Arc<Self>,
        session: &Session,
        id: ActionId,
        query: Query,
    ) -> Option<Finding> {
        match query {
            Query::Answer { text } => {
                let answer = self.lookups.ask(id);
                self.bus.publish(Event::Lookup { id, text });
                answer.await.map(|say| Finding::Answer { say })
            }
            Query::Page => {
                let mut text = session.desktop.as_ref()?.read().await?;
                if session.is_remote {
                    text.cut(MAX_REMOTE_TEXT);
                }
                Some(Finding::Page { text })
            }
            Query::Sound { generation } => Some(sound::share(self, session, id, generation).await),
        }
    }

    /// Notes what the user says, and whether Dex asks them something. More can follow: "Should I?
    /// Just say yes."
    fn note(&self, caption: &Caption) {
        if caption.speaker == Who::User {
            self.asks.store(false, Ordering::Relaxed);
            let mut said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
            said.push_back(caption.delta.clone());
            let too_many = said.len().saturating_sub(SAID);
            said.drain(..too_many);
        } else if caption.delta.contains('?') {
            self.asks.store(true, Ordering::Relaxed);
        }
    }

    /// Returns the user's own words, as far as they still matter.
    fn said(&self) -> String {
        let said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
        said.iter().map(String::as_str).collect::<Vec<_>>().join("\n")
    }

    /// Returns whether the user has just asked for one of these keys to be pressed. "Play some K-pop"
    /// has a "k" in it as well.
    fn wants_pressed(&self, keys: &[&str]) -> bool {
        let said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
        let said = said.back().map_or_default(|said| said.to_lowercase());
        let words: Vec<&str> = said.split(|c: char| !c.is_alphanumeric()).collect();
        words.iter().enumerate().any(|(at, word)| {
            let rest = &words[at + 1..];
            let rest = rest.strip_prefix(&["the"]).unwrap_or(rest);
            ["press", "hit", "push", "tap"].contains(word)
                && rest.first().is_some_and(|key| keys.contains(key))
        })
    }

    fn hushes(&self) -> u64 {
        self.hushes.load(Ordering::Relaxed)
    }

    /// Silences Dex, but lets it go on with its work.
    fn hush(&self) {
        self.hushes.fetch_add(1, Ordering::Relaxed);
        if let Some(Session { speaker: Some(speaker), .. }) = self.session() {
            speaker.silence();
        }
    }

    /// The kill switch: callable from any thread, never waits.
    fn stop_now(&self) {
        // Even if the message never arrives, the agent's actions are already stale.
        self.kill.trigger();
        self.listening.end_any();
        self.fall_silent(ClientMessage::Cancel);
    }

    /// Stops because the user said so. The agent knows, and gets back what to do instead.
    ///
    /// Does nothing if everything since `asked` was stopped already, because then nothing may
    /// start again either. If Dex listens to the Mac, the agent has ended that before, or goes on with it
    /// for a question about it.
    fn stop_for(&self, then: Option<String>, asked: Generation) {
        if let Some(generation) = self.kill.renew(asked) {
            self.fall_silent(ClientMessage::Stopped { generation, then });
        }
    }

    fn fall_silent(&self, message: ClientMessage) {
        self.hush();
        let Some(session) = self.session() else { return };
        if let Some(desktop) = &session.desktop {
            desktop.forget();
        }
        self.bus.publish(Event::Killed);
        session.runtime.spawn(async move {
            let _ = session.uplink.send(Uplink::Message(message)).await;
        });
    }
}

/// Runs Dex.
#[derive(Debug, Default)]
pub struct Engine {
    shared: Arc<Shared>,
    /// What Dex draws on the screen, so that none of it counts as a change.
    drawings: Arc<watch::Sender<Drawings>>,
    /// The session the user asked for last. Cancelled once it is over, or not wanted any more
    /// before it even started.
    wanted: Mutex<Option<CancellationToken>>,
    /// Held while a session starts, so that two of them cannot start at once. Holds the clean-up
    /// of the previous one, which has to be done first.
    cleanup: tokio::sync::Mutex<Option<JoinHandle<()>>>,
    /// The languages that Dex can hear without a server.
    packs: Option<Arc<Packs>>,
}

impl Engine {
    /// Prepares Dex, with these languages.
    #[must_use]
    pub fn new(packs: Arc<Packs>) -> Self {
        Self { packs: Some(packs), ..Self::default() }
    }

    /// Returns the bus that carries everything worth showing.
    #[must_use]
    pub fn bus(&self) -> &EventBus {
        &self.shared.bus
    }

    /// Returns the display that Dex works on, or `None` for the main one.
    #[must_use]
    pub fn display(&self) -> Option<DisplayId> {
        *self.shared.display.borrow()
    }

    /// Returns whether a session is running.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.shared.session().is_some()
    }

    /// Returns whether a session is running or about to.
    #[must_use]
    pub fn is_wanted(&self) -> bool {
        let wanted = self.wanted.lock().unwrap_or_else(PoisonError::into_inner);
        wanted.as_ref().is_some_and(|ended| !ended.is_cancelled())
    }

    /// Starts a session, replacing any that is running or starting.
    ///
    /// Missing permissions and devices do not stop it. Dex reports them as problems and
    /// carries on with what is left: it can always be typed to and always show captions.
    ///
    /// # Errors
    ///
    /// Fails if the settings are incomplete or the agent cannot be reached, and returns
    /// [`StartError::Stopped`] if [`Self::stop`] or another start came in between.
    pub async fn start(&self, settings: &Settings, keys: &Keys) -> Result<(), StartError> {
        let ended = CancellationToken::new();
        self.want(Some(ended.clone()));
        let mut cleanup = self.cleanup.lock().await;
        if let Some(previous) = cleanup.take() {
            // Its last events must not arrive after the first ones of the new session.
            let _ = previous.await;
        }
        let started = tokio::select! {
            biased;
            () = ended.cancelled() => Err(StartError::Stopped),
            started = self.begin(settings, keys, ended.clone()) => started,
        };
        match started {
            Ok(session) => {
                *cleanup = Some(session);
                Ok(())
            }
            Err(error) => {
                ended.cancel();
                Err(error)
            }
        }
    }

    /// Ends whatever session was wanted before.
    fn want(&self, session: Option<CancellationToken>) {
        self.shared.kill.trigger();
        let mut wanted = self.wanted.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(previous) = std::mem::replace(&mut *wanted, session) {
            previous.cancel();
        }
    }

    async fn begin(
        &self,
        settings: &Settings,
        keys: &Keys,
        ended: CancellationToken,
    ) -> Result<JoinHandle<()>, StartError> {
        settings.validate()?;
        let mut loops = JoinSet::new();
        let end = match &settings.connection {
            Connection::Local => {
                let agent = agent(settings, keys, self.packs.as_deref())?;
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
        let session = self.connect(settings, end, loops, ended).await;
        info!(remote = settings.connection != Connection::Local, "session started");
        Ok(session)
    }

    /// Ends the session, even if it is still starting. Does nothing if there is none.
    pub fn stop(&self) {
        self.want(None);
    }

    /// Cancels everything Dex is saying or doing, but keeps the session.
    ///
    /// Safe to call from any thread.
    pub fn stop_now(&self) {
        self.shared.stop_now();
    }

    /// Goes to the display that the user works on. While Dex rests it does not notice when that is
    /// another one. Gives up soon if the hands are busy, and does nothing without a session.
    pub async fn come_here(&self) {
        let Some(desktop) = self.shared.session().and_then(|session| session.desktop) else {
            return;
        };
        if let Ok(Some(display)) = tokio::time::timeout(COMING, desktop.at_work()).await {
            self.shared.follow(display);
        }
    }

    /// Sends a typed request, which is done after everything asked before it. Returns `false` if
    /// no session is running.
    pub async fn ask(&self, text: String) -> bool {
        let Some(session) = self.shared.session() else { return false };
        self.shared.hush();
        let generation = self.shared.kill.generation();
        let message = ClientMessage::Text { text, generation };
        session.uplink.send(Uplink::Message(message)).await.is_ok()
    }

    /// Tells the agent that there is somebody who answers [`Event::Lookup`] with
    /// [`Self::answer`]. Holds from the next session on.
    pub fn offer_answers(&self) {
        self.shared.lookups.offer();
    }

    /// Answers a [`Event::Lookup`] with what Dex is to say, or with `None` if it is nothing that
    /// can be worked out.
    pub fn answer(&self, id: ActionId, say: Option<String>) {
        self.shared.lookups.answer(id, say);
    }

    /// Approves or rejects the action the user is being asked about.
    ///
    /// Returns `false` if that question is no longer open.
    pub fn resolve(&self, id: ActionId, approve: bool) -> bool {
        self.shared.approvals.resolve(id, approve)
    }

    /// Tells screen capture that an answer covers the screen, or that it is gone. Until then there
    /// are no pictures, and whoever needs one waits for the first without it. An agent somewhere else
    /// can't do that: it never hears that there is none, so it gets them as they are.
    pub fn set_card(&self, shows: bool) {
        let shows = shows && !self.shared.session().is_some_and(|session| session.is_remote);
        self.drawings.send_modify(|drawings| {
            // If nobody says that it is gone, Dex is not blind forever.
            drawings.card = shows.then(|| std::time::Instant::now() + CARD);
        });
    }

    /// Tells screen capture which part of the screen the notch covers.
    pub fn set_notch(&self, area: Option<Rect>) {
        self.drawings.send_modify(|drawings| drawings.notch = area);
    }

    /// Starts every loop on the desktop's side, and returns the task that ends them.
    async fn connect(
        &self,
        settings: &Settings,
        end: DesktopEnd,
        mut loops: JoinSet<()>,
        ended: CancellationToken,
    ) -> JoinHandle<()> {
        let shared = &self.shared;
        let (problems, reported) = mpsc::unbounded_channel();
        let problems = Problems(problems);
        let DesktopEnd { uplink, screen, messages, speech } = end;
        let remote = settings.connection != Connection::Local;
        // The scripted demo looks at nothing, so it does not get to see anything.
        let sees = remote || settings.model.is_some();
        // A remote agent brings its own speech recognition.
        let hears = remote || settings.transcriber.is_some();
        let speaks = settings.voice != VoiceSetting::Silent;

        let (voice_tx, voice_rx) = mpsc::channel(64);
        let start = match settings.listening {
            Listening::ByName => Start::Possible,
            Listening::Always => Start::Certain,
        };
        let audio = if hears || speaks {
            open_audio(hears.then_some((voice_tx, start)), &problems).await
        } else {
            None
        };
        let speaker = audio.as_ref().map(|audio| audio.speaker.clone());
        let (state, shown) = watch::channel(AgentState::Idle);
        if hears && speaker.is_some() {
            let listening = settings.listening;
            loops.spawn(hear(
                Arc::clone(shared),
                voice_rx,
                uplink.clone(),
                listening,
                shown.clone(),
            ));
        }

        let (rest, awake) = watch::channel(true);
        // A remote agent does not notice that there is no picture any more, only that it is late.
        if !remote {
            loops.spawn(doze(shown, rest));
        }
        let glance = Glance::default();
        let capture = if sees {
            self.watch_screen(&screen, awake.clone(), glance.clone(), &problems)
        } else {
            None
        };
        // Simple requests need no model, so they work without one. But only somebody who has one
        // has to know what does not work.
        let manner = Manner {
            speed: settings.pointer,
            // It could not tell which display a picture shows.
            only_main: remote,
        };
        let lookout = self.lookout(glance, uplink.clone(), &mut loops);
        let desktop =
            self.open_desktop(settings.control, manner, lookout, sees.then_some(&problems));
        if let Some(desktop) = &desktop {
            // The notch begins where the user works.
            if let Ok(display) = desktop.face(None).await {
                shared.work_on(display);
            }
            let abilities = abilities(settings, shared.lookups.are_offered());
            loops.spawn(announce(desktop.clone(), abilities, uplink.clone()));
            if sees {
                let screen = screen.subscribe();
                loops.spawn(describe(
                    Arc::clone(shared),
                    desktop.clone(),
                    uplink.clone(),
                    screen,
                    awake,
                ));
            }
        }
        let (acts, acts_rx) = mpsc::channel(16);
        let rules =
            Rules { mode: settings.control, commands: settings.commands, ..Rules::default() };
        loops.spawn(actuate(Arc::clone(shared), rules, desktop.clone(), acts_rx, uplink.clone()));

        let voice = voice_for(&settings.voice, speaker.as_ref(), shared, &mut loops);
        let killer = Arc::clone(shared);
        let overrides = watch_overrides(move || killer.stop_now());

        let session = Session {
            runtime: Handle::current(),
            uplink,
            speaker: speaker.clone(),
            desktop,
            is_remote: remote,
            ended: ended.clone(),
        };
        *shared.session.lock().unwrap_or_else(PoisonError::into_inner) = Some(session);
        shared.bus.publish(Event::Session { active: true });
        // Only now, because a new session clears what the last one complained about.
        loops.spawn(pass_on(reported, shared.bus.clone()));

        let downlink = Downlink { shared: Arc::clone(shared), acts, state, speaker, voice };
        let shared = Arc::clone(shared);
        tokio::spawn(async move {
            // Dropping these closes the devices.
            let _devices = (audio, capture, overrides, screen);
            tokio::select! {
                () = ended.cancelled() => {}
                () = downlink.run(messages, speech) => {}
            }
            ended.cancel();
            // If the agent is gone, nobody else stops what Dex is typing right now.
            shared.kill.trigger();
            loops.shutdown().await;
            shared.bus.publish(Event::State { state: AgentState::Idle });
            shared.bus.publish(Event::Session { active: false });
            info!("session ended");
        })
    }

    fn watch_screen(
        &self,
        sink: &watch::Sender<Option<Frame>>,
        awake: watch::Receiver<bool>,
        glance: Glance,
        problems: &Problems,
    ) -> Option<ScreenCapture> {
        let later = problems.clone();
        let on_failure = move |error| later.report(&error);
        let (drawings, display) = (self.drawings.subscribe(), self.shared.display.subscribe());
        ScreenCapture::start(sink.clone(), drawings, awake, display, glance, on_failure)
            .inspect_err(|error| problems.report(error))
            .ok()
    }

    /// Returns what the hands need if something scrolls by itself.
    fn lookout(
        &self,
        glance: Glance,
        uplink: mpsc::Sender<Uplink>,
        loops: &mut JoinSet<()>,
    ) -> Lookout {
        let bus = self.shared.bus.clone();
        let (motions, moved) = mpsc::unbounded_channel();
        loops.spawn(report(moved, uplink));
        Lookout {
            on_motion: Box::new(move |motion, note| {
                bus.publish(Event::Scrolls { motion });
                if let Some(note) = note {
                    let (speaker, delta) = (Who::Agent, note.to_owned());
                    bus.publish(Event::Caption(Caption { speaker, delta, done: true }));
                }
                // Fails only once the session is over.
                let _ = motions.send(motion);
            }),
            glance: Box::new(move |display, area| glance.at(display, area)),
        }
    }

    fn open_desktop(
        &self,
        mode: ControlMode,
        manner: Manner,
        lookout: Lookout,
        problems: Option<&Problems>,
    ) -> Option<Desktop> {
        let (bus, drawings) = (self.shared.bus.clone(), Arc::clone(&self.drawings));
        let mark = Mutex::new(None);
        let on_cue = move |cue| {
            bus.publish(Event::Hands { cue });
            let mut mark = mark.lock().unwrap_or_else(PoisonError::into_inner);
            *mark = marked(*mark, cue, Instant::now());
            let hands = mark.map(|Mark { area, until, .. }| (area, until));
            drawings.send_modify(|drawn| drawn.hands = hands);
        };
        match Desktop::open(self.shared.kill.clone(), manner, on_cue, lookout) {
            Ok(desktop) => Some(desktop),
            // Pointing works without the permission, so there is nothing to complain about.
            Err(_) if mode == ControlMode::Guide => None,
            Err(error) => {
                if let Some(problems) = problems {
                    problems.report(&error);
                }
                None
            }
        }
    }
}

/// Prepares the voice that the user chose.
fn voice_for(
    setting: &VoiceSetting,
    speaker: Option<&Speaker>,
    shared: &Arc<Shared>,
    loops: &mut JoinSet<()>,
) -> Voice {
    match (setting, speaker) {
        (VoiceSetting::System, Some(speaker)) => {
            let (narrator, work) = Narrator::new(Arc::clone(shared), speaker.clone());
            loops.spawn(work);
            Voice::Narrated(narrator)
        }
        (VoiceSetting::Server { .. }, _) => Voice::Received,
        _ => Voice::None,
    }
}

/// Where the overlay marks the work of Dex's hands.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Mark {
    /// Everywhere the mark may be right now, which is the whole way while the pointer glides.
    area: Rect,
    /// Where it ends up.
    end: Rect,
    /// When it is gone.
    until: Instant,
}

fn marked(before: Option<Mark>, cue: Cue, now: Instant) -> Option<Mark> {
    let before = before.filter(|mark| now < mark.until);
    // The last mark may still be fading out where it was.
    let begin = |way: Rect, end: Rect| {
        let area = before.map_or(way, |mark| mark.area.around(way));
        Some(Mark { area, end, until: now + WHILE_BUSY })
    };
    match cue {
        Cue::Glide { from, to, .. } => begin(
            Rect::between(from, to).grown(MARK.0, MARK.1),
            Rect::between(to, to).grown(MARK.0, MARK.1),
        ),
        Cue::Typing { area: Some(field) } => {
            let field = field.grown(FIELD_MARK.0, FIELD_MARK.1);
            begin(field, field)
        }
        Cue::Typing { area: None } => before,
        // The pointer has arrived.
        Cue::Press => before.map(|mark| Mark { area: mark.end, ..mark }),
        // A shortcut has no mark, and must not bring back an old one.
        Cue::Rest => {
            before.map(|mark| Mark { area: mark.end, until: mark.until.min(now + FADE), ..mark })
        }
    }
}

/// What does not work but does not keep a session from starting either.
#[derive(Debug, Clone)]
struct Problems(mpsc::UnboundedSender<String>);

impl Problems {
    fn report(&self, problem: &dyn std::error::Error) {
        warn!(%problem);
        // Nobody listens any more once the session is over.
        let _ = self.0.send(problem.to_string());
    }
}

async fn open_audio(
    heard: Option<(mpsc::Sender<Heard>, Start)>,
    problems: &Problems,
) -> Option<Audio> {
    // Opening a device can block until the user answers the permission prompt.
    let opened = tokio::task::spawn_blocking(move || audio::open(heard)).await;
    match opened {
        Ok(Ok(audio)) => Some(audio),
        Ok(Err(error)) => {
            problems.report(&error);
            None
        }
        Err(error) => {
            problems.report(&error);
            None
        }
    }
}

/// Builds the agent that runs inside the app.
fn agent(settings: &Settings, keys: &Keys, packs: Option<&Packs>) -> Result<Agent, StartError> {
    Ok(Agent {
        model: match &settings.model {
            Some(choice) => Model::new(choice, keys.get(&choice.key_slot()?))?,
            None => Model::Demo,
        },
        ears: match &settings.transcriber {
            Some(Transcriber::Server { base_url, model }) => {
                Some(Ears::new(base_url, model, key_for(keys, base_url)?))
            }
            Some(hears @ Transcriber::BuiltIn { .. }) => {
                let tongue = hears.tongue().ok_or(InvalidSettings::UnknownLanguage)?;
                let packs = packs.filter(|packs| packs.has(tongue));
                let packs = packs.ok_or(StartError::MissingLanguage(tongue.name))?;
                Some(BuiltIn::new(packs.file(tongue), VOICE_MODEL, tongue.code).into())
            }
            None => None,
        },
        mouth: match &settings.voice {
            VoiceSetting::Server { base_url, model, voice } => {
                Some(Mouth::new(base_url, model, voice, key_for(keys, base_url)?))
            }
            VoiceSetting::Silent | VoiceSetting::System => None,
        },
    })
}

/// Returns the key that was entered for a server. None of the others may go there.
fn key_for(keys: &Keys, url: &str) -> Result<Option<SecretString>, InvalidSettings> {
    Ok(keys.get(&KeySlot::for_url(url)?).cloned())
}

/// Forwards speech to the agent, and tells it which of it is meant for Dex.
async fn hear(
    shared: Arc<Shared>,
    mut heard: mpsc::Receiver<Heard>,
    uplink: mpsc::Sender<Uplink>,
    listening: Listening,
    mut state: watch::Receiver<AgentState>,
) {
    let mut follow_up = FollowUp::default();
    loop {
        let event = tokio::select! {
            event = heard.recv() => event,
            Ok(()) = state.changed(), if listening == Listening::ByName => {
                let now = *state.borrow_and_update();
                let was_open = follow_up.is_open();
                let asks = shared.asks.load(Ordering::Relaxed);
                follow_up.follow(now, shared.kill.generation(), asks);
                // Showing that no name is needed would be wrong while a song plays.
                if follow_up.is_open() && others_are_heard().await {
                    follow_up.close();
                }
                if follow_up.is_open() != was_open {
                    shared.bus.publish(Event::FollowUp { open: follow_up.is_open() });
                }
                continue;
            }
            () = follow_up.expired() => {
                follow_up.close();
                shared.bus.publish(Event::FollowUp { open: false });
                continue;
            }
        };
        let message = match event {
            None => return,
            Some(Heard::Started) if listening == Listening::Always => {
                if let Some(desktop) = shared.session().and_then(|session| session.desktop) {
                    desktop.interrupt();
                }
                let generation = shared.kill.trigger();
                shared.hush();
                if *state.borrow() != AgentState::Idle {
                    shared.bus.publish(Event::BargeIn);
                }
                let attention = Attention::Everything;
                Uplink::Message(ClientMessage::SpeechStarted { generation, attention })
            }
            Some(Heard::Started) => {
                let attention = if others_are_heard().await {
                    Attention::OnlyName
                } else if follow_up.is_open() {
                    // It stays open, because this may be no more than a noise.
                    Attention::FollowUp
                } else {
                    Attention::Name
                };
                let generation = shared.kill.generation();
                Uplink::Message(ClientMessage::SpeechStarted { generation, attention })
            }
            Some(Heard::Speech(chunk)) => Uplink::Audio(chunk),
            Some(Heard::Paused) => Uplink::Message(ClientMessage::SpeechPaused),
            Some(Heard::Resumed) => Uplink::Message(ClientMessage::SpeechResumed),
            Some(Heard::Ended) => Uplink::Message(ClientMessage::SpeechEnded),
        };
        if uplink.send(message).await.is_err() {
            return;
        }
    }
}

/// Returns whether what other applications play can be taken for somebody who speaks: they play, and
/// Dex can't take it out of what it hears.
async fn others_are_heard() -> bool {
    others_play().await
        && tokio::task::spawn_blocking(|| permissions::sound() != permissions::Access::Allowed)
            .await
            .unwrap_or(true)
}

async fn others_play() -> bool {
    // If the task fails, a name too many is better than a song that gives orders.
    tokio::task::spawn_blocking(|| playback::others_play().unwrap_or(false)).await.unwrap_or(true)
}

/// Tells the agent what scrolls by itself.
async fn report(mut moved: mpsc::UnboundedReceiver<Option<Motion>>, uplink: mpsc::Sender<Uplink>) {
    while let Some(motion) = moved.recv().await {
        let message = ClientMessage::Scrolls { motion };
        if uplink.send(Uplink::Message(message)).await.is_err() {
            return;
        }
    }
}

/// Shows the user what does not work.
async fn pass_on(mut reported: mpsc::UnboundedReceiver<String>, bus: EventBus) {
    while let Some(message) = reported.recv().await {
        bus.publish(Event::Problem { message });
    }
}

/// Returns what the agent may count on, apart from the applications.
fn abilities(settings: &Settings, answers: bool) -> Abilities {
    Abilities {
        apps: Vec::new(),
        answers,
        commands: settings.commands && settings.control != ControlMode::Guide,
        free: settings.control == ControlMode::FullControl,
    }
}

/// Tells the agent what is installed, and what comes and goes.
async fn announce(desktop: Desktop, mut abilities: Abilities, uplink: mpsc::Sender<Uplink>) {
    let mut is_known = false;
    loop {
        let apps = within(MAX_APPS_BYTES, desktop.apps().await);
        if !is_known || abilities.apps != apps {
            is_known = true;
            abilities.apps = apps;
            let message = ClientMessage::Abilities(abilities.clone());
            if uplink.send(Uplink::Message(message)).await.is_err() {
                return;
            }
        }
        tokio::time::sleep(APPS_PAUSE).await;
    }
}

/// Returns the first of `names` that fit into so many bytes.
fn within(bytes: usize, mut names: Vec<String>) -> Vec<String> {
    let mut room = bytes;
    names.retain(|name| {
        room = room.saturating_sub(name.len());
        room > 0
    });
    names
}

/// The moment after Dex has asked something, when the user can answer without its name.
///
/// After anything else Dex goes back to rest. Whoever is in the room talks to each other then, and
/// each sentence would become a task.
#[derive(Debug, Default)]
struct FollowUp {
    /// The generation in which Dex began to work, while it does.
    working: Option<Generation>,
    until: Option<tokio::time::Instant>,
    /// The generation in which it asked.
    asked: Generation,
}

impl FollowUp {
    fn follow(&mut self, state: AgentState, generation: Generation, asks: bool) {
        match state {
            AgentState::Thinking | AgentState::Speaking => {
                self.working.get_or_insert(generation);
                self.until = None;
            }
            // A chair that was moved sounds like speech at first.
            AgentState::Listening => {}
            // Whoever stopped Dex wants it to be quiet.
            AgentState::Idle => {
                if self.working.take() == Some(generation) && asks {
                    self.until = Some(tokio::time::Instant::now() + FOLLOW_UP);
                    self.asked = generation;
                } else if self.asked != generation {
                    self.until = None;
                }
            }
        }
    }

    const fn is_open(&self) -> bool {
        self.until.is_some()
    }

    const fn close(&mut self) {
        self.until = None;
    }

    /// Completes when the moment has passed.
    async fn expired(&self) {
        match self.until {
            Some(until) => tokio::time::sleep_until(until).await,
            None => std::future::pending().await,
        }
    }
}

/// Lets Dex look at the screen while it is needed, and a little longer. Nothing sees the screen
/// while Dex is idle.
async fn doze(mut state: watch::Receiver<AgentState>, awake: watch::Sender<bool>) {
    loop {
        if *state.borrow_and_update() != AgentState::Idle {
            awake.send_replace(true);
        } else if let Ok(changed) = tokio::time::timeout(REST_AFTER, state.changed()).await {
            if changed.is_err() {
                return;
            }
            continue;
        } else {
            awake.send_replace(false);
        }
        if state.changed().await.is_err() {
            return;
        }
    }
}

/// Tells the agent which application is in front and what is in it, whenever that changes.
async fn describe(
    shared: Arc<Shared>,
    desktop: Desktop,
    uplink: mpsc::Sender<Uplink>,
    mut screen: watch::Receiver<Option<Frame>>,
    mut awake: watch::Receiver<bool>,
) {
    let mut last = None;
    let mut moved = false;
    loop {
        if !*awake.borrow_and_update() {
            // Everything will be somewhere else by the time anyone wants to know.
            let nothing = ClientMessage::Context(DesktopContext::default());
            last = None;
            if uplink.send(Uplink::Message(nothing)).await.is_err()
                || awake.wait_for(|awake| *awake).await.is_err()
            {
                return;
            }
        }
        let (now, is_playing) = tokio::join!(desktop.context(), others_play());
        let now = DesktopContext { is_playing, ..now };
        // Before the agent hears of it, so that the pictures of the last display are gone.
        if let Some(display) = now.display {
            shared.follow(display);
        }
        // After a change the agent waits for a new description, even if it says the same.
        if moved || last.as_ref() != Some(&now) {
            let message = ClientMessage::Context(now.clone());
            if uplink.send(Uplink::Message(message)).await.is_err() {
                return;
            }
            last = Some(now);
        }
        tokio::time::sleep(CONTEXT_PAUSE).await;
        // A changed screen is a good moment to look again. So is the timeout.
        moved =
            matches!(tokio::time::timeout(CONTEXT_PATIENCE, screen.changed()).await, Ok(Ok(())));
    }
}

#[cfg(test)]
mod tests {
    use dex_core::event::AgentMessage;
    use dex_core::settings::{ModelChoice, Pace, Provider};
    use dex_core::tongue::Tongue;

    use super::*;

    fn silent() -> Settings {
        Settings { voice: VoiceSetting::Silent, ..Settings::default() }
    }

    #[tokio::test]
    async fn nobody_talks_to_a_dex_that_has_not_got_their_language() {
        let folder = tempfile::tempdir().unwrap();
        let packs = Arc::new(Packs::new(folder.path().to_owned()));
        let hears = |language: &str| {
            let transcriber = Some(Transcriber::BuiltIn { language: language.into() });
            Settings { transcriber, ..silent() }
        };
        let agent = |language: &str| agent(&hears(language), &Keys::default(), Some(&*packs));
        assert!(matches!(agent("hi"), Err(StartError::MissingLanguage("Hindi"))));
        assert!(matches!(agent("xx"), Err(StartError::Settings(InvalidSettings::UnknownLanguage))));
        std::fs::write(packs.file(Tongue::find("hi").unwrap()), "").unwrap();
        assert!(agent("hi").unwrap().ears.is_some());

        let engine = Engine::new(Arc::clone(&packs));
        let error = engine.start(&hears("en"), &Keys::default()).await.unwrap_err();
        assert!(error.to_string().contains("English"), "{error}");
        assert!(!engine.is_active());
    }

    #[tokio::test(start_paused = true)]
    async fn the_demo_runs_from_request_to_idle() {
        let engine = Engine::default();
        assert!(!engine.ask("hello".into()).await, "no session yet");
        let mut events = engine.bus().subscribe();
        engine.start(&silent(), &Keys::new()).await.unwrap();
        assert!(engine.ask("where is it?".into()).await);

        let (mut said, mut states, mut actions) = (String::new(), Vec::new(), Vec::new());
        while states.last() != Some(&AgentState::Idle) {
            match events.recv().await.unwrap() {
                Event::Caption(Caption { speaker: Who::Agent, delta, .. }) => said += &delta,
                Event::State { state } => states.push(state),
                Event::Problem { message } => panic!("{message}"),
                Event::Action(record) => actions.push(record),
                _ => {}
            }
        }
        assert!(said.contains("scripted demo"), "{said}");
        assert!(states.contains(&AgentState::Thinking) && states.contains(&AgentState::Speaking));
        assert_eq!(actions.len(), 2, "one highlight, then cleared: {actions:?}");
    }

    #[test]
    fn a_mark_covers_the_whole_way_and_is_gone_soon_after_the_hands_are_still() {
        let at = |x, y| dex_core::geometry::Point::new(x, y).unwrap();
        let holds = |area: Rect, x: f64| area.x.get() <= x && x <= area.x.get() + area.width.get();
        let start = Instant::now();
        let glide = Cue::Glide { from: at(0.1, 0.5), to: at(0.8, 0.5), millis: 200 };
        let gliding = marked(None, glide, start).unwrap();
        assert!([0.1, 0.4, 0.8].into_iter().all(|x| holds(gliding.area, x)), "{gliding:?}");

        let pressed = marked(Some(gliding), Cue::Press, start).unwrap();
        assert!(holds(pressed.area, 0.8) && !holds(pressed.area, 0.4), "{pressed:?}");
        let rested = marked(Some(pressed), Cue::Rest, start).unwrap();
        assert_eq!((rested.area, rested.until), (pressed.area, start + FADE));
        // Pressing a shortcut later on draws nothing.
        assert_eq!(marked(Some(rested), Cue::Rest, start + 2 * FADE), None);
    }

    #[test]
    fn a_mark_that_still_fades_is_covered_while_the_next_one_shows() {
        let at = |x, y| dex_core::geometry::Point::new(x, y).unwrap();
        let start = Instant::now();
        let glide = Cue::Glide { from: at(0.8, 0.8), to: at(0.8, 0.8), millis: 0 };
        let rested = marked(marked(None, glide, start), Cue::Rest, start);
        let typing = Cue::Typing { area: Some(Rect::between(at(0.1, 0.1), at(0.2, 0.2))) };
        let covers_both = |now| {
            let area = marked(rested, typing, now).unwrap().area;
            area.x.get() < 0.1 && area.x.get() + area.width.get() > 0.8
        };
        assert!(covers_both(start));
        assert!(!covers_both(start + FADE));
    }

    /// Runs `hear` on its own, and returns what the microphone hears, what the notch shows, and
    /// what the agent gets.
    fn listening(
        listening: Listening,
    ) -> (Arc<Shared>, mpsc::Sender<Heard>, watch::Sender<AgentState>, mpsc::Receiver<Uplink>) {
        let shared = Arc::new(Shared::default());
        let (heard, heard_rx) = mpsc::channel(8);
        let (state, shown) = watch::channel(AgentState::Idle);
        let (uplink, agent) = mpsc::channel(8);
        tokio::spawn(hear(Arc::clone(&shared), heard_rx, uplink, listening, shown));
        (shared, heard, state, agent)
    }

    fn attention(message: Option<Uplink>) -> Attention {
        match message {
            Some(Uplink::Message(ClientMessage::SpeechStarted { attention, .. })) => attention,
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn a_voice_only_stops_dex_if_all_of_them_are_meant_for_it() {
        // Whoever runs this may be listening to music.
        let by_name = if others_are_heard().await { Attention::OnlyName } else { Attention::Name };
        for (choice, expected) in
            [(Listening::ByName, by_name), (Listening::Always, Attention::Everything)]
        {
            let (shared, heard, _state, mut agent) = listening(choice);
            let (before, hushes) = (shared.kill.generation(), shared.hushes());
            heard.send(Heard::Started).await.unwrap();
            assert_eq!(attention(agent.recv().await), expected);
            let interrupts = choice == Listening::Always;
            assert_eq!(shared.kill.is_stale(before), interrupts);
            assert_eq!(shared.hushes() != hushes, interrupts);
        }
    }

    #[test]
    fn a_follow_up_is_only_possible_right_after_a_question_that_nobody_stopped() {
        let kill = KillSwitch::default();
        let mut follow_up = FollowUp::default();
        follow_up.follow(AgentState::Listening, kill.generation(), true);
        follow_up.follow(AgentState::Idle, kill.generation(), true);
        assert!(!follow_up.is_open(), "it did nothing");
        for asks in [true, false] {
            for state in [AgentState::Thinking, AgentState::Speaking, AgentState::Idle] {
                assert!(!follow_up.is_open());
                follow_up.follow(state, kill.generation(), asks);
            }
            assert_eq!(follow_up.is_open(), asks);
            follow_up.close();
        }
        follow_up.follow(AgentState::Thinking, kill.generation(), true);
        follow_up.follow(AgentState::Idle, kill.trigger(), true);
        assert!(!follow_up.is_open(), "it was stopped");
    }

    #[test]
    fn a_noise_does_not_use_up_the_time_for_an_answer() {
        let kill = KillSwitch::default();
        let mut follow_up = FollowUp::default();
        let asked = |follow_up: &mut FollowUp| {
            follow_up.follow(AgentState::Thinking, kill.generation(), true);
            follow_up.follow(AgentState::Idle, kill.generation(), true);
        };
        asked(&mut follow_up);
        follow_up.follow(AgentState::Listening, kill.generation(), true);
        follow_up.follow(AgentState::Idle, kill.generation(), true);
        assert!(follow_up.is_open(), "nobody has answered");
        follow_up.follow(AgentState::Thinking, kill.generation(), true);
        assert!(!follow_up.is_open(), "that was the answer");
        asked(&mut follow_up);
        follow_up.follow(AgentState::Idle, kill.trigger(), true);
        assert!(!follow_up.is_open(), "it was told to stop");
    }

    #[test]
    fn a_question_stays_open_until_the_user_speaks() {
        let shared = Shared::default();
        let asks = |speaker, delta: &str| {
            shared.note(&Caption { speaker, delta: delta.into(), done: false });
            shared.asks.load(Ordering::Relaxed)
        };
        assert!(!asks(Who::Agent, "I found two."));
        assert!(asks(Who::Agent, " Which one do you mean?"));
        assert!(asks(Who::Agent, " Just say the colour."), "that is still to be answered");
        assert!(!asks(Who::User, "What time is it?"), "that is up to Dex");
        assert!(!asks(Who::Agent, "It is noon."));
    }

    #[tokio::test(start_paused = true)]
    async fn the_box_answers_instead_of_the_agent() {
        let engine = Engine::default();
        let mut events = engine.bus().subscribe();
        let (desktop, mut agent) = dex_transport::local();
        let ended = CancellationToken::new();
        engine.connect(&silent(), desktop, JoinSet::new(), ended).await;
        let query = Query::Answer { text: "2 + 2".into() };
        for say in [Some("That is 4."), None] {
            let id = ActionId(7);
            let query = AgentMessage::Query { id, query: query.clone() };
            agent.messages.send(query).await.unwrap();
            let asked = Event::Lookup { id, text: "2 + 2".into() };
            while events.recv().await.unwrap() != asked {}
            engine.answer(id, say.map(str::to_owned));
            let finding = say.map_or(Finding::Nothing, |say| Finding::Answer { say: say.into() });
            let found = ClientMessage::Found { id, finding };
            loop {
                if let Uplink::Message(message @ ClientMessage::Found { .. }) =
                    agent.uplink.recv().await.unwrap()
                {
                    assert_eq!(message, found);
                    break;
                }
            }
        }
    }

    #[test]
    fn the_agent_learns_what_it_may_count_on() {
        for control in [ControlMode::Guide, ControlMode::Guarded, ControlMode::FullControl] {
            let settings = Settings { control, commands: true, ..Settings::default() };
            let told = abilities(&settings, true);
            assert_eq!(told.commands, control != ControlMode::Guide);
            assert_eq!(told.free, control == ControlMode::FullControl);
            assert!(told.answers && told.apps.is_empty());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn dex_looks_away_once_it_is_idle() {
        let (state, shown) = watch::channel(AgentState::Idle);
        let (rest, awake) = watch::channel(true);
        tokio::spawn(doze(shown, rest));
        let look = async |millis| {
            tokio::time::sleep(Duration::from_millis(millis)).await;
            *awake.borrow()
        };
        assert!(look(1).await);
        assert!(!look(12_001).await);
        state.send_replace(AgentState::Listening);
        assert!(look(1).await, "as soon as it is called");
        assert!(look(60_000).await, "for as long as it works");
        state.send_replace(AgentState::Idle);
        assert!(look(11_000).await);
        assert!(!look(2_000).await);
    }

    #[tokio::test(start_paused = true)]
    async fn a_typed_request_waits_its_turn_and_a_typed_stop_does_not() {
        let engine = Engine::default();
        let mut events = engine.bus().subscribe();
        engine.start(&silent(), &Keys::new()).await.unwrap();
        let before = engine.shared.kill.generation();
        assert!(engine.ask("one".into()).await && engine.ask("two".into()).await);
        assert!(!engine.shared.kill.is_stale(before));
        assert!(engine.ask("stop, three".into()).await);
        let mut asked = Vec::new();
        while asked.last().is_none_or(|last| last != "three") {
            if let Event::Caption(Caption { speaker: Who::User, delta, .. }) =
                events.recv().await.unwrap()
            {
                asked.push(delta);
            }
        }
        assert!(engine.shared.kill.is_stale(before));
        assert!(!asked.contains(&"two".to_owned()), "{asked:?}");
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

    #[tokio::test(start_paused = true)]
    async fn a_restart_ends_the_old_session_before_it_begins() {
        let engine = Engine::default();
        let mut events = engine.bus().subscribe();
        for _ in 0..3 {
            engine.start(&silent(), &Keys::new()).await.unwrap();
        }
        engine.stop();
        let mut active = Vec::new();
        while active.len() < 6 {
            if let Event::Session { active: now } = events.recv().await.unwrap() {
                active.push(now);
            }
        }
        assert_eq!(active, [true, false, true, false, true, false]);
    }

    #[tokio::test]
    async fn nothing_goes_on_after_the_agent_is_gone() {
        let engine = Engine::default();
        let (desktop, agent) = dex_transport::local();
        let ended = CancellationToken::new();
        let session = engine.connect(&silent(), desktop, JoinSet::new(), ended).await;
        assert!(engine.is_active());
        let running = engine.shared.kill.generation();
        drop(agent);
        session.await.unwrap();
        assert!(engine.shared.kill.is_stale(running), "whatever Dex was typing stops");
        assert!(!engine.is_active());
    }

    #[tokio::test]
    async fn a_session_can_be_stopped_while_it_starts() {
        // A server that takes the connection but never answers.
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}", server.local_addr().unwrap());
        let connection = Connection::Livekit { url, room: "dex".into() };
        let settings = Settings { connection, ..silent() };
        let keys = [KeySlot::LivekitKey, KeySlot::LivekitSecret].map(|slot| (slot, "test".into()));
        let keys = Keys::from(keys);

        let engine = Engine::default();
        let mut events = engine.bus().subscribe();
        let (started, ()) = tokio::join!(engine.start(&settings, &keys), async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert!(engine.is_wanted() && !engine.is_active());
            engine.stop();
        });
        assert!(matches!(started, Err(StartError::Stopped)), "{started:?}");
        assert!(!engine.is_wanted() && !engine.is_active());
        assert!(events.try_recv().is_err(), "nothing was ever running");
    }

    #[test]
    fn a_key_only_goes_to_the_server_it_was_entered_for() {
        let groq = KeySlot::for_url("https://api.groq.com/openai/v1").unwrap();
        let keys = Keys::from([(groq, "groq-key".into()), (KeySlot::Openai, "openai-key".into())]);
        let key = |url| {
            key_for(&keys, url).unwrap().map(|key: SecretString| key.expose_secret().to_owned())
        };
        assert_eq!(key("https://api.groq.com/other").as_deref(), Some("groq-key"));
        assert_eq!(key("https://api.openai.com/v1").as_deref(), Some("openai-key"));
        assert_eq!(key("https://api.groq.com.evil.example/openai/v1"), None);
    }

    #[tokio::test]
    async fn problems_with_settings_are_reported_before_anything_starts() {
        let choice = |provider, model: &str| {
            Some(ModelChoice {
                provider,
                model: model.into(),
                base_url: None,
                pace: Pace::default(),
            })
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
