//! Measures how long Dex takes for everyday tasks, on this computer and with the chosen model.
//!
//! `open -a Dex --args --speed-test` works on all of them, one after the other. It is Dex as
//! always, with the same settings and the same safety gate, so whoever starts it sees it work. Only
//! the microphone is off.
//! With `--speed-test=3` it only does the first three.
//! The tasks change nothing of the user's, and open nothing that is likely to show something private:
//! the model sees the screen.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::Context as _;
use dex_core::event::{ActionRecord, ActionStatus, AgentState, Event, Speaker};
use dex_core::settings::Settings;
use dex_runtime::Engine;
use tauri::{AppHandle, Manager as _};
use tokio::sync::broadcast::Receiver;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::{Instant, sleep, timeout};

use crate::Dex;

const FLAG: &str = "--speed-test";
const FILE: &str = "speed-test.txt";

const TASKS: [&str; 13] = [
    "Open Safari",
    "Open Safari, Clock and Calculator",
    "Work out 47 times 19 with the Calculator",
    "What does the Calculator show now?",
    "Open TextEdit and make a new document",
    "Write into it: Dex was here",
    "Summarise this document and tell me who was here",
    "Open Wikipedia's page about Mount Everest",
    "Scroll down a little",
    "Search YouTube for lofi music",
    "Open System Settings and show the Displays page",
    "Open the Calculator, and then go back to System Settings",
    "Open the Calculator",
];

/// Time for the first picture of the screen.
const WARM_UP: Duration = Duration::from_secs(3);
/// Pause between tasks. Free plans only allow a few requests a minute.
const PAUSE: Duration = Duration::from_secs(6);
/// Longest time for a task.
const LIMIT: Duration = Duration::from_secs(120);

/// Returns with how many tasks Dex was started for this, if it was.
pub(crate) fn wanted() -> Option<usize> {
    std::env::args().find_map(|argument| count(&argument))
}

fn count(argument: &str) -> Option<usize> {
    match argument.strip_prefix(FLAG)? {
        "" => Some(TASKS.len()),
        number => number.strip_prefix('=')?.parse().ok(),
    }
}

/// Returns the settings to work with: the user's own, except that Dex does not listen while it is
/// measured. What somebody says in the room would become one more task.
pub(crate) fn adapt(settings: Settings) -> Settings {
    if wanted().is_some() { without_ears(settings) } else { settings }
}

fn without_ears(settings: Settings) -> Settings {
    Settings { transcriber: None, ..settings }
}

/// Works on the first `count` tasks, writes down the times and shows them.
pub(crate) async fn run(app: AppHandle, count: usize) -> anyhow::Result<()> {
    crate::start(&app).await;
    let engine = &app.state::<Dex>().engine;
    if !engine.is_wanted() {
        return Ok(()); // the user has been told why
    }
    sleep(WARM_UP).await;
    let mut events = engine.bus().subscribe();
    let mut results = Vec::new();
    for task in TASKS.into_iter().take(count) {
        results.push((task, measure(engine, task, &mut events).await));
        sleep(PAUSE).await;
    }
    engine.stop();

    let settings = app.state::<Dex>().store.settings();
    let model = settings.model.map_or_else(|| "the demo".to_owned(), |model| model.model);
    let version = &app.package_info().version;
    let title = format!("Dex {version} with {model}, {:?}", settings.control);
    let file: PathBuf = app.path().app_data_dir()?.join(FILE);
    tokio::fs::write(&file, report(&title, &results))
        .await
        .context("the results were not saved")?;
    tokio::process::Command::new("open").arg("-t").arg(&file).status().await?;
    Ok(())
}

async fn measure(engine: &Engine, task: &str, events: &mut Receiver<Event>) -> Stopwatch {
    // What is left of the last task.
    while events.try_recv().is_ok() {}
    let mut watch = Stopwatch::new(Instant::now());
    if !engine.ask(task.to_owned()).await {
        return watch;
    }
    let work = async {
        loop {
            match events.recv().await {
                Ok(event) if watch.see(&event, Instant::now()) => return,
                Ok(_) | Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => return,
            }
        }
    };
    if timeout(LIMIT, work).await.is_err() {
        engine.stop_now();
    }
    watch
}

