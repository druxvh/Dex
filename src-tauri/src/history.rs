//! What Dex did, in a small `SQLite` database on this computer.
//!
//! Only summaries are written down, such as the name of a button, but never typed text or
//! pictures of the screen. The user decides how long they stay.

use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use dex_core::action::ActionId;
use dex_core::event::{ActionStatus, Event};
use dex_core::settings::Retention;
use rusqlite::{Connection, ErrorCode, params};
use serde::Serialize;
use tracing::warn;

/// Most entries that are kept, however recent they are.
const MAX_ENTRIES: i64 = 10_000;

const DAY: Duration = Duration::from_hours(24);

const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS entries (
        id INTEGER PRIMARY KEY,
        at INTEGER NOT NULL,             -- milliseconds since 1970
        kind TEXT NOT NULL,              -- started, ended, stopped, or how an action ended
        summary TEXT NOT NULL DEFAULT '',
        detail TEXT NOT NULL DEFAULT '', -- why an action was refused or failed
        asked INTEGER NOT NULL DEFAULT 0 -- whether the user was asked first
    ) STRICT;
    CREATE INDEX IF NOT EXISTS entries_by_time ON entries (at);
";

/// What happened.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Record {
    kind: &'static str,
    summary: String,
    detail: String,
    asked: bool,
}

/// One line of the history, as the settings window shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct Entry {
    id: i64,
    at: i64,
    kind: String,
    summary: String,
    detail: String,
    asked: bool,
}

/// Turns events into records.
#[derive(Debug, Default)]
pub(crate) struct Recorder {
    /// The action the user is being asked about.
    asking: Option<ActionId>,
}

impl Recorder {
    /// Returns what to write down about `event`, if anything.
    pub(crate) fn record(&mut self, event: &Event) -> Option<Record> {
        let plain = |kind| Some(Record { kind, ..Record::default() });
        match event {
            Event::Session { active } => {
                self.asking = None;
                plain(if *active { "started" } else { "ended" })
            }
            Event::Killed => plain("stopped"),
            Event::Action(action) => {
                let (kind, detail) = match &action.status {
                    ActionStatus::AwaitingApproval { .. } => {
                        self.asking = Some(action.id);
                        return None;
                    }
                    ActionStatus::Running => return None,
                    ActionStatus::Done => ("done", ""),
                    ActionStatus::Denied { message, .. } => ("denied", message.as_str()),
                    ActionStatus::Cancelled => ("cancelled", ""),
                    ActionStatus::Failed { message } => ("failed", message.as_str()),
                };
                let asked = self.asking.take_if(|id| *id == action.id).is_some();
                let summary = action.summary.clone();
                Some(Record { kind, summary, detail: detail.to_owned(), asked })
            }
            _ => None,
        }
    }
}

/// The database. Every method blocks.
#[derive(Debug, Clone)]
pub(crate) struct History(Arc<Mutex<Inner>>);

#[derive(Debug)]
struct Inner {
    connection: Connection,
    keep: Retention,
}

impl History {
    /// Opens the database. Dex works without one, so if that fails the history only lasts
    /// until Dex quits.
    pub(crate) fn open(file: &Path, keep: Retention) -> rusqlite::Result<Self> {
        let connection = connect(file)
            .or_else(|error| {
                let code = error.sqlite_error_code();
                if !matches!(code, Some(ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt)) {
                    return Err(error);
                }
                let backup = file.with_extension("damaged.db");
                warn!(%error, ?backup, "the history is damaged, starting a new one");
                if let Err(error) = fs::rename(file, &backup) {
                    warn!(%error, "could not set the damaged history aside");
                }
                connect(file)
            })
            .or_else(|error| {
                warn!(%error, "could not open the history, keeping it in memory");
                prepare(Connection::open_in_memory()?)
            })?;
        let history = Self(Arc::new(Mutex::new(Inner { connection, keep })));
        if let Err(error) = history.keep(keep) {
            warn!(%error, "could not tidy up the history");
        }
        Ok(history)
    }

    /// Writes one record down, unless the user does not want a history.
    pub(crate) fn add(&self, record: &Record) -> rusqlite::Result<()> {
        self.add_at(record, SystemTime::now())
    }

    fn add_at(&self, record: &Record, now: SystemTime) -> rusqlite::Result<()> {
        let inner = self.lock();
        if inner.keep == Retention::Off {
            return Ok(());
        }
        let Record { kind, summary, detail, asked } = record;
        inner.connection.execute(
            "INSERT INTO entries (at, kind, summary, detail, asked) VALUES (?, ?, ?, ?, ?)",
            params![millis(now), kind, summary, detail, asked],
        )?;
        inner.prune(now)
    }

    /// Returns the latest entries, newest first.
    pub(crate) fn latest(&self, count: u32) -> rusqlite::Result<Vec<Entry>> {
        let inner = self.lock();
        let mut query = inner.connection.prepare_cached(
            "SELECT id, at, kind, summary, detail, asked FROM entries ORDER BY id DESC LIMIT ?",
        )?;
        let entries = query.query_map([count], |row| {
            Ok(Entry {
                id: row.get(0)?,
                at: row.get(1)?,
                kind: row.get(2)?,
                summary: row.get(3)?,
                detail: row.get(4)?,
                asked: row.get(5)?,
            })
        })?;
        entries.collect()
    }

