//! The actuation loop: every action passes the safety gate, one at a time.

use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use dex_actuation::{ActuationError, Desktop};
use dex_core::action::{Action, ActionId, Playback};
use dex_core::command::Output;
use dex_core::event::{ActionRecord, ActionStatus, ClientMessage, Event};
use dex_core::geometry::DisplayId;
use dex_core::kill::Generation;
use dex_core::safety::{Consent, Owner, Rules, Target, Verdict, evaluate, is_unchanged};
use dex_core::terminal::Line;
use dex_core::video;
use dex_perception::playback;
use dex_transport::Uplink;
use tokio::sync::mpsc;
use tokio::time::{Instant, sleep, timeout};

use crate::Shared;
use crate::media::{self, Effect};

/// How long a question stays open. Silence means no.
const PATIENCE: Duration = Duration::from_secs(30);

/// How often a click that needs no approval looks again after its target changed.
const LOOKS: usize = 3;
/// Time for something else to go away, such as a menu that closes.
const NEXT_LOOK: Duration = Duration::from_millis(120);
/// Time for the overlay to get to another display before something is drawn there.
const MOVING: Duration = Duration::from_millis(150);

/// Longest name shown in a question. Some applications use whole documents as a name.
const MAX_LABEL_CHARS: usize = 80;

/// An action on its way to the operating system.
#[derive(Debug)]
pub(crate) struct Act {
    pub(crate) id: ActionId,
    pub(crate) action: Action,
    /// The agent may have been misled by what a command printed.
    pub(crate) after_output: bool,
    pub(crate) generation: Generation,
    /// The display that the positions in the action are on.
    pub(crate) display: Option<DisplayId>,
}

/// What became of an action, and what it printed if it was a command.
type Outcome = (ActionStatus, Option<Output>);

const fn silent(status: ActionStatus) -> Outcome {
    (status, None)
}

/// Whatever carries out actions. Tests replace it.
pub(crate) trait Hands: Send + Sync + 'static {
    /// Turns to a display, or to the one with the focused window. Everything below is about that
    /// one from then on. Returns which it is, if anybody knows.
    fn face(
        &self,
        on: Option<DisplayId>,
    ) -> impl Future<Output = Result<Option<DisplayId>, ActuationError>> + Send;
    /// Fails if nothing like that exists, so that nobody is asked about it.
    fn target_of(
        &self,
        action: &Action,
    ) -> impl Future<Output = Result<Option<Target>, ActuationError>> + Send;
    /// Returns whether another application is sending sound to the speakers, or `None` if nobody
    /// can tell.
    fn is_playing(&self) -> impl Future<Output = Option<bool>> + Send;
    /// Returns whether something plays that a key can pause.
    fn plays_media(&self) -> impl Future<Output = bool> + Send;
    /// Returns whether what plays belongs to the application in front, so that a key there pauses it.
    fn plays_in_front(&self) -> impl Future<Output = bool> + Send;
    /// Returns whether the page in front begins to play without a click.
    fn starts_by_itself(&self) -> impl Future<Output = bool> + Send;
    /// Acts only if `target`, as [`Self::target_of`] returned it, is still what would be hit.
    /// Returns what a command printed.
    fn perform(
        &self,
        action: Action,
        target: Option<Target>,
        consent: Consent,
        generation: Generation,
    ) -> impl Future<Output = Result<Option<Output>, ActuationError>> + Send;
}

/// `None` stands for a missing permission: Dex can still point at things.
impl Hands for Option<Desktop> {
    async fn face(&self, on: Option<DisplayId>) -> Result<Option<DisplayId>, ActuationError> {
        match self {
            Some(desktop) => desktop.face(on).await.map(Some),
            None => Ok(on),
        }
    }

    async fn target_of(&self, action: &Action) -> Result<Option<Target>, ActuationError> {
        match self {
            Some(desktop) => desktop.target_of(action).await,
            None => Ok(None),
        }
    }

    async fn perform(
        &self,
        action: Action,
        target: Option<Target>,
        consent: Consent,
        generation: Generation,
    ) -> Result<Option<Output>, ActuationError> {
        let Some(desktop) = self else { return Err(ActuationError::Denied) };
        desktop.perform(action, target, consent, generation).await
    }

    async fn is_playing(&self) -> Option<bool> {
        tokio::task::spawn_blocking(playback::others_play).await.unwrap_or(None)
    }

    async fn plays_media(&self) -> bool {
        tokio::task::spawn_blocking(playback::players_play).await.unwrap_or(false)
    }

    async fn plays_in_front(&self) -> bool {
        let Some(desktop) = self else { return false };
        let Some(front) = desktop.front().await else { return false };
        tokio::task::spawn_blocking(move || playback::is_playing(&front)).await.unwrap_or(false)
    }

    async fn starts_by_itself(&self) -> bool {
        let Some(desktop) = self else { return false };
        desktop.address().await.is_some_and(|address| video::starts_by_itself(&address))
    }
}

