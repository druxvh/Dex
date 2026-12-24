//! Questions waiting for the user's yes or no.

use std::sync::{Mutex, PoisonError};

use dex_core::action::ActionId;
use tokio::sync::oneshot;

/// Holds the one action that is waiting for the user, if any.
///
/// Actions run one at a time, so there is never more than one question.
#[derive(Debug, Default)]
pub(crate) struct Approvals {
    pending: Mutex<Option<(ActionId, oneshot::Sender<bool>)>>,
}

impl Approvals {
    /// Opens a question. The answer arrives through the returned channel.
    pub(crate) fn ask(&self, id: ActionId) -> oneshot::Receiver<bool> {
        let (answer, answered) = oneshot::channel();
        *self.pending.lock().unwrap_or_else(PoisonError::into_inner) = Some((id, answer));
        answered
    }

    /// Answers a question. Returns `false` if `id` is not the action being asked about, so
    /// a late answer can never approve a different action.
    pub(crate) fn resolve(&self, id: ActionId, approve: bool) -> bool {
        let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
        match pending.take_if(|(asked, _)| *asked == id) {
            // Fails if the question was withdrawn in the meantime.
            Some((_, answer)) => answer.send(approve).is_ok(),
            None => false,
        }
    }
}
