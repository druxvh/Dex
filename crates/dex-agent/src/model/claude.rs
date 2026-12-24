//! Claude, through Anthropic's official SDK.

use anthropic::types::messages::{
    Base64ImageSourceMediaType, CacheControl, ContentBlock, ContentBlockParam, EffortLevel,
    ImageBlockParam, MessageCreateParams, MessageParam, OutputConfig, StopReason, Tool,
    ToolInputSchema, ToolResultBlockParam,
};
use anthropic::types::models::ModelListParams;
use anthropic::{ApiErrorKind, CallError, Client};
use dex_core::settings::{ModelChoice, Pace};
use secrecy::{ExposeSecret, SecretString};
use tokio::sync::mpsc;

use super::{
    Exchange, INSTRUCTIONS, MAX_OUTPUT_TOKENS, Observation, Report, ToolCall, ToolResult, Units,
};
use crate::{ServiceError, tools};

const SERVICE: &str = "Anthropic";

/// An Anthropic client bound to one model.
#[derive(Debug, Clone)]
pub struct Claude {
    client: Client,
    model: String,
    pace: Pace,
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
        Ok(Self { client, model: choice.model.clone(), pace: choice.pace })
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
        content.push(ContentBlockParam::text(user));
        messages.push(MessageParam::user(content));

        let mut params =
            MessageCreateParams::new(self.model.as_str(), messages, i64::from(MAX_OUTPUT_TOKENS))
                .system(INSTRUCTIONS)
                .cache_control(CacheControl::ephemeral());
        if self.pace == Pace::Quick {
            params = params.output_config(OutputConfig::new().effort(EffortLevel::Low));
        }
        for tool in tools::definitions() {
            let schema = ToolInputSchema::try_from(tool.schema)
                .expect("every tool schema describes an object");
            params = params.add_tool(Tool::new(tool.name, schema).description(tool.description));
        }
        Turn { client: self.client.clone(), params, frame: seen.size(Units::Pixels) }
    }
}

/// A conversation in Anthropic's format.
#[derive(Debug)]
pub struct Turn {
    client: Client,
    params: MessageCreateParams,
    /// Size of the latest screenshot, which tool coordinates refer to.
    frame: (u32, u32),
}

impl Turn {
    pub(super) async fn step(
        &mut self,
        reports: &mpsc::Sender<Report>,
    ) -> Result<Vec<ToolCall>, ServiceError> {
        let mut stream = self
            .client
            .messages()
            .create_stream(&self.params)
            .accumulate()
            .await
            .map_err(failed)?;
        while let Some(event) = stream.try_next().await.map_err(interrupted)? {
            if let Some(text) = event.text_delta() {
                // The receiver only goes away when the turn is cancelled.
                let _ = reports.send(Report::Text(text.to_owned())).await;
            }
        }
        let mut reply = stream.final_message().await.map_err(interrupted)?;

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
                action: call
                    .parse_input::<serde_json::Value>()
                    .map_err(|error| error.to_string())
                    .and_then(|input| tools::to_action(&call.name, input, self.frame)),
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
        if let Some(seen) = seen {
            self.frame = seen.size(Units::Pixels);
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
            _ => ServiceError::Rejected { service: SERVICE, detail: error.to_string() },
        },
        _ => ServiceError::Unreachable { service: SERVICE, detail: error.to_string() },
    }
}

#[expect(clippy::needless_pass_by_value, reason = "used as a `map_err` callback")]
fn interrupted(error: anthropic::StreamError) -> ServiceError {
    ServiceError::Unreachable { service: SERVICE, detail: error.to_string() }
}
