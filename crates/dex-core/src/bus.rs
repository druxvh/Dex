//! The event bus that connects the four loops, and the action log.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};

use tokio::sync::broadcast;

use crate::action::Action;
use crate::event::{ActionRecord, ActionStatus, Event};

/// Events a slow subscriber may fall behind by before it starts missing them.
const CAPACITY: usize = 256;

/// Actions kept for the activity list.
const LOG_LENGTH: usize = 200;

/// Fans events out to every subscriber and remembers recent actions, but not typed text.
#[derive(Debug, Clone)]
pub struct EventBus {
    sender: broadcast::Sender<Event>,
    log: Arc<Mutex<VecDeque<ActionRecord>>>,
}

impl Default for EventBus {
    fn default() -> Self {
        Self {
            sender: broadcast::Sender::new(CAPACITY),
            log: Arc::new(Mutex::new(VecDeque::with_capacity(LOG_LENGTH))),
        }
    }
}

impl EventBus {
    /// Publishes an event. Never blocks, and does nothing if nobody is listening.
    pub fn publish(&self, event: Event) {
        if let Event::Action(record) = &event {
            self.remember(record);
        }
        // An error only means there are no subscribers right now.
        let _ = self.sender.send(event);
    }

    /// Subscribes to every event published from now on.
    #[must_use]
    pub fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.sender.subscribe()
    }

    /// Returns recent actions, oldest first.
    #[must_use]
    pub fn recent_actions(&self) -> Vec<ActionRecord> {
        self.log.lock().unwrap_or_else(PoisonError::into_inner).iter().cloned().collect()
    }

    fn remember(&self, record: &ActionRecord) {
        let mut record = record.clone();
        if let Action::Type { text } = &mut record.action {
            text.clear(); // the summary says how long it was
        }
        let mut log = self.log.lock().unwrap_or_else(PoisonError::into_inner);
        // Every session counts from the start, so an id only means the same action as long as
        // that one is open.
        let open = log.iter_mut().rev().find(|known| {
            known.id == record.id && matches!(known.status, ActionStatus::AwaitingApproval { .. })
        });
        if let Some(open) = open {
            *open = record;
            return;
        }
        if log.len() == LOG_LENGTH {
            log.pop_front();
        }
        log.push_back(record);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::action::ActionId;
    use crate::safety::Reason;

    fn record(id: u64, status: ActionStatus) -> Event {
        Event::Action(ActionRecord {
            id: ActionId(id),
            action: Action::ClearOverlay,
            summary: Action::ClearOverlay.to_string(),
            status,
        })
    }

    #[test]
    fn log_keeps_the_latest_status_of_the_latest_actions() {
        let bus = EventBus::default();
        for id in 0..249 {
            bus.publish(record(id, ActionStatus::Cancelled));
        }
        let reason = Reason::RiskyTarget;
        bus.publish(record(249, ActionStatus::AwaitingApproval { reason }));
        bus.publish(record(249, ActionStatus::Done));

        let log = bus.recent_actions();
        assert_eq!(log.len(), LOG_LENGTH);
        assert_eq!(log[0].id, ActionId(50));
        assert_eq!(log[LOG_LENGTH - 1].status, ActionStatus::Done);
    }

    #[test]
    fn log_keeps_earlier_sessions_apart() {
        let bus = EventBus::default();
        bus.publish(record(1, ActionStatus::Done));
        bus.publish(record(1, ActionStatus::Cancelled));
        assert_eq!(bus.recent_actions().len(), 2);
    }

    #[test]
    fn log_forgets_typed_text() {
        let bus = EventBus::default();
        let action = Action::Type { text: "hunter2".into() };
        let summary = action.to_string();
        let status = ActionStatus::Done;
        bus.publish(Event::Action(ActionRecord { id: ActionId(1), action, summary, status }));
        let log = format!("{:?}", bus.recent_actions());
        assert!(!log.contains("hunter2") && log.contains("Type 7 characters"), "{log}");
    }
}
