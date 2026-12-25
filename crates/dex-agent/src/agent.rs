//! The turn loop: listen, think, speak and act until the request is done.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use dex_core::action::{Action, ActionId};
use dex_core::event::{
    ActionStatus, AgentMessage, AgentState, Caption, ClientMessage, DesktopContext, Speaker,
};
use dex_core::kill::Generation;
use dex_core::media::{AudioChunk, Frame, MIC_SAMPLE_RATE};
use dex_core::sentences::Sentences;
use dex_transport::{AgentEnd, Uplink};
use futures_util::future::BoxFuture;
use tokio::sync::{mpsc, watch};
use tokio::time::{Instant, timeout, timeout_at};
use tracing::{debug, info};

use crate::ServiceError;
use crate::model::{Exchange, Model, Observation, Report, ToolCall, ToolResult};
use crate::speech::{Ears, Mouth};

/// Steps after which a turn is stopped, in case the model goes round in circles.
const MAX_STEPS: usize = 40;
/// Past requests the model is reminded of.
const MAX_HISTORY: usize = 12;
/// Longest utterance that is transcribed.
const MAX_RECORDING: usize = MIC_SAMPLE_RATE as usize * 120;
/// Shortest utterance worth transcribing.
const MIN_RECORDING: usize = MIC_SAMPLE_RATE as usize / 4;
/// How long to wait for the screen to react to an action.
const REACTION: Duration = Duration::from_millis(700);
/// How long the screen has to stay the same to count as settled: two looks at a busy screen.
const CALM: Duration = Duration::from_millis(180);
/// How long to let an animation finish once the screen has reacted.
const SETTLE: Duration = Duration::from_millis(500);
/// How long to wait for the list of controls that belongs to a new screen.
const CONTEXT_LAG: Duration = Duration::from_millis(300);

/// An agent with its senses.
#[derive(Debug)]
pub struct Agent {
    /// The model that decides what to say and do.
    pub model: Model,
    /// Speech recognition. Without it the user can still type.
    pub ears: Option<Ears>,
    /// Speech synthesis. Without it the desktop gets captions only.
    pub mouth: Option<Mouth>,
}

/// What a turn is about.
enum Request {
    Typed(String),
    Spoken(Vec<i16>),
}

/// The part of a turn that must survive if the turn is cancelled.
#[derive(Default)]
struct Progress {
    user: String,
    said: String,
}