/// Follows one task.
#[derive(Debug, Clone)]
struct Stopwatch {
    asked: Instant,
    /// Time that a server made Dex wait. It says something about the plan, not about Dex.
    waited: Duration,
    /// The first word or action.
    first: Option<Duration>,
    /// The last one.
    last: Duration,
    actions: usize,
    failed: usize,
    /// What the model cost, or `None` if its server does not say. Nothing if it was not asked.
    tokens: Option<u32>,
    has_begun: bool,
    is_done: bool,
    /// It was stopped, or something went wrong.
    is_broken: bool,
}

impl Stopwatch {
    const fn new(asked: Instant) -> Self {
        Self {
            asked,
            waited: Duration::ZERO,
            first: None,
            last: Duration::ZERO,
            actions: 0,
            failed: 0,
            tokens: Some(0),
            has_begun: false,
            is_done: false,
            is_broken: false,
        }
    }

    /// Notes what `event` says about the task, and returns whether that was the end of it.
    fn see(&mut self, event: &Event, now: Instant) -> bool {
        let is_sign = match event {
            Event::Caption(caption) => caption.speaker == Speaker::Agent,
            Event::Action(ActionRecord { status, .. }) => {
                match status {
                    ActionStatus::Done => self.actions += 1,
                    ActionStatus::Running | ActionStatus::AwaitingApproval { .. } => {}
                    _ => self.failed += 1,
                }
                true
            }
            Event::Waiting { seconds, .. } => {
                self.waited += Duration::from_secs(u64::from(*seconds));
                false
            }
            Event::Used { tokens } => {
                let sum = |before: u32| tokens.map(|tokens| before.saturating_add(tokens));
                self.tokens = self.tokens.and_then(sum);
                false
            }
            Event::Problem { .. } | Event::Killed => {
                // The old request is cancelled when a new one arrives.
                self.is_broken |= self.has_begun;
                false
            }
            Event::State { state: AgentState::Idle } => {
                self.is_done = self.has_begun;
                return self.is_done;
            }
            Event::State { .. } => {
                self.has_begun = true;
                false
            }
            _ => false,
        };
        if is_sign {
            self.last = now.duration_since(self.asked).saturating_sub(self.waited);
            self.first.get_or_insert(self.last);
        }
        false
    }

    const fn is_good(&self) -> bool {
        self.is_done && !self.is_broken
    }
}

/// Writes a table for people.
fn report(title: &str, results: &[(&str, Stopwatch)]) -> String {
    let mut text = format!("{title}\n\nReacts     Done  Actions  Failed  Tokens  Task\n");
    let seconds = |time: Duration| format!("{:.1} s", time.as_secs_f32());
    for (task, watch) in results {
        let first = watch.first.map_or_else(|| "-".to_owned(), seconds);
        let done = if watch.is_good() { seconds(watch.last) } else { "stopped".to_owned() };
        let (actions, failed) = (watch.actions, watch.failed);
        let tokens = watch.tokens.map_or_else(|| "?".to_owned(), |tokens| tokens.to_string());
        // Writing to a string cannot fail.
        let _ = writeln!(text, "{first:>6} {done:>8} {actions:>8} {failed:>7} {tokens:>7}  {task}");
    }
    let good = || results.iter().map(|(_, watch)| watch).filter(|watch| watch.is_good());
    let total: Duration = good().map(|watch| watch.last).sum();
    let waited: Duration = results.iter().map(|(_, watch)| watch.waited).sum();
    let _ = write!(
        text,
        "\n{} of {} tasks ended by themselves, in {} together. Not included: {} in which the \
         model's server made Dex wait.\nThe table cannot tell whether Dex did the right thing. \
         That is what you saw.\n",
        good().count(),
        results.len(),
        seconds(total),
        seconds(waited),
    );
    text
}

#[cfg(test)]
mod tests {
    use dex_core::action::{Action, ActionId};
    use dex_core::event::Caption;
    use dex_core::safety::ControlMode;
    use dex_core::settings::{Transcriber, Voice};
    use dex_runtime::Keys;

