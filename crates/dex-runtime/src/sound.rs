//! Lets the agent hear what the Mac plays, when the user asks for it.
//!
//! The sound goes to nobody but the agent in this process, and to the speech recognition that the
//! user has chosen. The notch shows that it does, for as long as it does.

use std::sync::{Mutex, PoisonError};

use dex_core::event::{Event, Finding};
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
pub(crate) struct Listening(Mutex<Option<CancellationToken>>);

impl Listening {
    /// Ends the recording, if there is one.
    pub(crate) fn end(&self) {
        if let Some(over) = self.0.lock().unwrap_or_else(PoisonError::into_inner).take() {
            over.cancel();
        }
    }

    /// Ends the last recording. The next one goes on until the token is cancelled.
    fn begin(&self, session: &CancellationToken) -> CancellationToken {
        let over = session.child_token();
        let mut current = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(last) = current.replace(over.clone()) {
            last.cancel();
        }
        over
    }
}

/// Starts to send the agent what other applications play. Asks the user for permission first, who is
/// there and has just asked for this.
pub(crate) async fn share(shared: &Shared, session: &Session) -> Finding {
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
    let (pieces, recorded) = mpsc::channel(BUFFER);
    let recording = spawn_blocking(move || {
        loopback::record(move |piece| {
            // If the agent is slower than the sound, it misses some of it.
            let _ = pieces.try_send(piece);
        })
    });
    match recording.await {
        Ok(Ok(recording)) => {
            let over = shared.listening.begin(&session.ended);
            let (bus, uplink) = (shared.bus.clone(), session.uplink.clone());
            session.runtime.spawn(async move {
                bus.publish(Event::Sound { on: true });
                pass_on(recorded, &uplink, &over).await;
                // Closing it can take a moment.
                let _ = spawn_blocking(move || drop::<Recording>(recording)).await;
                bus.publish(Event::Sound { on: false });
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
        let over = listening.begin(&session);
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
        let next = listening.begin(&session);
        assert!(over.is_cancelled() && !next.is_cancelled());
        passing.await.unwrap();
        assert!(pieces.send(piece).await.is_err());
        assert_eq!(agent.recv().await, None);
        listening.end();
        assert!(next.is_cancelled());
        let last = listening.begin(&session);
        session.cancel();
        assert!(last.is_cancelled(), "the session is over");
    }
}
