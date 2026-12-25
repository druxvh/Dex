//! Claude, through Anthropic's official SDK.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anthropic::types::messages::{
    Base64ImageSourceMediaType, CacheControl, ContentBlock, ContentBlockParam, EffortLevel,
    ImageBlockParam, MessageCreateParams, MessageParam, OutputConfig, StopReason, Tool,
    ToolInputSchema, ToolResultBlockParam, Usage,
};
use anthropic::types::models::ModelListParams;
use anthropic::{ApiErrorKind, CallError, Client};
use dex_core::settings::{ModelChoice, Pace};
use secrecy::{ExposeSecret, SecretString};
use tokio::sync::mpsc;

use super::{
    Exchange, INSTRUCTIONS, MAX_OUTPUT_TOKENS, Observation, Report, ToolCall, ToolResult, Units,
};
use crate::tools::View;
use crate::{ServiceError, tools};

const SERVICE: &str = "Anthropic";

/// An Anthropic client bound to one model.
#[derive(Debug, Clone)]
pub struct Claude {
    client: Client,
    model: String,
    pace: Pace,
    /// The model turned out not to know effort levels, so later requests leave them out.
    plain: Arc<AtomicBool>,
}

impl Claude {
    pub(super) fn new(
        choice: &ModelChoice,
        key: Option<&SecretString>,
    ) -> Result<Self, ServiceError> {
        let key = key.ok_or(ServiceError::Unauthorized { service: SERVICE })?;
        let client = Client::builder().api_key(key.expose_secret()).build().map_err(|error| {
            ServiceError::Unreachable { service: SERVICE, detail: error.to_string() }
        })?;
        Ok(Self { client, model: choice.model.clone(), pace: choice.pace, plain: Arc::default() })
    }

    pub(super) async fn list(&self) -> Result<Vec<String>, ServiceError> {
        let mut pager = self.client.models().list(ModelListParams::default()).auto_pager();
        let mut models = Vec::new();
        while let Some(model) = pager.try_next().await.map_err(failed)? {
            models.push(model.id.clone());
        }
        Ok(models)
    }

    pub(super) fn begin(&self, history: &[Exchange], user: &str, seen: &Observation) -> Turn {
        let mut messages = Vec::with_capacity(history.len() * 2 + 1);
        for exchange in history {
            messages.push(MessageParam::user(exchange.user.as_str()));
            messages.push(MessageParam::assistant(exchange.agent.as_str()));
        }
        let mut content = show(seen);
        content.extend(seen.surroundings().map(ContentBlockParam::text));
        content.push(ContentBlockParam::text(user));
        messages.push(MessageParam::user(content));

        let mut params =
            MessageCreateParams::new(self.model.as_str(), messages, i64::from(MAX_OUTPUT_TOKENS))
                .system(INSTRUCTIONS)
                .cache_control(CacheControl::ephemeral());
        if self.pace == Pace::Quick && !self.plain.load(Ordering::Relaxed) {
            params = params.output_config(OutputConfig::new().effort(EffortLevel::Low));
        }
        for tool in tools::definitions(seen.commands) {
            let schema = ToolInputSchema::try_from(tool.schema)
                .expect("every tool schema describes an object");
            params = params.add_tool(Tool::new(tool.name, schema).description(tool.description));
        }
        Turn {
            client: self.client.clone(),
            params,
            plain: Arc::clone(&self.plain),
            view: seen.view(Units::Pixels),
        }
    }
}

/// A conversation in Anthropic's format.
#[derive(Debug)]
pub struct Turn {
    client: Client,
    params: MessageCreateParams,
    /// See [`Claude::plain`].
    plain: Arc<AtomicBool>,
    /// What the model saw last.
    view: View,
}

impl Turn {
    pub(super) async fn step(
        &mut self,
        reports: &mpsc::Sender<Report>,
    ) -> Result<Vec<ToolCall>, ServiceError> {
        let mut opened = self.client.messages().create_stream(&self.params).accumulate().await;
        // Older models refuse effort levels, and no list of them stays right.
        if self.params.output_config.is_some()
            && matches!(&opened, Err(CallError::Api(api)) if is_invalid(api.kind()))
        {
            self.params.output_config = None;
            opened = self.client.messages().create_stream(&self.params).accumulate().await;
            if opened.is_ok() {
                self.plain.store(true, Ordering::Relaxed);
            }
        }
        let mut stream = opened.map_err(failed)?;
        while let Some(event) = stream.try_next().await.map_err(interrupted)? {
            if let Some(text) = event.text_delta() {
                // The receiver only goes away when the turn is cancelled.
                let _ = reports.send(Report::Text(text.to_owned())).await;
            }
        }
        let mut reply = stream.final_message().await.map_err(interrupted)?;
        let _ = reports.send(Report::Used(total(&reply.usage))).await;

        match &reply.stop_reason {
            Some(StopReason::ToolUse | StopReason::EndTurn) => {}
            Some(StopReason::Refusal) => {
                return Err(ServiceError::Stopped("it declined this request".into()));
            }
            Some(StopReason::MaxTokens) => {
                return Err(ServiceError::Stopped("the reply was too long".into()));
            }
            // Tool calls in any other reply may be incomplete, so none of them may run.
            other => return Err(ServiceError::Stopped(format!("{other:?}"))),
        }
        let calls = reply
            .tool_uses()
            .map(|call| ToolCall {
                id: call.id.clone(),
                actions: call
                    .parse_input::<serde_json::Value>()
                    .map_err(|error| error.to_string())
                    .and_then(|input| tools::to_actions(&call.name, input, &self.view)),
            })
            .collect();
        // The API rejects empty text in a request.
        reply
            .content
            .retain(|block| !matches!(block, ContentBlock::Text(text) if text.text.is_empty()));
        self.append(reply);
        Ok(calls)
    }

