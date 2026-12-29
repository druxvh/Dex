//! Receives what the agent says and does, and decides what the notch shows.

use std::sync::Arc;
use std::time::Duration;

use dex_core::event::{AgentMessage, AgentState, Caption, Event, Speaker as Who};
use dex_core::media::AudioChunk;
use dex_core::sentences::Sentences;
use dex_perception::audio::Speaker;
use tokio::sync::{mpsc, watch};
use tokio::time::{MissedTickBehavior, interval};

use crate::Shared;
use crate::actuate::Act;
use crate::voice::Narrator;

/// How often to look whether playback has finished.
const POLL: Duration = Duration::from_millis(80);

/// Where the agent's voice comes from.
#[derive(Debug)]
pub(crate) enum Voice {
    /// Captions only.
    None,
    /// The desktop speaks the captions itself.
    Narrated(Narrator),
    /// The agent sends audio.
    Received,
}

pub(crate) struct Downlink {
    pub(crate) shared: Arc<Shared>,
    pub(crate) acts: mpsc::Sender<Act>,
    /// What the notch shows.
    pub(crate) state: watch::Sender<AgentState>,
    pub(crate) speaker: Option<Speaker>,
    pub(crate) voice: Voice,
}

impl Downlink {
    /// Runs until the agent is gone.
    pub(crate) async fn run(
        self,
        mut messages: mpsc::Receiver<AgentMessage>,
        mut speech: mpsc::Receiver<AudioChunk>,
    ) {
        let mut poll = interval(POLL);
        poll.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut agent = AgentState::Idle;
        let mut sentences = Sentences::default();
        let mut known = self.shared.hushes();
        // After an interruption, words that were already on their way are not spoken.
        let mut hushed = false;
        let mut hush = |hushed: &mut bool, sentences: &mut Sentences| {
            let now = self.shared.hushes();
            if now != known {
                known = now;
                *hushed = true;
                *sentences = Sentences::default();
            }
        };
        loop {
            tokio::select! {
                message = messages.recv() => {
                    hush(&mut hushed, &mut sentences);
                    match message {
                        None => return,
                        Some(AgentMessage::State { state }) => {
                            agent = state;
                            hushed = false;
                            if state == AgentState::Listening {
                                // Nobody can speak to someone who goes on talking.
                                self.shared.hush();
                            }
                            if let (Voice::Narrated(narrator), true) =
                                (&self.voice, state != AgentState::Idle)
                            {
                                narrator.prepare();
                            }
                        }
                        Some(AgentMessage::Caption(caption)) => {
                            self.shared.note(&caption);
                            if caption.speaker == Who::Agent && !hushed {
                                self.narrate(&caption, &mut sentences);
                            }
                            self.shared.bus.publish(Event::Caption(caption));
                        }
                        Some(AgentMessage::Act { id, action, after_output, generation, display }) => {
                            let act = Act { id, action, after_output, generation, display };
                            if self.acts.send(act).await.is_err() {
                                return;
                            }
                        }
                        Some(AgentMessage::Query { id, query }) => {
                            self.shared.find(id, query);
                        }
                        Some(AgentMessage::HeardEnough { id }) => self.shared.listening.end(id),
                        Some(AgentMessage::Sheet { part }) => {
                            self.shared.bus.publish(Event::Sheet { part });
                        }
                        Some(AgentMessage::Hearing { text }) => {
                            self.shared.bus.publish(Event::Hearing { text });
                        }
                        Some(AgentMessage::Feeling { feeling }) => {
                            self.shared.bus.publish(Event::Feeling { feeling });
                        }
                        Some(AgentMessage::Queue { tasks }) => {
                            self.shared.bus.publish(Event::Queue { tasks });
                        }
                        Some(AgentMessage::Stop { then, generation }) => {
                            self.shared.stop_for(then, generation);
                        }
                        Some(AgentMessage::Used { tokens }) => {
                            self.shared.bus.publish(Event::Used { tokens });
                        }
                        Some(AgentMessage::Waiting { service, seconds }) => {
                            self.shared.bus.publish(Event::Waiting { service, seconds });
                        }
                        Some(AgentMessage::Problem { message }) => {
                            self.shared.bus.publish(Event::Problem { message });
                        }
                    }
                }
                Some(chunk) = speech.recv() => {
                    hush(&mut hushed, &mut sentences);
                    if let (Voice::Received, Some(speaker), false) =
                        (&self.voice, &self.speaker, hushed)
                    {
                        speaker.play(&chunk);
                    }
                }
                _ = poll.tick() => {}
            }
            self.show(visible(agent, self.is_talking()));
        }
    }

    fn narrate(&self, caption: &Caption, sentences: &mut Sentences) {
        let Voice::Narrated(narrator) = &self.voice else { return };
        let hushes = self.shared.hushes();
        let mut ready = sentences.push(&caption.delta);
        if caption.done {
            ready.extend(sentences.finish());
        }
        for sentence in ready {
            narrator.say(sentence, hushes);
        }
    }

    fn is_talking(&self) -> bool {
        self.speaker.as_ref().is_some_and(Speaker::is_playing)
            || matches!(&self.voice, Voice::Narrated(narrator) if narrator.is_busy())
    }

    fn show(&self, state: AgentState) {
        let changed = self.state.send_if_modified(|shown| {
            let changed = *shown != state;
            *shown = state;
            changed
        });
        if changed {
            self.shared.bus.publish(Event::State { state });
        }
    }
}

/// The agent finishes a sentence long before the speakers do.
const fn visible(agent: AgentState, talking: bool) -> AgentState {
    match agent {
        AgentState::Idle | AgentState::Thinking if talking => AgentState::Speaking,
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dex_looks_like_it_is_speaking_until_the_sound_stops() {
        assert_eq!(visible(AgentState::Idle, true), AgentState::Speaking);
        assert_eq!(visible(AgentState::Thinking, true), AgentState::Speaking);
        assert_eq!(visible(AgentState::Listening, true), AgentState::Listening);
        assert_eq!(visible(AgentState::Idle, false), AgentState::Idle);
    }
}