    use super::*;

    #[test]
    fn only_the_ears_are_off_while_dex_is_measured() {
        let transcriber = Transcriber { base_url: "http://localhost".into(), model: "a".into() };
        let deaf = Settings { control: ControlMode::FullControl, ..Settings::default() };
        let settings = Settings { transcriber: Some(transcriber), ..deaf.clone() };
        assert_eq!(without_ears(settings.clone()), deaf);
        assert_eq!(adapt(settings.clone()), settings, "otherwise Dex hears as always");
    }

    #[tokio::test(start_paused = true)]
    async fn the_demo_can_be_measured_twice() {
        let settings = Settings { voice: Voice::Silent, ..Settings::default() };
        let engine = Engine::default();
        engine.start(&settings, &Keys::new()).await.unwrap();
        let mut events = engine.bus().subscribe();
        for _ in 0..2 {
            let watch = measure(&engine, "where is it?", &mut events).await;
            assert!(watch.is_good(), "{watch:?}");
            assert_eq!((watch.actions, watch.failed), (2, 0));
            let first = watch.first.unwrap();
            assert!(first < watch.last && watch.last < LIMIT, "{watch:?}");
        }
        engine.stop();
        let watch = measure(&engine, "where is it?", &mut events).await;
        assert!(!watch.is_good(), "nobody was there");
    }

    fn state(state: AgentState) -> Event {
        Event::State { state }
    }

    fn action(status: ActionStatus) -> Event {
        let (id, action) = (ActionId(1), Action::ClearOverlay);
        Event::Action(ActionRecord { id, action, summary: String::new(), status })
    }

    #[test]
    fn can_be_asked_for_the_first_tasks_only() {
        assert_eq!(count("--speed-test"), Some(TASKS.len()));
        assert_eq!(count("--speed-test=3"), Some(3));
        for other in ["--speed-test=all", "--speed-tests", "speed-test"] {
            assert_eq!(count(other), None, "{other}");
        }
    }

    #[test]
    fn a_task_lasts_from_the_request_to_the_last_thing_dex_does() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut watch = Stopwatch::new(start);
        assert!(!watch.see(&Event::Killed, at(0)), "asking ends what was going on before");
        assert!(!watch.see(&state(AgentState::Idle), at(0)), "that is the task before");
        assert!(!watch.see(&state(AgentState::Thinking), at(0)));
        let waiting = Event::Waiting { service: "Gemini".into(), seconds: 10 };
        assert!(!watch.see(&waiting, at(1)));
        for tokens in [Some(900), Some(100)] {
            assert!(!watch.see(&Event::Used { tokens }, at(11)), "a cost is no reaction");
        }
        assert!(!watch.see(&action(ActionStatus::Running), at(12)));
        assert!(!watch.see(&action(ActionStatus::Done), at(13)));
        let failed = ActionStatus::Failed { message: "gone".into() };
        assert!(!watch.see(&action(failed), at(14)));
        let words = Caption { speaker: Speaker::Agent, delta: "Done.".into(), done: true };
        assert!(!watch.see(&Event::Caption(words), at(15)));
        assert!(watch.see(&state(AgentState::Idle), at(19)), "it has finished speaking");
        assert_eq!(watch.first, Some(Duration::from_secs(2)));
        assert_eq!(watch.last, Duration::from_secs(5));
        assert_eq!((watch.actions, watch.failed), (1, 1));

        let mut stopped = watch.clone();
        stopped.see(&Event::Killed, at(16));
        stopped.see(&Event::Used { tokens: None }, at(16));
        stopped.see(&Event::Used { tokens: Some(5) }, at(16));
        let text = report("Dex", &[("one", watch), ("two", stopped)]);
        assert!(text.contains("\n 2.0 s    5.0 s        1       1    1000  one\n"), "{text}");
        assert!(text.contains("\n 2.0 s  stopped        1       1       ?  two\n"), "{text}");
        assert!(text.contains("1 of 2 tasks") && text.contains("20.0 s in which"), "{text}");
    }
}
