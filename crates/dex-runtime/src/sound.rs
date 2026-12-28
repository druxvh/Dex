//! Lets the agent hear what the Mac plays, when the user asks for it.
//!
//! The sound goes to nobody but the agent in this process, and to the speech recognition that the
//! user has chosen. The notch shows that it does, for as long as it does.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use dex_core::action::ActionId;
use dex_core::event::{Event, Finding};
use dex_core::kill::Generation;
use dex_core::media::AudioChunk;
use dex_perception::loopback::{self, Access, LoopbackError, Recording};
use dex_transport::Uplink;
use tokio::sync::mpsc;
use tokio::task::spawn_blocking;
use tokio_util::sync::CancellationToken;
use tracing::warn;

use crate::{Session, Shared};

/// Pieces that may wait for the agent, of a tenth of a second each.
const BUFFER: usize = 50;

/// What to do if the user has not allowed it.
const DENIED: &str = "allow Dex under System Settings, Privacy & Security, Screen & System Audio \
                      Recording, and ask again";
const REMOTE: &str = "Dex can only listen to this Mac if it thinks on it as well";

/// The one recording there can be at a time.
#[derive(Debug, Default)]
pub(crate) struct Listening(Mutex<Current>);

#[derive(Debug, Default)]
struct Current {
    /// How many there have been. The last one has this number.
    count: u64,
    /// What the agent knows that one by.
    id: Option<ActionId>,
    /// Ends it.
    over: Option<CancellationToken>,
}

impl Listening {
    fn current(&self) -> MutexGuard<'_, Current> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ends the recording, whichever it is.
    pub(crate) fn end_any(&self) {
        if let Some(over) = self.current().over.take() {
            over.cancel();
        }
    }

    /// Ends one recording, unless another one has begun already.
    pub(crate) fn end(&self, id: ActionId) {
        let mut current = self.current();
        if current.id == Some(id)
            && let Some(over) = current.over.take()
        {
            over.cancel();
        }
    }

    /// Ends the last recording. The next one has this number, and goes on until the token is
    /// cancelled.
    ///
    /// Returns `None` if nobody wants it any more. Whoever stops Dex first makes that so, and then
    /// calls [`Self::end_any`], so one of the two always notices the other.
    fn begin(
        &self,
        id: ActionId,
        session: &CancellationToken,
        is_wanted: impl FnOnce() -> bool,
    ) -> Option<(u64, CancellationToken)> {
        let mut current = self.current();
        // Two of them can wait for the answer to the same question of macOS.
        let is_late = current.over.as_ref().is_some_and(|over| !over.is_cancelled())
            && current.id.is_some_and(|last| last.0 > id.0);
        if is_late || !is_wanted() {
            return None;
        }
        let over = session.child_token();
        if let Some(last) = current.over.replace(over.clone()) {
            last.cancel();
        }
        (current.count, current.id) = (current.count + 1, Some(id));
        Some((current.count, over))
    }

    /// Does something unless another recording has begun after this one.
    fn if_last(&self, number: u64, act: impl FnOnce()) {
        let current = self.current();
        if current.count == number {
            act();
        }
    }
}

/// Starts to send the agent what other applications play. Asks the user for permission first, who is
/// there and has just asked for this. That can take a while, and by then they may have changed their
/// mind.
pub(crate) async fn share(
    shared: &Arc<Shared>,
    session: &Session,
    id: ActionId,
    generation: Generation,
) -> Finding {
    let refused = |message: &str| Finding::Refused { message: message.to_owned() };
    if session.is_remote {
        return refused(REMOTE);
    }
    let access = spawn_blocking(loopback::request).await.unwrap_or(Access::Unasked);
    match access {
        Access::Allowed => {}
        Access::Unsupported => return refused(&LoopbackError::Unsupported.to_string()),
        Access::Denied | Access::Unasked => return refused(DENIED),
    }
    let is_wanted = || !shared.kill.is_stale(generation);
    if !is_wanted() {
        return Finding::Nothing;
    }
    let (pieces, recorded) = mpsc::channel(BUFFER);
    let recording = spawn_blocking(move || {
        loopback::record(move |piece| {
            // If the agent is slower than the sound, it misses some of it.
            let _ = pieces.try_send(piece);
        })
    });
    match recording.await {
        Ok(Ok(recording)) => {
            let Some((number, over)) = shared.listening.begin(id, &session.ended, is_wanted) else {
                let _ = spawn_blocking(move || drop::<Recording>(recording)).await;
                return Finding::Nothing;
            };
            let (shared, uplink) = (Arc::clone(shared), session.uplink.clone());
            session.runtime.spawn(async move {
                let show = |on| {
                    let publish = || shared.bus.publish(Event::Sound { on });
                    // The one before can take longer to end than this one to begin.
                    shared.listening.if_last(number, publish);
                };
                show(true);
                pass_on(recorded, &uplink, &over).await;
                // Closing it can take a moment.
                let _ = spawn_blocking(move || drop::<Recording>(recording)).await;
                show(false);
            });
            Finding::Sound
        }
        Ok(Err(error)) => {
            warn!(%error);
            refused(&error.to_string())
        }
        Err(error) => {
            warn!(%error, "could not record");
            Finding::Nothing
        }
    }
}

async fn pass_on(
    mut recorded: mpsc::Receiver<AudioChunk>,
    uplink: &mpsc::Sender<Uplink>,
    over: &CancellationToken,
) {
    loop {
        let piece = tokio::select! {
            biased;
            () = over.cancelled() => return,
            piece = recorded.recv() => piece,
        };
        let Some(piece) = piece else { return };
        if uplink.send(Uplink::Sound(piece)).await.is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use dex_core::media::MIC_SAMPLE_RATE;

    use super::*;

    #[tokio::test]
    async fn nothing_is_passed_on_once_it_is_over() {
        let listening = Listening::default();
        let session = CancellationToken::new();
        let (first, over) = listening.begin(ActionId(1), &session, || true).unwrap();
        let (pieces, recorded) = mpsc::channel(8);
        let (uplink, mut agent) = mpsc::channel(8);
        let passing = tokio::spawn({
            let over = over.clone();
            async move { pass_on(recorded, &uplink, &over).await }
        });
        let piece = AudioChunk { sample_rate: MIC_SAMPLE_RATE, samples: vec![1; 10].into() };
        pieces.send(piece.clone()).await.unwrap();
        assert_eq!(agent.recv().await, Some(Uplink::Sound(piece.clone())));

        // Another recording ends this one, and so does whoever wants no more of it.
        let (second, next) = listening.begin(ActionId(2), &session, || true).unwrap();
        assert!(over.is_cancelled() && !next.is_cancelled());
        let mut shows = Vec::new();
        for number in [first, second] {
            listening.if_last(number, || shows.push(number));
        }
        assert_eq!(shows, [second], "the notch must not say that it is over");
        passing.await.unwrap();
        assert!(pieces.send(piece).await.is_err());
        assert_eq!(agent.recv().await, None);
        listening.end(ActionId(1));
        assert!(!next.is_cancelled(), "that was about the one before");
        listening.end(ActionId(2));
        assert!(next.is_cancelled());
        assert!(
            listening.begin(ActionId(3), &session, || false).is_none(),
            "nobody wants it any more"
        );
        let (_, last) = listening.begin(ActionId(4), &session, || true).unwrap();
        assert!(listening.begin(ActionId(3), &session, || true).is_none(), "it comes too late");
        session.cancel();
        assert!(last.is_cancelled(), "the session is over");
    }
}
