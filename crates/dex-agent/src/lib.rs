//! The agent worker: bring-your-own-key model providers, speech and the turn loop.

pub mod agent;
pub mod model;
pub mod speech;
mod tools;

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

/// Longest part of an error response shown to the user.
const MAX_DETAIL_CHARS: usize = 300;

impl ServiceError {
    fn unreachable(service: &'static str, error: &reqwest::Error) -> Self {
        // `without_url` is not needed: no key is ever part of a URL.
        Self::Unreachable { service, detail: error.to_string() }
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
