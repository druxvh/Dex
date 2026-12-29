//! Questions of the agent that the box can answer.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use dex_core::action::ActionId;
use tokio::sync::oneshot;
use tokio::time::timeout;

/// How long the box may take. It first looks up what money is worth today, if that matters.
const PATIENCE: Duration = Duration::from_millis(1_500);

/// Holds the one question that waits for the box, if any. The agent asks one after the other.
#[derive(Debug, Default)]
pub(crate) struct Lookups {
    pending: Mutex<Option<(ActionId, oneshot::Sender<Option<String>>)>>,
    are_offered: AtomicBool,
}

impl Lookups {
    /// Notes that there is a box.
    pub(crate) fn offer(&self) {
        self.are_offered.store(true, Ordering::Relaxed);
    }

    pub(crate) fn are_offered(&self) -> bool {
        self.are_offered.load(Ordering::Relaxed)
    }

    /// Opens a question. Returns what Dex is to say, or `None` if the box does not know or does not
    /// react.
    pub(crate) fn ask(&self, id: ActionId) -> impl Future<Output = Option<String>> + Send + use<> {
        let (answer, answered) = oneshot::channel();
        *self.pending.lock().unwrap_or_else(PoisonError::into_inner) = Some((id, answer));
        async { timeout(PATIENCE, answered).await.ok()?.ok()? }
    }

    /// Answers a question, unless there is another one by now.
    pub(crate) fn answer(&self, id: ActionId, say: Option<String>) {
        let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((_, answer)) = pending.take_if(|(asked, _)| *asked == id) {
            // Nobody waits any more if this fails.
            let _ = answer.send(say);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn an_answer_only_counts_for_its_own_question() {
        let lookups = Lookups::default();
        let first = lookups.ask(ActionId(1));
        let second = lookups.ask(ActionId(2));
        lookups.answer(ActionId(1), Some("too late".into()));
        lookups.answer(ActionId(2), Some("That is 4.".into()));
        assert_eq!(first.await, None);
        assert_eq!(second.await.as_deref(), Some("That is 4."));
    }

    #[tokio::test(start_paused = true)]
    async fn nobody_waits_long_for_a_box_that_does_not_react() {
        let lookups = Lookups::default();
        let from = tokio::time::Instant::now();
        assert_eq!(lookups.ask(ActionId(1)).await, None);
        assert_eq!(from.elapsed(), PATIENCE);
        lookups.answer(ActionId(1), Some("too late".into()));
    }
}
