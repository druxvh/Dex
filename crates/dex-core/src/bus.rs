//! The event bus that connects the four loops.

use tokio::sync::broadcast;

use crate::event::Event;

/// Events a slow subscriber may fall behind by before it starts missing them.
const CAPACITY: usize = 256;

/// Fans events out to every subscriber.
#[derive(Debug, Clone)]
pub struct EventBus {
    sender: broadcast::Sender<Event>,
}

impl Default for EventBus {
    fn default() -> Self {
        Self { sender: broadcast::Sender::new(CAPACITY) }
    }
}

impl EventBus {
    /// Publishes an event. Never blocks, and does nothing if nobody is listening.
    pub fn publish(&self, event: Event) {
        // An error only means there are no subscribers right now.
        let _ = self.sender.send(event);
    }

    /// Subscribes to every event published from now on.
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.sender.subscribe()
    }
}
