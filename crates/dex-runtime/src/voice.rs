//! Speaks captions with the operating system's own voice.
//!
//! Its audio is played through Dex's own output instead of letting the system play it, because
//! the echo canceller has to know what comes out of the speakers.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use dex_core::event::Event;
use dex_core::media::AudioChunk;
use dex_perception::audio::Speaker;
use tokio::sync::mpsc;
use tokio::time::Instant;

use crate::Shared;
use crate::say::{Say, SayError};

/// The system unloads a voice that was not used for a while. Then the first words take a second
/// longer.
const COLD: Duration = Duration::from_secs(10);

/// Queues sentences for speaking.
#[derive(Debug)]
pub(crate) struct Narrator {
    jobs: mpsc::UnboundedSender<Job>,
    /// Sentences that are queued or being rendered.
    unspoken: Arc<AtomicUsize>,
}

#[derive(Debug)]
enum Job {
    /// Dex will have something to say soon.
    Prepare,
    Say {
        text: String,
        /// How often Dex had been silenced when this was to be said.
        hushes: u64,
    },
}

impl Narrator {
    /// Returns the narrator and the loop that does its work.
    pub(crate) fn new(
        shared: Arc<Shared>,
        speaker: Speaker,
    ) -> (Self, impl Future<Output = ()> + Send) {
        let (jobs, queue) = mpsc::unbounded_channel();
        let unspoken = Arc::new(AtomicUsize::new(0));
        let work = narrate(shared, speaker, queue, Arc::clone(&unspoken));
        (Self { jobs, unspoken }, work)
    }

    /// Speaks `text` after everything already queued, unless Dex is silenced before that.
    pub(crate) fn say(&self, text: String, hushes: u64) {
        self.unspoken.fetch_add(1, Ordering::Relaxed);
        if self.jobs.send(Job::Say { text, hushes }).is_err() {
            self.unspoken.fetch_sub(1, Ordering::Relaxed);
        }
    }

    /// Gets the voice ready, because an answer comes soon.
    pub(crate) fn prepare(&self) {
        // Without the other end nothing is said either.
        let _ = self.jobs.send(Job::Prepare);
    }

    /// Returns whether something still has to be rendered.
    pub(crate) fn is_busy(&self) -> bool {
        self.unspoken.load(Ordering::Relaxed) > 0
    }
}

async fn narrate(
    shared: Arc<Shared>,
    speaker: Speaker,
    mut queue: mpsc::UnboundedReceiver<Job>,
    unspoken: Arc<AtomicUsize>,
) {
    let mut complained = false;
    // If this fails, so will the next attempt, and that one is reported.
    let mut ready = Say::start().ok();
    let mut used: Option<Instant> = None;
    while let Some(job) = queue.recv().await {
        let Job::Say { text, hushes } = job else {
            if used.is_none_or(|used| used.elapsed() > COLD) {
                used = Some(Instant::now());
                tokio::spawn(warm_up());
            }
            continue;
        };
        if shared.hushes() == hushes {
            let play = |chunk: &_| {
                if shared.hushes() == hushes {
                    speaker.play(chunk);
                }
                let is_wanted = shared.hushes() == hushes;
                if !is_wanted {
                    speaker.silence(); // it came in between
                }
                is_wanted
            };
            if let Err(error) = speak(&text, ready.take(), play).await
                && !complained
            {
                complained = true;
                let message = format!("The system voice does not work: {error}");
                shared.bus.publish(Event::Problem { message });
            }
            ready = Say::start().ok();
            used = Some(Instant::now());
        }
        // Only now, so there is no gap between "being rendered" and "playing".
        unspoken.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Speaks with the voice that is ready, or with another one if it has gone meanwhile.
async fn speak(
    text: &str,
    ready: Option<Say>,
    mut play: impl FnMut(&AudioChunk) -> bool,
) -> Result<(), SayError> {
    if let Some(say) = ready {
        let mut is_heard = false;
        let outcome = say
            .speak(text, |chunk| {
                is_heard = true;
                play(chunk)
            })
            .await;
        if outcome.is_ok() || is_heard {
            return outcome;
        }
    }
    Say::start()?.speak(text, play).await
}

/// Makes the system load its voice, by saying something that nobody hears.
async fn warm_up() {
    if let Ok(say) = Say::start() {
        // It is reported when there is something to say.
        let _ = say.speak("Hm.", |_| true).await;
    }
}