/// Runs actions in order until the agent or the session ends.
pub(crate) async fn actuate<H: Hands>(
    shared: Arc<Shared>,
    rules: Rules<'static>,
    hands: H,
    mut acts: mpsc::Receiver<Act>,
    uplink: mpsc::Sender<Uplink>,
) {
    let (opened, line) = (Mutex::default(), Mutex::default());
    let gate = Gate { shared, rules, hands, opened, line };
    while let Some(act) = acts.recv().await {
        let ((status, output), summary) = gate.handle(&act).await;
        // What a command printed is for the agent alone: the bus leads to windows and the history.
        gate.publish(&act, summary, status.clone());
        // Sent even for stale actions, so the agent never waits for an answer in vain.
        let result = ClientMessage::ActionResult { id: act.id, status, output };
        if uplink.send(Uplink::Message(result)).await.is_err() {
            return;
        }
    }
}

struct Gate<H> {
    shared: Arc<Shared>,
    rules: Rules<'static>,
    hands: H,
    opened: Mutex<Option<Opened>>,
    /// What Dex has typed of a line in a terminal.
    line: Mutex<Line>,
}

/// What Dex last did that can start a video.
#[derive(Debug, Clone, Copy)]
struct Opened {
    at: Instant,
    /// Something played before that, and may be all that plays now.
    over_music: bool,
}

impl<H: Hands> Gate<H> {
    /// Returns what became of the action, and a description that names its target.
    async fn handle(&self, act: &Act) -> (Outcome, String) {
        if self.shared.kill.is_stale(act.generation) {
            return (silent(ActionStatus::Cancelled), act.action.to_string());
        }
        // Otherwise the overlay could go after the focused window, and mark the wrong place.
        let _stay = is_somewhere(&act.action).then(|| self.shared.stay());
        if is_somewhere(&act.action) {
            match self.hands.face(act.display).await {
                Ok(Some(display)) if self.shared.work_on(display) => {
                    tokio::time::sleep(MOVING).await;
                }
                Ok(_) => {}
                Err(error) => {
                    let status = ActionStatus::Failed { message: error.to_string() };
                    return (silent(status), act.action.to_string());
                }
            }
        }
        if act.action.is_visual() {
            // The overlay draws it when it sees the event.
            return (silent(ActionStatus::Done), act.action.to_string());
        }
        let mut looks = 1;
        loop {
            let target = match self.hands.target_of(&act.action).await {
                Ok(target) => target,
                Err(error) => {
                    let status = ActionStatus::Failed { message: error.to_string() };
                    return (silent(status), act.action.to_string());
                }
            };
            let summary = summarize(&act.action, target.as_ref());
            let outcome = if is_expected(&act.action, target.as_ref()) {
                self.run(act, target, &summary).await
            } else {
                tokio::time::sleep(NEXT_LOOK).await;
                None
            };
            match outcome {
                // Pages often change under the pointer, and nothing was pressed yet.
                None if looks < LOOKS => looks += 1,
                None => {
                    let message = ActuationError::Changed.to_string();
                    return (silent(ActionStatus::Failed { message }), summary);
                }
                Some(outcome) => return (outcome, summary),
            }
        }
    }

    /// Returns `None` if a click hit nothing because its target had changed, and the gate may
    /// judge the new one. An approval never carries over, so after one there is no such chance.
    async fn run(&self, act: &Act, target: Option<Target>, summary: &str) -> Option<Outcome> {
        let mut consent = Consent::Rules;
        let said = self.shared.said();
        let line = self.line.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let rules =
            Rules { after_output: act.after_output, said: &said, line: Some(&line), ..self.rules };
        match evaluate(&act.action, target.as_ref(), rules) {
            Verdict::Allow => {}
            Verdict::Deny(reason) => {
                let message = reason.to_string();
                return Some(silent(ActionStatus::Denied { message, asked: false }));
            }
            Verdict::Confirm(reason) => {
                self.publish(act, summary.to_owned(), ActionStatus::AwaitingApproval { reason });
                if let Err(refusal) = self.ask(act).await {
                    return Some(silent(refusal));
                }
                // The approval was for what was there when Dex asked.
                let now = self.hands.target_of(&act.action).await;
                if !now.is_ok_and(|now| is_unchanged(target.as_ref(), now.as_ref())) {
                    let message = "the screen changed while waiting for approval".to_owned();
                    return Some(silent(ActionStatus::Denied { message, asked: true }));
                }
                consent = Consent::User;
            }
        }
        if let Some(status) = self.spare(act, target.as_ref(), consent).await {
            return Some(silent(status));
        }
        self.publish(act, summary.to_owned(), ActionStatus::Running);
        if media::opens(&act.action) {
            let mut over_music = self.hands.is_playing().await == Some(true);
            if over_music && matches!(act.action, Action::PlayVideo { .. }) {
                over_music = !self.make_room(act, consent).await;
            }
            let opened = Opened { at: Instant::now(), over_music };
            *self.opened.lock().unwrap_or_else(PoisonError::into_inner) = Some(opened);
        }
        if target.as_ref().is_some_and(|target| target.owner == Owner::Terminal) {
            // Before it happens: if it stops halfway, some of it is there.
            self.line.lock().unwrap_or_else(PoisonError::into_inner).note(&act.action, &said);
        }
        let done = self.hands.perform(act.action.clone(), target, consent, act.generation).await;
        Some(silent(match done {
            // The agent can do something with the beginning of it.
            Ok(Some(output)) if output.code.is_none() => {
                let message = "it took too long, so Dex stopped it".to_owned();
                return Some((ActionStatus::Failed { message }, Some(output)));
            }
            Ok(output) => return Some((ActionStatus::Done, output)),
            Err(ActuationError::Changed)
                if consent == Consent::Rules && matches!(act.action, Action::Click { .. }) =>
            {
                return None;
            }
            Err(ActuationError::Cancelled) => ActionStatus::Cancelled,
            Err(ActuationError::TakenOver) => {
                self.shared.stop_now();
                ActionStatus::Cancelled
            }
            Err(error) => ActionStatus::Failed { message: error.to_string() },
        }))
    }