    /// Changes how long entries are kept, and deletes those that are now too old.
    pub(crate) fn keep(&self, keep: Retention) -> rusqlite::Result<()> {
        let mut inner = self.lock();
        inner.keep = keep;
        inner.prune(SystemTime::now())
    }

    /// Deletes everything.
    pub(crate) fn clear(&self) -> rusqlite::Result<()> {
        self.lock().connection.execute("DELETE FROM entries", []).map(drop)
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Inner {
    fn prune(&self, now: SystemTime) -> rusqlite::Result<()> {
        let Some(days) = self.keep.days() else {
            return self.connection.execute("DELETE FROM entries", []).map(drop);
        };
        let oldest = now.checked_sub(DAY * days).unwrap_or(UNIX_EPOCH);
        self.connection
            .execute(
                "DELETE FROM entries
                 WHERE at < ?1 OR id <= (SELECT max(id) FROM entries) - ?2",
                params![millis(oldest), MAX_ENTRIES],
            )
            .map(drop)
    }
}

fn connect(file: &Path) -> rusqlite::Result<Connection> {
    let made = file.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| only_mine(file));
    if let Err(error) = made {
        // Opening the database fails next, with an error that says so.
        warn!(%error, "could not create the history file");
    }
    prepare(Connection::open(file)?)
}

fn prepare(connection: Connection) -> rusqlite::Result<Connection> {
    // Deleted entries are overwritten, so clearing the history leaves nothing in the file.
    connection.pragma_update(None, "secure_delete", true)?;
    connection.execute_batch(SCHEMA)?;
    Ok(connection)
}

/// Creates the file if there is none, readable by nobody but the user.
fn only_mine(file: &Path) -> std::io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.append(true).create(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(file).map(drop)
}

fn millis(time: SystemTime) -> i64 {
    let since = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use dex_core::action::Action;
    use dex_core::event::ActionRecord;
    use dex_core::safety::Reason;

    use super::*;

    fn action(id: u64, action: Action, status: ActionStatus) -> Event {
        let summary = action.to_string();
        Event::Action(ActionRecord { id: ActionId(id), action, summary, status })
    }

    fn done(summary: &str) -> Record {
        Record { kind: "done", summary: summary.into(), ..Record::default() }
    }

    fn summaries(history: &History) -> Vec<String> {
        history.latest(100).unwrap().into_iter().map(|entry| entry.summary).collect()
    }

    #[test]
    fn history_survives_a_restart_and_can_be_cleared() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("new").join("history.db");
        let history = History::open(&file, Retention::Month).unwrap();
        history.add(&done("Click \u{201c}Unlikely words\u{201d}")).unwrap();
        history.add(&done("Scroll")).unwrap();
        drop(history);

        let history = History::open(&file, Retention::Month).unwrap();
        assert_eq!(summaries(&history), ["Scroll", "Click \u{201c}Unlikely words\u{201d}"]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        }
        history.clear().unwrap();
        assert_eq!(summaries(&history), Vec::<String>::new());
        drop(history);
        let bytes = fs::read(&file).unwrap();
        assert!(!bytes.windows(8).any(|part| part == b"Unlikely"), "nothing stays in the file");
    }

    #[test]
    fn typed_text_is_never_written_down() {
        let typing = Action::Type { text: "hunter2".into() };
        let record = Recorder::default().record(&action(1, typing, ActionStatus::Done)).unwrap();
        assert!(!format!("{record:?}").contains("hunter2"));
        assert_eq!(record.summary, "Type 7 characters");
    }

    #[test]
    fn a_question_and_its_answer_are_one_entry() {
        let mut recorder = Recorder::default();
        let asking = ActionStatus::AwaitingApproval { reason: Reason::RiskyTarget };
        assert_eq!(recorder.record(&action(1, Action::ClearOverlay, asking)), None);
        let denied = ActionStatus::Denied { message: "You said no".into(), asked: true };
        let answer = recorder.record(&action(1, Action::ClearOverlay, denied)).unwrap();
        assert!(answer.asked && answer.kind == "denied" && answer.detail == "You said no");
        let next = recorder.record(&action(2, Action::ClearOverlay, ActionStatus::Done)).unwrap();
        assert!(!next.asked);
    }

    #[test]
    fn old_entries_go_and_off_keeps_nothing() {
        let directory = tempfile::tempdir().unwrap();
        let history =
            History::open(&directory.path().join("history.db"), Retention::Month).unwrap();
        let now = SystemTime::now();
        history.add_at(&done("ten days ago"), now - DAY * 10).unwrap();
        history.add_at(&done("now"), now).unwrap();
        assert_eq!(summaries(&history).len(), 2);
        history.keep(Retention::Week).unwrap();
        assert_eq!(summaries(&history), ["now"]);
        history.keep(Retention::Off).unwrap();
        history.add(&done("secret")).unwrap();
        assert_eq!(summaries(&history), Vec::<String>::new());
    }

    #[test]
    fn a_damaged_history_is_set_aside() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("history.db");
        fs::write(&file, "this is not a database, it is only some text".repeat(40)).unwrap();
        let history = History::open(&file, Retention::Month).unwrap();
        history.add(&done("works again")).unwrap();
        drop(history);
        assert_eq!(summaries(&History::open(&file, Retention::Month).unwrap()), ["works again"]);
        assert!(directory.path().join("history.damaged.db").exists());
    }
}
