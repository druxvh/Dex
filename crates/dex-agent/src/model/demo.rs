//! A scripted agent, so Dex can be tried and tested without a key.

use std::time::Duration;

use dex_core::action::Action;
use dex_core::geometry::{Point, Rect};
use tokio::sync::mpsc;

use super::{Next, Report, ToolCall};

const WORD_PAUSE: Duration = Duration::from_millis(70);

const OPENING: &str = "Hi, I'm Dex. No model is connected yet, so this is a scripted demo. \
When you ask where something is, I can point at it, like this.";
const CLOSING: &str = "Add your own API key in Settings and I'll do it for real.";

/// Progress through the script.
#[derive(Debug, Default)]
pub struct Turn {
    step: usize,
}

impl Turn {
    pub(super) async fn step(&mut self, reports: &mpsc::Sender<Report>) -> Vec<ToolCall> {
        self.step += 1;
        match self.step {
            1 => {
                speak(OPENING, reports).await;
                let corner = |x, y| Point::new(x, y).expect("the script uses valid positions");
                let (from, size) = (corner(0.36, 0.42), corner(0.28, 0.16));
                let area = Rect { x: from.x, y: from.y, width: size.x, height: size.y };
                vec![ToolCall {
                    id: "demo".into(),
                    actions: Ok(vec![Action::Annotate { area, label: Some("Right here".into()) }]),
                    next: Next::Continue,
                }]
            }
            2 => {
                speak(CLOSING, reports).await;
                let actions = Ok(vec![Action::ClearOverlay]);
                vec![ToolCall { id: "clear".into(), actions, next: Next::Continue }]
            }
            _ => Vec::new(),
        }
    }
}

async fn speak(text: &str, reports: &mpsc::Sender<Report>) {
    for word in text.split_inclusive(' ') {
        // The receiver only goes away when the turn is cancelled.
        let _ = reports.send(Report::Text(word.to_owned())).await;
        tokio::time::sleep(WORD_PAUSE).await;
    }
}