    /// Pauses what plays, because whoever asks for another song does not want to hear two at once.
    /// Returns whether it did.
    async fn make_room(&self, act: &Act, consent: Consent) -> bool {
        let pause = Action::Playback { to: Playback::Pause };
        let is_allowed =
            consent == Consent::User || evaluate(&pause, None, self.rules) == Verdict::Allow;
        is_allowed
            && self.hands.plays_media().await
            && self.hands.perform(pause, None, consent, act.generation).await.is_ok()
    }

    /// Returns what became of an action that would pause what has just begun, or change nothing.
    /// `None` means that it is worth doing.
    async fn spare(
        &self,
        act: &Act,
        target: Option<&Target>,
        consent: Consent,
    ) -> Option<ActionStatus> {
        let effect = Effect::of(&act.action, target)?;
        let mut playing = self.hands.is_playing().await;
        if effect == Effect::Stops {
            // There is only one key for both, which would start the music where there is none.
            return (playing == Some(false)).then_some(ActionStatus::Done);
        }
        let opened = *self.opened.lock().unwrap_or_else(PoisonError::into_inner);
        let is_since = |time| opened.is_some_and(|opened| opened.at.elapsed() < time);
        if playing != Some(true) && is_since(media::LOADING) && self.hands.starts_by_itself().await
        {
            while playing != Some(true) && is_since(media::LOADING) {
                tokio::select! {
                    () = self.shared.kill.cancelled(act.generation) => {
                        return Some(ActionStatus::Cancelled);
                    }
                    () = sleep(media::POLL) => playing = self.hands.is_playing().await,
                }
            }
            // Where nobody can tell, it most likely does.
            playing = playing.or(Some(true));
        }
        match effect {
            Effect::Starts if playing == Some(true) => Some(ActionStatus::Done),
            // The user has seen what this one is.
            Effect::Toggles if consent == Consent::User => None,
            // Whoever names the key wants just that.
            Effect::Toggles
                if matches!(act.action, Action::Hotkey { .. })
                    && self.shared.wants_pressed(media::KEYS) =>
            {
                None
            }
            Effect::Toggles if playing == Some(true) && is_since(media::JUST_BEGUN) => {
                // In another application it does something else. So it does with music in the
                // background, most likely.
                let is_about_it = self.hands.plays_in_front().await
                    && (opened.is_some_and(|opened| !opened.over_music)
                        || self.hands.starts_by_itself().await);
                is_about_it
                    .then(|| ActionStatus::Failed { message: media::PLAYS_ALREADY.to_owned() })
            }
            _ => None,
        }
    }

    async fn ask(&self, act: &Act) -> Result<(), ActionStatus> {
        let answer = self.shared.approvals.ask(act.id);
        tokio::select! {
            biased;
            () = self.shared.kill.cancelled(act.generation) => Err(ActionStatus::Cancelled),
            answer = timeout(PATIENCE, answer) => {
                let message = match answer {
                    Ok(Ok(true)) => return Ok(()),
                    Ok(_) => "the user said no".to_owned(),
                    Err(_) => "the user did not answer".to_owned(),
                };
                Err(ActionStatus::Denied { message, asked: true })
            }
        }
    }

    fn publish(&self, act: &Act, summary: String, status: ActionStatus) {
        self.shared.bus.publish(Event::Action(ActionRecord {
            id: act.id,
            action: act.action.clone(),
            summary,
            status,
        }));
    }
}

/// Returns whether an action happens at some place on a display, which the overlay marks.
const fn is_somewhere(action: &Action) -> bool {
    matches!(
        action,
        Action::Annotate { .. }
            | Action::Click { .. }
            | Action::Type { .. }
            | Action::Scroll { .. }
            | Action::AutoScroll { .. }
    )
}

/// Returns whether a click would hit what the agent means. This keeps it from pressing whatever
/// has moved there meanwhile. Whether it may press it is up to the gate.
fn is_expected(action: &Action, target: Option<&Target>) -> bool {
    match (action, target) {
        (Action::Click { name: Some(name), .. }, Some(target)) => target.answers_to(name),
        _ => true,
    }
}