    pub(super) fn answer(&mut self, results: Vec<ToolResult>, seen: Option<&Observation>) {
        // Results have to come before anything else in the message.
        let mut content: Vec<ContentBlockParam> = results
            .into_iter()
            .map(|result| {
                ToolResultBlockParam::new(result.id)
                    .content(result.text)
                    .is_error(result.failed)
                    .into()
            })
            .collect();
        // The old screens stay. These models reject a conversation that was changed, and what
        // they have read before costs a tenth.
        if let Some(seen) = seen {
            self.view = seen.view(Units::Pixels);
            content.extend(show(seen));
        }
        self.append(MessageParam::user(content));
    }

    fn append(&mut self, message: impl Into<MessageParam>) {
        self.params.messages.push(message.into());
    }
}

fn show(seen: &Observation) -> Vec<ContentBlockParam> {
    let mut content = Vec::with_capacity(2);
    if let Some(jpeg) = seen.jpeg() {
        content.push(ImageBlockParam::from_bytes(jpeg, Base64ImageSourceMediaType::Jpeg).into());
    }
    content.push(ContentBlockParam::text(seen.describe(Units::Pixels)));
    content
}

/// Returns all tokens of a step. What came from the cache is listed on its own.
fn total(usage: &Usage) -> Option<u32> {
    let cached = [usage.cache_creation_input_tokens, usage.cache_read_input_tokens];
    let cached: i64 = cached.into_iter().flatten().sum();
    u32::try_from(usage.input_tokens + usage.output_tokens + cached).ok()
}

/// Returns whether the server did not accept something in the request.
fn is_invalid(kind: ApiErrorKind) -> bool {
    matches!(kind, ApiErrorKind::BadRequest | ApiErrorKind::UnprocessableEntity)
}

#[expect(clippy::needless_pass_by_value, reason = "used as a `map_err` callback")]
fn failed(error: CallError) -> ServiceError {
    match &error {
        CallError::Api(api) => match api.kind() {
            ApiErrorKind::Authentication | ApiErrorKind::PermissionDenied => {
                ServiceError::Unauthorized { service: SERVICE }
            }
            ApiErrorKind::RateLimit => {
                ServiceError::RateLimited { service: SERVICE, retry_after: None }
            }
            kind if is_invalid(kind) => {
                ServiceError::Invalid { service: SERVICE, detail: error.to_string() }
            }
            _ => ServiceError::Rejected { service: SERVICE, detail: error.to_string() },
        },
        _ => ServiceError::Unreachable { service: SERVICE, detail: error.to_string() },
    }
}

#[expect(clippy::needless_pass_by_value, reason = "used as a `map_err` callback")]
fn interrupted(error: anthropic::StreamError) -> ServiceError {
    ServiceError::Unreachable { service: SERVICE, detail: error.to_string() }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use serde_json::{Value, json};
    use wiremock::matchers::{body_partial_json, method};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    fn hello() -> ResponseTemplate {
        let message = json!({
            "id": "msg_1", "type": "message", "role": "assistant", "model": "test-model",
            "content": [], "stop_reason": null, "stop_sequence": null,
            "usage": {"input_tokens": 1, "output_tokens": 1},
        });
        let events = [
            json!({"type": "message_start", "message": message}),
            json!({"type": "content_block_start", "index": 0,
                   "content_block": {"type": "text", "text": ""}}),
            json!({"type": "content_block_delta", "index": 0,
                   "delta": {"type": "text_delta", "text": "Hi."}}),
            json!({"type": "content_block_stop", "index": 0}),
            json!({"type": "message_delta",
                   "delta": {"stop_reason": "end_turn", "stop_sequence": null},
                   "usage": {"output_tokens": 2}}),
            json!({"type": "message_stop"}),
        ];
        let mut body = String::new();
        for event in events {
            let name = event["type"].as_str().unwrap();
            write!(body, "event: {name}\ndata: {event}\n\n").unwrap();
        }
        ResponseTemplate::new(200).set_body_raw(body, "text/event-stream")
    }

    fn refusal() -> Value {
        let error = json!({"type": "invalid_request_error", "message": "no effort here"});
        json!({"type": "error", "error": error})
    }

    #[tokio::test]
    async fn a_model_without_effort_levels_is_asked_for_one_only_once() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(body_partial_json(json!({"output_config": {"effort": "low"}})))
            .respond_with(ResponseTemplate::new(400).set_body_json(refusal()))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .respond_with(hello())
            .with_priority(9)
            .expect(2)
            .mount(&server)
            .await;
        let claude = Claude {
            client: Client::builder().api_key("test").base_url(server.uri()).build().unwrap(),
            model: "test-model".into(),
            pace: Pace::Quick,
            plain: Arc::default(),
        };
        let (say, mut said) = mpsc::channel(8);
        for _ in 0..2 {
            let calls = claude.begin(&[], "hi", &Observation::default()).step(&say).await;
            assert_eq!(calls.unwrap(), []);
            assert_eq!(said.recv().await, Some(Report::Text("Hi.".into())));
            assert_eq!(said.recv().await, Some(Report::Used(Some(3))), "one in, two out");
        }
    }
}
