//! The agent worker: bring-your-own-key model providers, speech and the turn loop.

pub mod agent;
pub mod built_in;
mod listener;
pub mod model;
pub mod packs;
mod recorder;
pub mod speech;
mod tools;

use std::time::Duration;

use serde_json::Value;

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
        /// When the service wants to be asked again, if it said so.
        retry_after: Option<Duration>,
    },
    /// Nothing is left of what the account may use per day.
    #[error(
        "{service}'s daily limit for this model is used up. Choose another model in Settings, or continue tomorrow"
    )]
    UsedUp {
        /// Which service.
        service: &'static str,
    },
    /// The service does not accept something in the request.
    #[error("{service} returned an error: {detail}")]
    Invalid {
        /// Which service.
        service: &'static str,
        /// The service's own explanation.
        detail: String,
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
    /// Speech recognition inside Dex does not work.
    #[error("Dex can't hear you: {0}. Choose your language again under Voice in Settings")]
    Deaf(String),
    /// The model declined or ran out of room.
    #[error("the model stopped early: {0}")]
    Stopped(String),
}

/// Longest wait for a server to accept a connection.
const CONNECT_LIMIT: Duration = Duration::from_secs(10);

/// Longest silence before a connection counts as dead. Reasoning models can think for a while
/// before the first word.
const SILENCE_LIMIT: Duration = Duration::from_secs(120);

/// How long an unused connection is kept for the next request.
const IDLE_LIMIT: Duration = Duration::from_secs(300);

/// Creates the HTTP client for one service.
fn http() -> reqwest::Client {
    reqwest::Client::builder()
        .connect_timeout(CONNECT_LIMIT)
        .read_timeout(SILENCE_LIMIT)
        // A new connection costs several round trips, and people pause between requests.
        .pool_idle_timeout(IDLE_LIMIT)
        .tcp_keepalive(Duration::from_secs(30))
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

    fn from_status(
        service: &'static str,
        status: reqwest::StatusCode,
        retry_after: Option<Duration>,
        body: &str,
    ) -> Self {
        let mut json: Value = serde_json::from_str(body).unwrap_or_default();
        // Gemini wraps its errors in a list.
        if let Some(first) = json.get_mut(0) {
            json = first.take();
        }
        match status.as_u16() {
            401 | 403 => Self::Unauthorized { service },
            429 if is_daily_limit(&json) => Self::UsedUp { service },
            429 => Self::RateLimited {
                service,
                retry_after: retry_after.or_else(|| retry_delay(&json)),
            },
            code => {
                let message = json
                    .pointer("/error/message")
                    .and_then(Value::as_str)
                    .map_or_else(|| body.to_owned(), str::to_owned);
                let detail = message.chars().take(MAX_DETAIL_CHARS).collect();
                if matches!(code, 400 | 422) {
                    Self::Invalid { service, detail }
                } else {
                    Self::Rejected { service, detail }
                }
            }
        }
    }
}

/// Returns the entries of one kind in Google's explanation of an error.
fn details<'a>(error: &'a Value, kind: &'a str) -> impl Iterator<Item = &'a Value> {
    let details = error.pointer("/error/details").and_then(Value::as_array);
    details
        .into_iter()
        .flatten()
        .filter(move |detail| detail["@type"].as_str().is_some_and(|name| name.ends_with(kind)))
}

fn is_daily_limit(error: &Value) -> bool {
    details(error, "QuotaFailure")
        .filter_map(|failure| failure["violations"].as_array())
        .flatten()
        .filter_map(|violation| violation["quotaId"].as_str())
        .any(|quota| quota.contains("PerDay"))
}

fn retry_delay(error: &Value) -> Option<Duration> {
    let delay = details(error, "RetryInfo").find_map(|info| info["retryDelay"].as_str())?;
    Duration::try_from_secs_f64(delay.strip_suffix('s')?.parse().ok()?).ok()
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
    let retry_after = response
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|seconds| seconds.to_str().ok()?.parse().ok())
        .map(Duration::from_secs);
    let body = response.text().await.unwrap_or_default();
    Err(ServiceError::from_status(service, status, retry_after, &body))
}

#[cfg(test)]
mod tests {
    use reqwest::StatusCode;
    use serde_json::json;

    use super::*;

    fn limited(quota: &str) -> ServiceError {
        let body = json!([{"error": {"code": 429, "message": "Quota exceeded", "details": [
            {"@type": "type.googleapis.com/google.rpc.QuotaFailure",
             "violations": [{"quotaId": quota}]},
            {"@type": "type.googleapis.com/google.rpc.RetryInfo", "retryDelay": "23.5s"},
        ]}}]);
        let status = StatusCode::TOO_MANY_REQUESTS;
        ServiceError::from_status("Gemini", status, None, &body.to_string())
    }

    #[test]
    fn a_limit_per_minute_says_when_to_go_on() {
        let error = limited("GenerateRequestsPerMinutePerProjectPerModel-FreeTier");
        let ServiceError::RateLimited { retry_after, .. } = error else { panic!("{error}") };
        assert_eq!(retry_after, Some(Duration::from_millis(23_500)));
    }

    #[test]
    fn a_limit_per_day_is_not_worth_waiting_for() {
        let error = limited("GenerateRequestsPerDayPerProjectPerModel-FreeTier");
        assert!(matches!(error, ServiceError::UsedUp { .. }), "{error}");
    }

    #[test]
    fn an_error_in_a_list_is_readable() {
        let body = r#"[{"error": {"message": "model not found"}}]"#;
        let error = ServiceError::from_status("Gemini", StatusCode::NOT_FOUND, None, body);
        assert_eq!(error.to_string(), "Gemini returned an error: model not found");
    }
}
