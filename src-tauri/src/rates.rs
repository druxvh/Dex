//! What money is worth, for the box.
//!
//! One table answers every question about it, so nobody learns what is asked. Dex gets it when the
//! box has to convert money, and again after some hours. Without a network the last one counts, and
//! the box says which day that is from.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use tokio::fs;
use tokio::sync::Mutex;
use tracing::warn;

/// The same address is in `ui/src/composer/answers/money.ts`, for the web page.
const SOURCE: &str = "https://api.frankfurter.dev/v2/rates?base=USD";
/// How long a table is good for.
const FRESH: Duration = Duration::from_hours(6);
/// How long to wait after a failure. Whoever types asks with every letter.
const PAUSE: Duration = Duration::from_mins(1);
const PATIENCE: Duration = Duration::from_secs(8);
/// The largest answer that is read. It is twenty times as much as there should be.
const LARGEST: usize = 256 * 1024;

/// What one US dollar buys of a currency. The box checks each of them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) struct Row {
    /// Code of the currency, such as `INR`.
    quote: String,
    rate: f64,
    /// The day it is from, such as `2026-12-28`.
    date: String,
}

type Rows = Arc<[Row]>;

/// The table, and when Dex got it.
#[derive(Debug, Serialize, Deserialize)]
struct Kept {
    at: SystemTime,
    rows: Vec<Row>,
}

/// Keeps the last table, also until the next start.
#[derive(Debug)]
pub(crate) struct Rates {
    source: String,
    file: PathBuf,
    /// Locked while Dex gets a new one, so that nobody asks for it twice.
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    is_read: bool,
    last: Option<(SystemTime, Rows)>,
    failed: Option<SystemTime>,
}

impl Rates {
    pub(crate) fn new(file: PathBuf) -> Self {
        Self { source: SOURCE.to_owned(), file, state: Mutex::default() }
    }

    /// Returns the rates of today, or the last ones, or `None` if there never were any.
    pub(crate) async fn latest(&self) -> Option<Rows> {
        let mut state = self.state.lock().await;
        if !state.is_read {
            state.is_read = true;
            state.last = self.read().await.map(|kept| (kept.at, kept.rows.into()));
        }
        // The clock can have been set back since.
        let is_within = |at: SystemTime, time| at.elapsed().is_ok_and(|passed| passed < time);
        let is_fresh = state.last.as_ref().is_some_and(|(at, _)| is_within(*at, FRESH));
        if !is_fresh && !state.failed.is_some_and(|at| is_within(at, PAUSE)) {
            let now = SystemTime::now();
            match self.fetch().await {
                Ok(rows) => {
                    let kept = Kept { at: now, rows };
                    if let Err(error) = self.write(&kept).await {
                        warn!(%error, "could not keep the exchange rates");
                    }
                    *state = State { last: Some((now, kept.rows.into())), ..State::default() };
                    state.is_read = true;
                }
                Err(error) => {
                    warn!(%error, "could not get the exchange rates");
                    state.failed = Some(now);
                }
            }
        }
        state.last.as_ref().map(|(_, rows)| Arc::clone(rows))
    }

    async fn fetch(&self) -> anyhow::Result<Vec<Row>> {
        let http = reqwest::Client::builder()
            .timeout(PATIENCE)
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        let mut answer = http.get(&self.source).send().await?.error_for_status()?;
        let mut body = Vec::new();
        while let Some(part) = answer.chunk().await? {
            body.extend_from_slice(&part);
            anyhow::ensure!(body.len() <= LARGEST, "the answer is too long");
        }
        let rows: Vec<Row> = serde_json::from_slice(&body)?;
        anyhow::ensure!(!rows.is_empty(), "the answer is empty");
        Ok(rows)
    }

    async fn read(&self) -> Option<Kept> {
        serde_json::from_slice(&fs::read(&self.file).await.ok()?).ok()
    }

    async fn write(&self, kept: &Kept) -> io::Result<()> {
        if let Some(folder) = self.file.parent() {
            fs::create_dir_all(folder).await?;
        }
        fs::write(&self.file, serde_json::to_vec(kept)?).await
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use wiremock::matchers::any;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    fn rates(server: &MockServer, folder: &tempfile::TempDir) -> Rates {
        Rates { source: server.uri(), ..Rates::new(folder.path().join("cache/rates.json")) }
    }

    async fn answering(answer: ResponseTemplate, times: u64) -> MockServer {
        let server = MockServer::start().await;
        Mock::given(any()).respond_with(answer).expect(times).mount(&server).await;
        server
    }

    #[tokio::test]
    async fn a_table_is_kept_for_the_next_question_and_the_next_start() {
        let row = json!({"date": "2026-12-28", "base": "USD", "quote": "INR", "rate": 92.83});
        let server = answering(ResponseTemplate::new(200).set_body_json([row]), 1).await;
        let folder = tempfile::tempdir().unwrap();
        let expected = Row { quote: "INR".into(), rate: 92.83, date: "2026-12-28".into() };
        for _ in 0..2 {
            let rates = rates(&server, &folder);
            for _ in 0..2 {
                assert_eq!(rates.latest().await.as_deref(), Some(&[expected.clone()][..]));
            }
        }
    }

    #[tokio::test]
    async fn an_old_table_is_better_than_none() {
        let server = answering(ResponseTemplate::new(500), 1).await;
        let folder = tempfile::tempdir().unwrap();
        let rates = rates(&server, &folder);
        assert_eq!(rates.latest().await, None);
        let row = Row { quote: "INR".into(), rate: 80.0, date: "2026-01-01".into() };
        let at = SystemTime::now() - Duration::from_hours(240);
        rates.write(&Kept { at, rows: vec![row.clone()] }).await.unwrap();
        // It has just failed, so Dex does not try it again at once.
        let state = State { failed: Some(SystemTime::now()), ..State::default() };
        let rates = Rates { state: Mutex::new(state), ..rates };
        assert_eq!(rates.latest().await.as_deref(), Some(&[row][..]));
    }

    #[tokio::test]
    async fn nonsense_is_no_table() {
        for body in ["", "[]", "{}", "<html>", r#"[{"quote":"INR"}]"#, &" ".repeat(LARGEST + 1)] {
            let server = answering(ResponseTemplate::new(200).set_body_string(body), 1).await;
            let folder = tempfile::tempdir().unwrap();
            assert_eq!(rates(&server, &folder).latest().await, None, "{} bytes", body.len());
        }
    }
}