/// Adds what the action would hit, so the user knows what they are approving.
fn summarize(action: &Action, target: Option<&Target>) -> String {
    let label = target.and_then(Target::label).map(|label| {
        let shown: String = label.chars().take(MAX_LABEL_CHARS).collect();
        if shown.len() < label.len() { shown + "\u{2026}" } else { shown }
    });
    match (action, label) {
        (Action::Click { .. }, Some(label)) => format!("{action} \u{201c}{label}\u{201d}"),
        (Action::OpenApp { .. }, Some(label)) => format!("Open \u{201c}{label}\u{201d}"),
        (Action::QuitApp { .. }, Some(label)) => format!("Quit \u{201c}{label}\u{201d}"),
        (Action::Type { .. }, Some(label)) => format!("{action} into \u{201c}{label}\u{201d}"),
        _ => action.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use std::slice;

    use dex_core::action::{Key, MouseButton, Playback};
    use dex_core::command::Command;
    use dex_core::event::{Caption, Speaker};
    use dex_core::geometry::Point;
    use dex_core::safety::{ControlMode, Reason};
    use dex_core::web::WebAddress;
    use tokio::sync::broadcast;

    use super::*;

    /// Records what reached the operating system. `labels` are the names of whatever is
    /// under the pointer, one per look; the last one stays.
    #[derive(Clone, Default)]
    struct FakeHands {
        labels: Arc<Mutex<Vec<&'static str>>>,
        performed: Arc<Mutex<Vec<Action>>>,
        /// How many times the target changes right before a click.
        changes: Arc<Mutex<usize>>,
        faced: Arc<Mutex<Option<DisplayId>>>,
        /// Who let the last action through.
        consent: Arc<Mutex<Option<Consent>>>,
        /// After how many looks something plays. `None` if it never does.
        plays_after: Arc<Mutex<Option<usize>>>,
        /// The page in front has a player.
        is_player: bool,
        /// Whatever plays is people who talk to each other.
        is_call: bool,
        /// Whatever plays is behind something else.
        is_behind: bool,
        /// Whose windows are in front.
        owner: Owner,
    }

    /// A display that has been unplugged.
    const GONE: DisplayId = DisplayId(9);

    #[expect(clippy::unused_async_trait_impl, reason = "the fake answers at once")]
    impl Hands for FakeHands {
        async fn face(&self, on: Option<DisplayId>) -> Result<Option<DisplayId>, ActuationError> {
            if on == Some(GONE) {
                return Err(ActuationError::Changed);
            }
            *self.faced.lock().unwrap() = on;
            Ok(on)
        }

        async fn target_of(&self, action: &Action) -> Result<Option<Target>, ActuationError> {
            if matches!(action, Action::OpenApp { name } if name == "Nonsense") {
                return Err(ActuationError::NoApp { similar: "Notes".into() });
            }
            let mut labels = self.labels.lock().unwrap();
            let label = if labels.len() > 1 { labels.remove(0) } else { labels[0] };
            let names = vec![label.into()];
            Ok(Some(Target { names, owner: self.owner, ..Target::default() }))
        }

        async fn perform(
            &self,
            action: Action,
            target: Option<Target>,
            consent: Consent,
            _: Generation,
        ) -> Result<Option<Output>, ActuationError> {
            let is_media = matches!(action, Action::Playback { .. });
            assert!(target.is_some() || is_media, "knows what was approved");
            *self.consent.lock().unwrap() = Some(consent);
            let mut changes = self.changes.lock().unwrap();
            if *changes > 0 {
                *changes -= 1;
                return Err(ActuationError::Changed);
            }
            let output = matches!(action, Action::RunCommand { .. }).then(|| Output {
                text: "secret".into(),
                code: Some(0),
                held_back: false,
            });
            self.performed.lock().unwrap().push(action);
            Ok(output)
        }

        async fn is_playing(&self) -> Option<bool> {
            let mut looks = self.plays_after.lock().unwrap();
            if let Some(left @ 1..) = &mut *looks {
                *left -= 1;
                return Some(false);
            }
            Some(looks.is_some())
        }

        async fn plays_media(&self) -> bool {
            !self.is_call
        }

        async fn plays_in_front(&self) -> bool {
            !self.is_behind
        }

        async fn starts_by_itself(&self) -> bool {
            self.is_player
        }
    }

    struct Rig {
        shared: Arc<Shared>,
        hands: FakeHands,
        events: broadcast::Receiver<Event>,
        acts: mpsc::Sender<Act>,
        results: mpsc::Receiver<Uplink>,
    }

    impl Rig {
        fn new(labels: &[&'static str]) -> Self {
            Self::with(labels, ControlMode::Guarded.into())
        }

        fn with(labels: &[&'static str], rules: Rules<'static>) -> Self {
            Self::with_hands(labels, rules, FakeHands::default())
        }

        fn with_hands(labels: &[&'static str], rules: Rules<'static>, hands: FakeHands) -> Self {
            let shared = Arc::new(Shared::default());
            let hands = FakeHands { labels: Arc::new(Mutex::new(labels.into())), ..hands };
            let (acts, acts_rx) = mpsc::channel(4);
            let (uplink, results) = mpsc::channel(4);
            let events = shared.bus.subscribe();
            tokio::spawn(actuate(Arc::clone(&shared), rules, hands.clone(), acts_rx, uplink));
            Self { shared, hands, events, acts, results }
        }

        async fn click(&self, id: u64) {
            self.click_on(id, None).await;
        }

        async fn click_on(&self, id: u64, name: Option<&str>) {
            let at = Point::new(0.5, 0.5).unwrap();
            let name = name.map(str::to_owned);
            self.act(
                id,
                Action::Click { at, button: MouseButton::Left, double: false, name, into: false },
            )
            .await;
        }

        async fn act(&self, id: u64, action: Action) {
            self.act_after(false, id, action).await;
        }

        async fn act_after(&self, after_output: bool, id: u64, action: Action) {
            let generation = self.shared.kill.generation();
            let id = ActionId(id);
            let act = Act { id, action, after_output, generation, display: None };
            self.acts.send(act).await.unwrap();
        }

        async fn click_at(&self, id: u64, display: DisplayId) {
            let action = Action::Click {
                at: Point::CENTER,
                button: MouseButton::Left,
                double: false,
                name: None,
                into: false,
            };
            let generation = self.shared.kill.generation();
            let (id, display) = (ActionId(id), Some(display));
            let act = Act { id, action, after_output: false, generation, display };
            self.acts.send(act).await.unwrap();
        }

        async fn question(&mut self) -> (ActionId, ActionRecord, Reason) {
            loop {
                if let Event::Action(record) = self.events.recv().await.unwrap()
                    && let ActionStatus::AwaitingApproval { reason } = record.status
                {
                    return (record.id, record, reason);
                }
            }
        }

        async fn until_asked(&mut self) -> ActionId {
            loop {
                if let Event::Action(ActionRecord {
                    id,
                    summary,
                    status: ActionStatus::AwaitingApproval { .. },
                    ..
                }) = self.events.recv().await.unwrap()
                {
                    assert!(summary.contains("Delete"), "names the target: {summary}");
                    return id;
                }
            }
        }

        async fn result(&mut self) -> ActionStatus {
            match self.results.recv().await.unwrap() {
                Uplink::Message(ClientMessage::ActionResult { status, .. }) => status,
                other => panic!("unexpected {other:?}"),
            }
        }

        fn performed(&self) -> usize {
            self.hands.performed.lock().unwrap().len()
        }
    }

    #[tokio::test(start_paused = true)]
    async fn acts_and_draws_on_the_display_the_model_looked_at() {
        let mut rig = Rig::new(&["Bold"]);
        for id in 1..=2 {
            rig.click_at(id, DisplayId(2)).await;
            assert_eq!(rig.result().await, ActionStatus::Done);
        }
        assert_eq!(*rig.hands.faced.lock().unwrap(), Some(DisplayId(2)));
        assert_eq!(*rig.shared.display.borrow(), Some(DisplayId(2)));
        // The overlay is there first, and only has to move once.
        assert_eq!(rig.events.recv().await.unwrap(), Event::Display { id: DisplayId(2) });
        while let Ok(event) = rig.events.try_recv() {
            assert!(matches!(event, Event::Action(_)), "{event:?}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_overlay_stays_with_an_action_until_it_is_done() {
        let mut rig = Rig::new(&["Delete"]);
        rig.click_at(1, DisplayId(2)).await;
        let id = rig.until_asked().await;
        // The focus is on another display meanwhile.
        rig.shared.follow(DisplayId(1));
        assert_eq!(*rig.shared.display.borrow(), Some(DisplayId(2)));
        assert!(rig.shared.approvals.resolve(id, true));
        assert_eq!(rig.result().await, ActionStatus::Done);
        rig.shared.follow(DisplayId(1));
        assert_eq!(*rig.shared.display.borrow(), Some(DisplayId(1)));
    }

    #[tokio::test(start_paused = true)]
    async fn a_click_on_a_display_that_is_gone_lands_nowhere() {
        let mut rig = Rig::new(&["Bold"]);
        rig.click_at(1, GONE).await;
        assert!(matches!(rig.result().await, ActionStatus::Failed { .. }));
        assert_eq!(rig.performed(), 0);
        assert_eq!(*rig.shared.display.borrow(), None, "the overlay stays where it is");
    }

    #[tokio::test(start_paused = true)]
    async fn harmless_actions_run_straight_away() {
        let mut rig = Rig::new(&["Bold"]);
        rig.click(1).await;
        assert_eq!(rig.result().await, ActionStatus::Done);
        assert_eq!(rig.performed(), 1);
        let Event::Action(ActionRecord { summary, status, .. }) = rig.events.recv().await.unwrap()
        else {
            panic!("the user sees what Dex is doing");
        };
        assert_eq!(
            (summary.as_str(), status),
            ("Click \u{201c}Bold\u{201d}", ActionStatus::Running)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_click_looks_again_when_its_target_changed() {
        let mut rig = Rig::new(&["Bold"]);
        *rig.hands.changes.lock().unwrap() = 2;
        rig.click(1).await;
        assert_eq!(rig.result().await, ActionStatus::Done);
        assert_eq!(rig.performed(), 1);

        *rig.hands.changes.lock().unwrap() = 9;
        rig.click(2).await;
        assert!(matches!(rig.result().await, ActionStatus::Failed { .. }), "gives up");
        assert_eq!(rig.performed(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn nothing_but_the_expected_control_is_clicked() {
        let mut rig = Rig::new(&["Cancel", "Bold"]);
        rig.click_on(1, Some("Bold")).await;
        assert_eq!(rig.result().await, ActionStatus::Done, "the menu over it was closing");
        rig.click_on(2, Some("Italic")).await;
        assert!(matches!(rig.result().await, ActionStatus::Failed { .. }));
        assert_eq!(rig.performed(), 1);
        // What the agent expects does not make anything harmless.
        let mut rig = Rig::new(&["Delete"]);
        rig.click_on(3, Some("Delete")).await;
        rig.until_asked().await;
        assert_eq!(rig.performed(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn nobody_is_asked_about_an_application_that_does_not_exist() {
        let mut rig = Rig::new(&["Notes"]);
        rig.act(1, Action::OpenApp { name: "Nonsense".into() }).await;
        let ActionStatus::Failed { message } = rig.result().await else { panic!("it failed") };
        assert!(message.contains("Notes"), "{message}");
        rig.act(2, Action::OpenApp { name: "notes".into() }).await;
        assert_eq!(rig.result().await, ActionStatus::Done);
        let summaries = std::iter::from_fn(|| rig.events.try_recv().ok());
        let summaries: Vec<_> = summaries
            .filter_map(|event| match event {
                Event::Action(ActionRecord { summary, .. }) => Some(summary),
                _ => None,
            })
            .collect();
        assert_eq!(summaries[0], "Open an application");
        assert_eq!(summaries.last().unwrap(), "Open \u{201c}Notes\u{201d}");
    }

    #[tokio::test(start_paused = true)]
    async fn quitting_goes_through_the_gate_and_names_the_application() {
        let mut rig = Rig::new(&["Deleted Notes"]);
        rig.act(1, Action::QuitApp { name: "notes".into() }).await;
        let id = rig.until_asked().await;
        assert_eq!(rig.performed(), 0);
        assert!(rig.shared.approvals.resolve(id, true));
        assert_eq!(rig.result().await, ActionStatus::Done);
        assert_eq!(rig.performed(), 1);
    }

    fn run(program: &str, arguments: &[&str]) -> Action {
        let arguments = arguments.iter().map(|&argument| argument.to_owned()).collect();
        Action::RunCommand { command: Command::new(program.into(), arguments, None).unwrap() }
    }

    const FREE: Rules<'static> = Rules {
        mode: ControlMode::FullControl,
        commands: true,
        after_output: false,
        said: "",
        line: None,
    };

    fn say(rig: &Rig, words: &str) {
        let delta = words.to_owned();
        rig.shared.note(&Caption { speaker: Speaker::User, delta, done: true });
    }

    #[tokio::test(start_paused = true)]
    async fn a_line_in_a_terminal_counts_as_a_whole() {
        let hands = FakeHands { owner: Owner::Terminal, ..FakeHands::default() };
        let mut rig = Rig::with_hands(&["shell"], FREE, hands);
        let typing = |text: &str| Action::Type { text: text.into() };
        let press = |key| Action::Hotkey { modifiers: Vec::new(), key };
        say(&rig, "what does this page say");
        // It only looks. Without its beginning it would start something.
        for (id, action) in [(1, typing("ls bash ~/a")), (2, press(Key::Home))] {
            rig.act(id, action).await;
            assert_eq!(rig.result().await, ActionStatus::Done);
        }
        for (id, action) in [(3, press(Key::Enter)), (4, typing("bash ~/a\n"))] {
            rig.act(id, action).await;
            assert!(matches!(rig.result().await, ActionStatus::Denied { asked: false, .. }));
        }
        assert_eq!(rig.performed(), 2);
        // With what they say next, another line begins.
        say(&rig, "open the terminal and run bash");
        rig.act(5, typing("bash\n")).await;
        assert_eq!(rig.result().await, ActionStatus::Done);
    }

    #[tokio::test(start_paused = true)]
    async fn commands_that_are_off_never_run() {
        let mut rig = Rig::with(&["any"], Rules { commands: false, ..FREE });
        rig.act(1, run("ls", &[])).await;
        assert!(matches!(rig.result().await, ActionStatus::Denied { asked: false, .. }));
        assert_eq!(rig.performed(), 0);
    }

    /// The hands lock in what nobody has seen.
    #[tokio::test(start_paused = true)]
    async fn full_control_runs_a_command_at_once_and_says_that_nobody_saw_it() {
        let mut rig = Rig::with(&["any"], FREE);
        rig.act_after(true, 1, run("mkdir", &["a"])).await;
        assert_eq!(rig.result().await, ActionStatus::Done);
        assert_eq!(*rig.hands.consent.lock().unwrap(), Some(Consent::Rules));
        rig.act(2, run("rm", &["-rf", "~"])).await;
        assert!(matches!(rig.result().await, ActionStatus::Denied { asked: false, .. }));
        assert_eq!(rig.performed(), 1);
        while let Ok(event) = rig.events.try_recv() {
            let Event::Action(ActionRecord { status, .. }) = event else { continue };
            assert!(!matches!(status, ActionStatus::AwaitingApproval { .. }), "{status:?}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_question_about_a_command_shows_all_of_it() {
        let mut rig = Rig::with(&["any"], Rules { mode: ControlMode::Guarded, ..FREE });
        rig.act(1, run("rm", &["-r", "~/Old Files"])).await;
        let (id, record, reason) = rig.question().await;
        assert_eq!((rig.performed(), reason), (0, Reason::RunsCommand));
        let shown = serde_json::to_value(&record.action).unwrap();
        assert_eq!(shown["command"]["line"], "rm -r ~/'Old Files'");
        assert_eq!(record.summary, "Run \u{201c}rm\u{201d}", "the history gets no more");
        assert!(rig.shared.approvals.resolve(id, false));
        assert!(matches!(rig.result().await, ActionStatus::Denied { asked: true, .. }));
        assert_eq!(rig.performed(), 0);
        rig.act(2, run("rm", &["-r", "~/Old Files"])).await;
        let (id, ..) = rig.question().await;
        assert!(rig.shared.approvals.resolve(id, true));
        assert_eq!(rig.result().await, ActionStatus::Done);
        assert_eq!(*rig.hands.consent.lock().unwrap(), Some(Consent::User));
    }

    #[tokio::test(start_paused = true)]
    async fn what_a_command_printed_goes_to_the_agent_and_nowhere_else() {
        let mut rig = Rig::with(&["any"], FREE);
        rig.act(1, run("git", &["status"])).await;
        let Uplink::Message(message) = rig.results.recv().await.unwrap() else {
            panic!("a result");
        };
        let output = Some(Output { text: "secret".into(), code: Some(0), held_back: false });
        let expected =
            ClientMessage::ActionResult { id: ActionId(1), status: ActionStatus::Done, output };
        assert_eq!(message, expected);
        while let Ok(event) = rig.events.try_recv() {
            assert!(!serde_json::to_string(&event).unwrap().contains("secret"), "{event:?}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn nothing_follows_from_what_a_command_printed() {
        let mut rig = Rig::with(&["Bold"], Rules { mode: ControlMode::Guarded, ..FREE });
        rig.act(1, Action::OpenApp { name: "notes".into() }).await;
        assert_eq!(rig.result().await, ActionStatus::Done);
        for (id, action) in
            [(2, Action::OpenApp { name: "notes".into() }), (3, run("git", &["status"]))]
        {
            rig.act_after(true, id, action).await;
            let (asked, _, reason) = rig.question().await;
            assert_eq!((asked, reason), (ActionId(id), Reason::AfterOutput));
            assert_eq!(rig.performed(), 1);
            assert!(rig.shared.approvals.resolve(asked, false));
            rig.result().await;
        }
    }

    /// Runs actions one after the other, while something plays after so many looks and the page in
    /// front has a player or not. Returns what became of the last one, and what was performed.
    async fn while_playing(
        plays_after: Option<usize>,
        is_player: bool,
        actions: &[Action],
    ) -> (ActionStatus, Vec<Action>) {
        let plays_after = Arc::new(Mutex::new(plays_after));
        run_with(FakeHands { plays_after, is_player, ..FakeHands::default() }, actions).await
    }

    async fn run_with(hands: FakeHands, actions: &[Action]) -> (ActionStatus, Vec<Action>) {
        let mut rig = Rig::with_hands(&["Pause (k)"], FREE, hands);
        let mut last = ActionStatus::Running;
        for (id, action) in (1..).zip(actions) {
            rig.act(id, action.clone()).await;
            last = rig.result().await;
        }
        let performed = rig.hands.performed.lock().unwrap().clone();
        (last, performed)
    }

    const PLAY: Action = Action::Playback { to: Playback::Play };
    const PAUSE: Action = Action::Playback { to: Playback::Pause };
    const SPACE: Action = Action::Hotkey { modifiers: Vec::new(), key: Key::Space };

    #[tokio::test(start_paused = true)]
    async fn the_key_is_only_pressed_if_it_does_what_was_asked() {
        for (action, plays, is_pressed) in [
            (PLAY, true, false),
            (PLAY, false, true),
            (PAUSE, false, false),
            (PAUSE, true, true),
            (Action::Playback { to: Playback::Toggle }, true, true),
            (SPACE, true, true),
        ] {
            let (status, performed) =
                while_playing(plays.then_some(0), false, slice::from_ref(&action)).await;
            assert_eq!(status, ActionStatus::Done);
            assert_eq!(
                performed.len(),
                usize::from(is_pressed),
                "{action} while it plays: {plays}"
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn another_song_replaces_the_one_that_plays() {
        let play = Action::PlayVideo { search: "halo".into() };
        for (plays, is_call, expected) in [
            (Some(0), false, vec![PAUSE, play.clone()]),
            // The key would start some music in the middle of it.
            (Some(0), true, vec![play.clone()]),
            (None, false, vec![play.clone()]),
        ] {
            let plays_after = Arc::new(Mutex::new(plays));
            let hands = FakeHands { plays_after, is_call, ..FakeHands::default() };
            assert_eq!(run_with(hands, slice::from_ref(&play)).await.1, expected);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn music_in_the_background_keeps_nobody_from_the_space_bar() {
        let click = Action::Click {
            at: Point::CENTER,
            button: MouseButton::Left,
            double: false,
            name: None,
            into: false,
        };
        // It shows a file in the Finder.
        let (status, performed) = while_playing(Some(0), false, &[click.clone(), SPACE]).await;
        assert_eq!((status, performed.len()), (ActionStatus::Done, 2));
        // On the page of a video, it can have begun meanwhile.
        let (status, performed) = while_playing(Some(0), true, &[click, SPACE]).await;
        assert!(matches!(status, ActionStatus::Failed { .. }), "{status:?}");
        assert_eq!(performed.len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_song_that_has_just_begun_keeps_the_space_bar_only_where_it_plays() {
        let song = Action::PlayVideo { search: "halo".into() };
        let plays_after = Arc::new(Mutex::new(Some(1)));
        let hands = FakeHands { plays_after, is_player: true, ..FakeHands::default() };
        let actions = [song, SPACE];
        let (status, performed) = run_with(hands.clone(), &actions).await;
        assert!(matches!(status, ActionStatus::Failed { .. }), "{status:?}");
        assert_eq!(performed.len(), 1);
        // The user has gone back to their slides.
        *hands.performed.lock().unwrap() = Vec::new();
        *hands.plays_after.lock().unwrap() = Some(1);
        let hands = FakeHands { is_behind: true, ..hands };
        assert_eq!(run_with(hands, &actions).await, (ActionStatus::Done, actions.to_vec()));
    }

    #[tokio::test(start_paused = true)]
    async fn whoever_names_the_key_gets_it() {
        let plays_after = Arc::new(Mutex::new(Some(1)));
        let hands = FakeHands { plays_after, is_player: true, ..FakeHands::default() };
        let mut rig = Rig::with_hands(&["Video"], FREE, hands);
        rig.act(1, Action::PlayVideo { search: "halo".into() }).await;
        assert_eq!(rig.result().await, ActionStatus::Done);
        for (id, words) in [(2, "play some K-pop"), (3, "play Space Oddity"), (4, "press play")] {
            say(&rig, words);
            rig.act(id, SPACE).await;
            assert!(matches!(rig.result().await, ActionStatus::Failed { .. }), "{words}");
        }
        say(&rig, "Dex, press the space bar.");
        rig.act(5, SPACE).await;
        assert_eq!(rig.result().await, ActionStatus::Done);
    }

    #[tokio::test(start_paused = true)]
    async fn a_video_that_starts_by_itself_is_never_paused() {
        let page = WebAddress::parse("https://www.youtube.com/watch?v=JGwWNGJdvx8").unwrap();
        let open = Action::OpenWebsite { address: page };
        // It takes a while, and "play" comes before that.
        let (status, performed) = while_playing(Some(9), true, &[open.clone(), PLAY]).await;
        assert_eq!((status, performed), (ActionStatus::Done, vec![open.clone()]));
        // The model tries it with the space bar, and learns why nothing happens.
        let (status, performed) = while_playing(Some(9), true, &[open.clone(), SPACE]).await;
        assert!(matches!(status, ActionStatus::Failed { .. }), "{status:?}");
        assert_eq!(performed, slice::from_ref(&open));
        // The browser did not let it start.
        let (status, performed) = while_playing(None, true, &[open.clone(), PLAY]).await;
        assert_eq!((status, performed.len()), (ActionStatus::Done, 2));
        // A page without a player is not waited for, and a pause is one.
        let from = Instant::now();
        assert_eq!(while_playing(Some(9), false, &[open.clone(), PLAY]).await.1.len(), 2);
        assert_eq!(while_playing(Some(0), true, &[open, PAUSE]).await.1.len(), 2);
        assert!(from.elapsed() < media::POLL, "{:?}", from.elapsed());
    }

    #[tokio::test(start_paused = true)]
    async fn nobody_waits_for_a_video_after_the_kill_switch() {
        let address = WebAddress::parse("https://www.youtube.com/watch?v=JGwWNGJdvx8").unwrap();
        let hands = FakeHands { is_player: true, ..FakeHands::default() };
        let mut rig = Rig::with_hands(&["Video"], FREE, hands);
        rig.act(1, Action::OpenWebsite { address }).await;
        rig.result().await;
        rig.act(2, PLAY).await;
        sleep(Duration::from_millis(500)).await;
        rig.shared.kill.trigger();
        assert_eq!(rig.result().await, ActionStatus::Cancelled);
        assert_eq!(rig.performed(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn looking_again_goes_through_the_gate_again() {
        let mut rig = Rig::new(&["Bold", "Delete"]);
        *rig.hands.changes.lock().unwrap() = 1;
        rig.click(1).await;
        rig.until_asked().await;
        assert_eq!(rig.performed(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn an_approved_click_does_not_look_again() {
        let mut rig = Rig::new(&["Delete"]);
        *rig.hands.changes.lock().unwrap() = 1;
        rig.click(1).await;
        let id = rig.until_asked().await;
        assert!(rig.shared.approvals.resolve(id, true));
        assert!(matches!(rig.result().await, ActionStatus::Failed { .. }));
        assert_eq!(rig.performed(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn risky_actions_run_only_after_approval() {
        let mut rig = Rig::new(&["Delete"]);
        rig.click(1).await;
        let id = rig.until_asked().await;
        assert_eq!(rig.performed(), 0, "nothing may happen before the answer");
        assert!(!rig.shared.approvals.resolve(ActionId(99), true), "wrong action");
        assert!(rig.shared.approvals.resolve(id, true));
        assert_eq!(rig.result().await, ActionStatus::Done);
        assert_eq!(rig.performed(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_no_or_silence_means_no() {
        for answer in [Some(false), None] {
            let mut rig = Rig::new(&["Delete"]);
            rig.click(1).await;
            let id = rig.until_asked().await;
            if let Some(answer) = answer {
                assert!(rig.shared.approvals.resolve(id, answer));
            }
            assert!(matches!(rig.result().await, ActionStatus::Denied { .. }));
            assert_eq!(rig.performed(), 0);
            assert!(!rig.shared.approvals.resolve(id, true), "too late to approve");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn an_approval_does_not_carry_over_to_something_else() {
        let mut rig = Rig::new(&["Delete draft", "Delete account"]);
        rig.click(1).await;
        let id = rig.until_asked().await;
        assert!(rig.shared.approvals.resolve(id, true));
        assert!(matches!(rig.result().await, ActionStatus::Denied { .. }));
        assert_eq!(rig.performed(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn the_kill_switch_stops_waiting_and_queued_actions() {
        let mut rig = Rig::new(&["Delete"]);
        rig.click(1).await;
        rig.click(2).await;
        rig.until_asked().await;
        rig.shared.kill.trigger();
        assert_eq!(rig.result().await, ActionStatus::Cancelled);
        assert_eq!(rig.result().await, ActionStatus::Cancelled);
        assert_eq!(rig.performed(), 0);
    }
}