impl Agent {
    /// Serves one desktop until it disconnects.
    pub async fn run(self, end: AgentEnd) {
        let AgentEnd { mut uplink, screen, messages, speech } = end;
        let agent = Arc::new(self);
        let (context_tx, context) = watch::channel(DesktopContext::default());
        let (results_tx, results) = mpsc::channel(16);
        // A turn owns the receiver while it runs. The lock is never contended.
        let results = Arc::new(tokio::sync::Mutex::new(results));
        let mut history: Vec<Exchange> = Vec::new();
        let mut next_action = 0;
        let mut recording: Option<(Generation, Vec<i16>)> = None;
        let mut turn: Option<(BoxFuture<'static, u64>, Arc<Mutex<Progress>>)> = None;

        loop {
            let (request, generation) = tokio::select! {
                biased;
                incoming = uplink.recv() => match incoming {
                    None => return,
                    Some(Uplink::Audio(chunk)) => {
                        if let Some((_, recording)) = &mut recording
                            && recording.len() < MAX_RECORDING
                        {
                            recording.extend_from_slice(&chunk.samples);
                        }
                        continue;
                    }
                    Some(Uplink::Message(message)) => match message {
                        ClientMessage::Context(now) => {
                            context_tx.send_replace(now);
                            continue;
                        }
                        ClientMessage::ActionResult { id, status } => {
                            // Full only if a turn stopped reading, and then nobody needs it.
                            let _ = results_tx.try_send((id, status));
                            continue;
                        }
                        ClientMessage::Cancel => {
                            recording = None;
                            interrupt(&mut turn, &mut history, &messages).await;
                            show(&messages, AgentState::Idle).await;
                            continue;
                        }
                        ClientMessage::SpeechStarted { generation } => {
                            interrupt(&mut turn, &mut history, &messages).await;
                            recording = Some((generation, Vec::new()));
                            show(&messages, AgentState::Listening).await;
                            continue;
                        }
                        ClientMessage::SpeechEnded => match recording.take() {
                            Some((generation, samples)) if samples.len() >= MIN_RECORDING => {
                                (Request::Spoken(samples), generation)
                            }
                            _ => {
                                show(&messages, AgentState::Idle).await;
                                continue;
                            }
                        },
                        ClientMessage::Text { text, generation } => {
                            recording = None;
                            (Request::Typed(text), generation)
                        }
                    },
                },
                last_action = async {
                    match &mut turn {
                        Some((work, _)) => work.await,
                        None => std::future::pending().await,
                    }
                } => {
                    next_action = last_action;
                    if let Some((_, progress)) = turn.take() {
                        remember(&mut history, &progress);
                    }
                    show(&messages, AgentState::Idle).await;
                    continue;
                }
            };

            interrupt(&mut turn, &mut history, &messages).await;
            // Ids stay unique even if the interrupted turn used some of its range.
            next_action += 1_000;
            let progress = Arc::new(Mutex::new(Progress::default()));
            let work = Turn {
                agent: Arc::clone(&agent),
                history: history.clone(),
                screen: screen.clone(),
                context: context.clone(),
                results: Arc::clone(&results),
                messages: messages.clone(),
                speech: speech.clone(),
                progress: Arc::clone(&progress),
                next_action,
                generation,
            };
            turn = Some((Box::pin(work.run(request)), progress));
        }
    }
}

/// Stops the running turn, keeping what was said so far.
async fn interrupt(
    turn: &mut Option<(BoxFuture<'static, u64>, Arc<Mutex<Progress>>)>,
    history: &mut Vec<Exchange>,
    messages: &mpsc::Sender<AgentMessage>,
) {
    let Some((work, progress)) = turn.take() else { return };
    drop(work);
    remember(history, &progress);
    // Close the caption, or the next one would continue in the middle of a sentence.
    caption(messages, Speaker::Agent, String::new(), true).await;
}

fn remember(history: &mut Vec<Exchange>, progress: &Mutex<Progress>) {
    let mut progress = progress.lock().unwrap_or_else(PoisonError::into_inner);
    let Progress { user, said } = std::mem::take(&mut *progress);
    if user.is_empty() {
        return;
    }
    // APIs reject empty messages.
    let agent = if said.trim().is_empty() { "(no reply)".to_owned() } else { said };
    if history.len() == MAX_HISTORY {
        history.remove(0);
    }
    history.push(Exchange { user, agent });
}

async fn show(messages: &mpsc::Sender<AgentMessage>, state: AgentState) {
    // The desktop is gone if this fails, and then the main loop ends on its own.
    let _ = messages.send(AgentMessage::State { state }).await;
}

async fn caption(
    messages: &mpsc::Sender<AgentMessage>,
    speaker: Speaker,
    delta: String,
    done: bool,
) {
    let _ = messages.send(AgentMessage::Caption(Caption { speaker, delta, done })).await;
}

/// Everything one request needs. Dropping the future of [`Turn::run`] cancels it.
struct Turn {
    agent: Arc<Agent>,
    history: Vec<Exchange>,
    screen: watch::Receiver<Option<Frame>>,
    context: watch::Receiver<DesktopContext>,
    results: Arc<tokio::sync::Mutex<mpsc::Receiver<(ActionId, ActionStatus)>>>,
    messages: mpsc::Sender<AgentMessage>,
    speech: mpsc::Sender<AudioChunk>,
    progress: Arc<Mutex<Progress>>,
    next_action: u64,
    generation: Generation,
}

impl Turn {
    /// Works on the request and returns the last action id it used.
    async fn run(mut self, request: Request) -> u64 {
        show(&self.messages, AgentState::Thinking).await;
        if let Err(error) = self.fulfil(request).await {
            let _ = self.messages.send(AgentMessage::Problem { message: error.to_string() }).await;
        }
        self.next_action
    }

    async fn fulfil(&mut self, request: Request) -> Result<(), ServiceError> {
        let user = match request {
            Request::Typed(text) => text,
            Request::Spoken(samples) => match &self.agent.ears {
                Some(ears) => {
                    let from = Instant::now();
                    let text = ears.transcribe(&samples).await?;
                    info!(ms = millis(from), "transcribed");
                    text
                }
                None => return Ok(()),
            },
        };
        if user.trim().is_empty() {
            return Ok(());
        }
        caption(&self.messages, Speaker::User, user.clone(), true).await;
        self.progress.lock().unwrap_or_else(PoisonError::into_inner).user.clone_from(&user);

        let mut conversation = self.agent.model.begin(&self.history, &user, &self.observe());
        for _ in 0..MAX_STEPS {
            let from = Instant::now();
            let (reports, reported) = mpsc::channel(64);
            // Speaking runs alongside, so the first sentence plays while the rest arrives.
            let (step, spoken) = tokio::join!(
                async {
                    let step = conversation.step(&reports).await;
                    drop(reports);
                    info!(ms = millis(from), "the model answered");
                    step
                },
                self.speak(reported),
            );
            let calls = step?;
            spoken?;
            if calls.is_empty() {
                return Ok(());
            }
            show(&self.messages, AgentState::Thinking).await;
            let from = Instant::now();
            let (results, touched) = self.act(calls).await;
            // Pointing changes nothing the model needs to look at again.
            let seen = if touched {
                self.settle().await;
                Some(self.observe())
            } else {
                None
            };
            info!(ms = millis(from), "acted and looked again");
            conversation.answer(results, seen.as_ref());
        }
        Err(ServiceError::Stopped(format!("no result after {MAX_STEPS} steps")))
    }

    fn observe(&self) -> Observation {
        Observation { screen: self.screen.borrow().clone(), context: self.context.borrow().clone() }
    }

    /// Captions text as it arrives and voices it sentence by sentence.
    async fn speak(&self, mut reported: mpsc::Receiver<Report>) -> Result<(), ServiceError> {
        let (sentences_tx, mut sentences_rx) = mpsc::channel::<String>(64);
        let captions = async move {
            let mut sentences = Sentences::default();
            let mut started = false;
            while let Some(report) = reported.recv().await {
                let delta = match report {
                    Report::Text(delta) => delta,
                    Report::Waiting { service, pause } => {
                        let seconds = u32::try_from(pause.as_secs()).unwrap_or(u32::MAX);
                        let service = service.to_owned();
                        let waiting = AgentMessage::Waiting { service, seconds };
                        let _ = self.messages.send(waiting).await;
                        continue;
                    }
                };
                if !started {
                    show(&self.messages, AgentState::Speaking).await;
                    started = true;
                }
                self.progress.lock().unwrap_or_else(PoisonError::into_inner).said.push_str(&delta);
                for sentence in sentences.push(&delta) {
                    let _ = sentences_tx.send(sentence).await;
                }
                caption(&self.messages, Speaker::Agent, delta, false).await;
            }
            if let Some(rest) = sentences.finish() {
                let _ = sentences_tx.send(rest).await;
            }
            if started {
                self.progress.lock().unwrap_or_else(PoisonError::into_inner).said.push(' ');
                caption(&self.messages, Speaker::Agent, String::new(), true).await;
            }
        };
        let voice = async {
            // Without a voice the sentences still have to be drained.
            while let Some(sentence) = sentences_rx.recv().await {
                if let Some(mouth) = &self.agent.mouth {
                    let _ = self.speech.send(mouth.say(&sentence).await?).await;
                }
            }
            Ok(())
        };
        tokio::join!(captions, voice).1
    }

    /// Runs tool calls one after another. Also returns whether any of them may have
    /// changed what is on the screen.
    async fn act(&mut self, calls: Vec<ToolCall>) -> (Vec<ToolResult>, bool) {
        let mut outcomes = Vec::with_capacity(calls.len());
        let mut touched = false;
        let mut stopped = false;
        for ToolCall { id, action } in calls {
            let (text, failed) = match action {
                // Later steps assume the earlier ones worked.
                _ if stopped => ("skipped because an earlier action did not happen".into(), true),
                Err(problem) => (problem, true),
                Ok(action) => {
                    let is_input = !action.is_visual();
                    if is_input && touched {
                        // What the last one opened has to be there before this one uses it.
                        self.settle().await;
                    }
                    touched |= is_input;
                    self.perform(action).await
                }
            };
            stopped |= failed;
            outcomes.push(ToolResult { id, text, failed });
        }
        (outcomes, touched)
    }

    async fn perform(&mut self, action: Action) -> (String, bool) {
        self.next_action += 1;
        let id = ActionId(self.next_action);
        let mut results = self.results.lock().await;
        if self
            .messages
            .send(AgentMessage::Act { id, action, generation: self.generation })
            .await
            .is_err()
        {
            return ("the desktop disconnected".into(), true);
        }
        // Results of an interrupted turn may still be in the queue.
        while let Some((of, status)) = results.recv().await {
            if of != id {
                debug!(%of, "ignored a late result");
                continue;
            }
            return match status {
                ActionStatus::Done => ("done".into(), false),
                ActionStatus::Denied { message } => (format!("not allowed: {message}"), true),
                ActionStatus::Cancelled => ("the user stopped it".into(), true),
                ActionStatus::Failed { message } => (message, true),
                ActionStatus::AwaitingApproval { .. } | ActionStatus::Running => continue,
            };
        }
        ("the desktop disconnected".into(), true)
    }

    /// Waits until the screen has reacted to an action and come to rest, or clearly will not
    /// react.
    async fn settle(&mut self) {
        self.screen.mark_unchanged();
        self.context.mark_unchanged();
        if !matches!(timeout(REACTION, self.screen.changed()).await, Ok(Ok(()))) {
            return;
        }
        let deadline = Instant::now() + SETTLE;
        // A description from before the last change is of no use.
        self.context.mark_unchanged();
        while let Ok(Ok(())) =
            timeout_at(deadline.min(Instant::now() + CALM), self.screen.changed()).await
        {
            self.context.mark_unchanged();
        }
        // The old list would send clicks to where things were before.
        let _ = timeout(CONTEXT_LAG, self.context.changed()).await;
    }
}

/// Whole milliseconds since `from`, for the log.
fn millis(from: Instant) -> u64 {
    u64::try_from(from.elapsed().as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests {
    use dex_transport::DesktopEnd;

    use super::*;

    fn start() -> DesktopEnd {
        let (desktop, agent) = dex_transport::local();
        tokio::spawn(Agent { model: Model::Demo, ears: None, mouth: None }.run(agent));
        desktop
    }

    async fn ask(desktop: &DesktopEnd, text: &str) {
        let message = ClientMessage::Text { text: text.into(), generation: Generation::default() };
        desktop.uplink.send(Uplink::Message(message)).await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn a_turn_speaks_acts_and_ends_idle() {
        let mut desktop = start();
        ask(&desktop, "where is it?").await;
        let (mut said, mut acted) = (String::new(), 0);
        loop {
            match desktop.messages.recv().await.unwrap() {
                AgentMessage::Caption(Caption { speaker: Speaker::Agent, delta, .. }) => {
                    said.push_str(&delta);
                }
                AgentMessage::Act { id, .. } => {
                    acted += 1;
                    let status = ActionStatus::Done;
                    let result = ClientMessage::ActionResult { id, status };
                    desktop.uplink.send(Uplink::Message(result)).await.unwrap();
                }
                AgentMessage::State { state: AgentState::Idle } => break,
                _ => {}
            }
        }
        assert!(said.contains("I'm Dex") && said.contains("Settings"), "{said}");
        assert_eq!(acted, 2);
    }

    #[tokio::test(start_paused = true)]
    async fn cancelling_stops_a_turn_that_waits_for_an_action() {
        let mut desktop = start();
        ask(&desktop, "where is it?").await;
        while !matches!(desktop.messages.recv().await.unwrap(), AgentMessage::Act { .. }) {}
        desktop.uplink.send(Uplink::Message(ClientMessage::Cancel)).await.unwrap();
        // The caption is closed and the agent is idle, without any result for the action.
        loop {
            match desktop.messages.recv().await.unwrap() {
                AgentMessage::State { state: AgentState::Idle } => break,
                AgentMessage::Act { .. } => panic!("acted after being cancelled"),
                _ => {}
            }
        }
    }

    fn turn() -> (Turn, watch::Sender<Option<Frame>>, watch::Sender<DesktopContext>, DesktopEnd) {
        let (desktop, end) = dex_transport::local();
        let (screen_tx, screen) = watch::channel(None);
        let (context_tx, context) = watch::channel(DesktopContext::default());
        let turn = Turn {
            agent: Arc::new(Agent { model: Model::Demo, ears: None, mouth: None }),
            history: Vec::new(),
            screen,
            context,
            results: Arc::new(tokio::sync::Mutex::new(mpsc::channel(1).1)),
            messages: end.messages,
            speech: end.speech,
            progress: Arc::default(),
            next_action: 0,
            generation: Generation::default(),
        };
        (turn, screen_tx, context_tx, desktop)
    }

    #[tokio::test(start_paused = true)]
    async fn looks_again_as_soon_as_the_screen_is_calm_and_described() {
        let (mut turn, screen, context, _desktop) = turn();
        let from = Instant::now();
        let ((), took) = tokio::join!(
            async {
                for _ in 0..3 {
                    tokio::time::sleep(Duration::from_millis(80)).await;
                    screen.send_replace(None);
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
                let app = Some("Notes".into());
                context.send_replace(DesktopContext { app, ..DesktopContext::default() });
            },
            async {
                turn.settle().await;
                from.elapsed()
            }
        );
        assert_eq!(turn.observe().context.app.as_deref(), Some("Notes"));
        assert_eq!(took, Duration::from_millis(440));
    }

    #[tokio::test(start_paused = true)]
    async fn does_not_wait_for_a_screen_that_never_rests_or_never_reacts() {
        let (mut turn, screen, _context, _desktop) = turn();
        let from = Instant::now();
        turn.settle().await;
        assert_eq!(from.elapsed(), REACTION);

        let film = tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(50)).await;
                screen.send_replace(None);
            }
        });
        let from = Instant::now();
        turn.settle().await;
        film.abort();
        assert!(from.elapsed() <= Duration::from_millis(50) + SETTLE + CONTEXT_LAG);
    }

    #[test]
    fn history_never_contains_empty_messages() {
        let mut history = Vec::new();
        remember(&mut history, &Mutex::default());
        assert!(history.is_empty(), "nothing was asked");
        for index in 0..MAX_HISTORY + 3 {
            let progress = Progress { user: format!("q{index}"), said: String::new() };
            remember(&mut history, &Mutex::new(progress));
        }
        assert_eq!(history.len(), MAX_HISTORY);
        assert_eq!(history[0].user, "q3");
        assert!(history.iter().all(|exchange| !exchange.agent.is_empty()));
    }
}
