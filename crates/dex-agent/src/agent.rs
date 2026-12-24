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
use tokio::time::timeout;
use tracing::debug;

use crate::ServiceError;
use crate::model::{Exchange, Model, Observation, ToolCall, ToolResult};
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
const REACTION: Duration = Duration::from_millis(900);
/// How long to let an animation finish once the screen has reacted.
const SETTLE: Duration = Duration::from_millis(350);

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
                Some(ears) => ears.transcribe(&samples).await?,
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
            let (say, said) = mpsc::channel(64);
            // Speaking runs alongside, so the first sentence plays while the rest arrives.
            let (step, spoken) = tokio::join!(
                async {
                    let step = conversation.step(&say).await;
                    drop(say);
                    step
                },
                self.speak(said),
            );
            let calls = step?;
            spoken?;
            if calls.is_empty() {
                return Ok(());
            }
            show(&self.messages, AgentState::Thinking).await;
            let (results, touched) = self.act(calls).await;
            // Pointing changes nothing the model needs to look at again.
            let seen = if touched {
                self.settle().await;
                Some(self.observe())
            } else {
                None
            };
            conversation.answer(results, seen.as_ref());
        }
        Err(ServiceError::Stopped(format!("no result after {MAX_STEPS} steps")))
    }

    fn observe(&self) -> Observation {
        Observation { screen: self.screen.borrow().clone(), context: self.context.borrow().clone() }
    }

    /// Captions text as it arrives and voices it sentence by sentence.
    async fn speak(&self, mut said: mpsc::Receiver<String>) -> Result<(), ServiceError> {
        let (sentences_tx, mut sentences_rx) = mpsc::channel::<String>(64);
        let captions = async move {
            let mut sentences = Sentences::default();
            let mut started = false;
            while let Some(delta) = said.recv().await {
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
                    touched |= !action.is_visual();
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
                ActionStatus::AwaitingApproval { .. } => continue,
            };
        }
        ("the desktop disconnected".into(), true)
    }

    /// Waits until the screen has reacted to an action, or clearly will not.
    async fn settle(&mut self) {
        self.screen.mark_unchanged();
        if let Ok(Ok(())) = timeout(REACTION, self.screen.changed()).await {
            tokio::time::sleep(SETTLE).await;
        }
    }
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
