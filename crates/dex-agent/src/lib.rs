//! The agent worker: bring-your-own-key model providers, speech and the turn loop.

pub mod agent;
pub mod model;
pub mod speech;
mod tools;

use std::time::Duration;

/// Something an outside service did wrong, worded for the user.
#[derive(Debug, thiserror::Error)]
pub enum ServiceError {
    /// The key is missing or wrong.
    #[error("{service} rejected the API key. Check it in Settings")]
    Unauthorized {
        /// Which service.
        service: &'static str,
    },
    /// Too many requests, or no credit left.
    #[error(
        "{service} is limiting requests or the account is out of credit. Try again in a moment"
    )]
    RateLimited {
        /// Which service.
        service: &'static str,
    },
    /// Any other error response.
    #[error("{service} returned an error: {detail}")]
    Rejected {
        /// Which service.
        service: &'static str,
        /// The service's own explanation.
        detail: String,
    },
    /// No usable response.
    #[error("could not reach {service}: {detail}")]
    Unreachable {
        /// Which service.
        service: &'static str,
        /// What went wrong.
        detail: String,
    },
    /// The model declined or ran out of room.
    #[error("the model stopped early: {0}")]
    Stopped(String),
}

/// Longest wait for a server to accept a connection.
const CONNECT_LIMIT: Duration = Duration::from_secs(10);

/// Longest silence before a connection counts as dead. Reasoning models can think for a while
/// before the first word.
const SILENCE_LIMIT: Duration = Duration::from_secs(120);

/// Creates the HTTP client for one service.
fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(CONNECT_LIMIT)
        .read_timeout(SILENCE_LIMIT)
        // A redirect would pass screenshots and speech on to a server nobody chose.
        .redirect(reqwest::redirect::Policy::none())
        .build()
        // Fails only without a TLS backend, which is compiled in.
        .unwrap_or_default()
}

/// Longest part of an error response shown to the user.
const MAX_DETAIL_CHARS: usize = 300;

impl ServiceError {
    fn unreachable(service: &'static str, error: &reqwest::Error) -> Self {
        // `without_url` is not needed: no key is ever part of a URL.
        let detail =
            if error.is_timeout() { "it did not answer in time".into() } else { error.to_string() };
        Self::Unreachable { service, detail }
    }

    fn from_status(service: &'static str, status: reqwest::StatusCode, body: &str) -> Self {
        match status.as_u16() {
            401 | 403 => Self::Unauthorized { service },
            429 => Self::RateLimited { service },
            _ => {
                let message = serde_json::from_str::<serde_json::Value>(body)
                    .ok()
                    .and_then(|json| json.pointer("/error/message")?.as_str().map(str::to_owned))
                    .unwrap_or_else(|| body.to_owned());
                let detail = message.chars().take(MAX_DETAIL_CHARS).collect();
                Self::Rejected { service, detail }
            }
        }
    }
}

/// Returns the response if it succeeded, or the service's explanation if not.
async fn check(
    service: &'static str,
    response: Result<reqwest::Response, reqwest::Error>,
) -> Result<reqwest::Response, ServiceError> {
    let response = response.map_err(|error| ServiceError::unreachable(service, &error))?;
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let body = response.text().await.unwrap_or_default();
    Err(ServiceError::from_status(service, status, &body))
}
