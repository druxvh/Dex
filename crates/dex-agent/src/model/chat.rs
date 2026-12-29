//! Any server that speaks the OpenAI chat completions protocol.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use base64::Engine as _;
use base64::prelude::BASE64_STANDARD;
use dex_core::settings::{ModelChoice, Pace, Provider};
use futures_util::StreamExt as _;
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::{Exchange, Observation, Report, ToolCall, ToolResult, Units};
use crate::tools::View;
use crate::{ServiceError, check, http};

/// Longest line accepted from a server, so a broken one cannot exhaust memory.
const MAX_LINE_BYTES: usize = 4 << 20;

/// Longest total wait for a rate limit within one step. Free plans count per minute.
const MAX_WAIT: Duration = Duration::from_secs(90);
/// Shortest wait, so that a server that says "now" is not flooded.
const MIN_WAIT: Duration = Duration::from_secs(1);

const GEMINI: &str = "Gemini";

/// Parts of the names of Gemini models that cannot do Dex's work. They need another API, or
/// have no use for tools or pictures.
const OTHER_GEMINI: &[&str] = &[
    "audio",
    "decision",
    "embedding",
    "image",
    "live",
    "robotics",
    "transcribe",
    "transcription",
    "translate",
    "tts",
];

/// A server, a model and a key.
#[derive(Debug, Clone)]
pub struct Chat {
    http: reqwest::Client,
    service: &'static str,
    base_url: String,
    model: String,
    units: Units,
    key: Option<SecretString>,
    /// How little the model should think, if it is known to understand that.
    effort: Option<&'static str>,
    /// The server refused `effort` before, so later requests leave it out.
    plain: Arc<AtomicBool>,
}

impl Chat {
    pub(super) fn new(choice: &ModelChoice, key: Option<&SecretString>) -> Self {
        let (service, default_url) = match choice.provider {
            Provider::Gemini => (GEMINI, "https://generativelanguage.googleapis.com/v1beta/openai"),
            Provider::Compatible => ("The model server", ""),
            Provider::Openai | Provider::Anthropic => ("OpenAI", "https://api.openai.com/v1"),
        };
        let base_url = choice.base_url.as_deref().unwrap_or(default_url);
        Self {
            http: http(),
            service,
            base_url: base_url.trim_end_matches('/').to_owned(),
            // Other servers offer Gemini too, as `google/gemini-...`.
            units: if choice.model.contains("gemini") { Units::Thousandths } else { Units::Pixels },
            model: choice.model.clone(),
            key: key.cloned(),
            effort: least_effort(choice),
            plain: Arc::default(),
        }
    }

    pub(super) async fn list(&self) -> Result<Vec<String>, ServiceError> {
        #[derive(Deserialize)]
        struct List {
            data: Vec<Entry>,
        }
        #[derive(Deserialize)]
        struct Entry {
            id: String,
        }
        let request = self.http.get(format!("{}/models", self.base_url));
        let response = check(self.service, self.authorize(request).send().await).await?;
        let list: List = response
            .json()
            .await
            .map_err(|error| ServiceError::unreachable(self.service, &error))?;
        let mut models: Vec<String> = list
            .data
            .into_iter()
            // Gemini prefixes its names here but does not require the prefix elsewhere.
            .map(|entry| entry.id.trim_start_matches("models/").to_owned())
            .filter(|id| self.service != GEMINI || does_chat(id))
            .collect();
        models.sort_unstable();
        Ok(models)
    }

    pub(super) fn begin(&self, history: &[Exchange], user: &str, seen: &Observation) -> Turn {
        let instructions = seen.instructions();
        let mut messages = vec![json!({"role": "system", "content": instructions})];
        for exchange in history {
            messages.push(json!({"role": "user", "content": exchange.user}));
            messages.push(json!({"role": "assistant", "content": exchange.agent}));
        }
        let mut content = show(seen, self.units);
        let shown = Some(Shown { message: messages.len(), parts: content.len() });
        // This stays when the screen is left out.
        content.extend(seen.page().map(text));
        content.extend(seen.surroundings().map(text));
        content.push(text(user));
        messages.push(json!({"role": "user", "content": content}));
        let view = seen.view(self.units);
        let tools = seen.tools().into_iter().map(|tool| {
            json!({"type": "function", "function": {
                "name": tool.name,
                "description": tool.description,
                "parameters": tool.schema,
            }})
        });
        Turn { chat: self.clone(), messages, tools: tools.collect(), view, shown }
    }

    /// Asks for a reply. Waits when the server wants a pause, because otherwise a free plan
    /// would end most requests halfway through.
    async fn send(
        &self,
        mut request: Value,
        reports: &mpsc::Sender<Report>,
    ) -> Result<reqwest::Response, ServiceError> {
        let mut left = MAX_WAIT;
        // Not every server knows these. It is asked again without them if it refuses.
        let mut has_extras = !self.plain.load(Ordering::Relaxed);
        if has_extras {
            request["stream_options"] = json!({"include_usage": true});
            if let Some(effort) = self.effort {
                request["reasoning_effort"] = effort.into();
            }
        }
        loop {
            let post = self.http.post(format!("{}/chat/completions", self.base_url)).json(&request);
            match check(self.service, self.authorize(post).send().await).await {
                Err(ServiceError::RateLimited { retry_after: Some(wait), .. })
                    if wait.max(MIN_WAIT) <= left =>
                {
                    let wait = wait.max(MIN_WAIT);
                    left -= wait;
                    tracing::info!(?wait, "waiting for the rate limit");
                    let report = Report::Waiting { service: self.service, pause: wait };
                    // The receiver only goes away when the turn is cancelled.
                    let _ = reports.send(report).await;
                    tokio::time::sleep(wait).await;
                }
                // Not every model can be told how much to think, and no list of them stays right.
                Err(ServiceError::Invalid { .. }) if has_extras => {
                    has_extras = false;
                    if let Some(request) = request.as_object_mut() {
                        request.remove("reasoning_effort");
                        request.remove("stream_options");
                    }
                }
                result => {
                    if result.is_ok() && !has_extras {
                        self.plain.store(true, Ordering::Relaxed);
                    }
                    return result;
                }
            }
        }
    }

    fn authorize(&self, request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match &self.key {
            Some(key) => request.bearer_auth(key.expose_secret()),
            None => request,
        }
    }
}

/// A conversation in the OpenAI format.
#[derive(Debug)]
pub struct Turn {
    chat: Chat,
    messages: Vec<Value>,
    /// What the model can call, in the format of the protocol.
    tools: Vec<Value>,
    /// What the model saw last.
    view: View,
    /// Where that is in `messages`.
    shown: Option<Shown>,
}

/// The parts at the beginning of a message that show the screen.
#[derive(Debug, Clone, Copy)]
struct Shown {
    message: usize,
    parts: usize,
}

impl Turn {
    pub(super) async fn step(
        &mut self,
        reports: &mpsc::Sender<Report>,
    ) -> Result<Vec<ToolCall>, ServiceError> {
        let service = self.chat.service;
        let mut request = json!({
            "model": self.chat.model,
            "messages": self.messages,
            "stream": true,
        });
        // Servers refuse an empty list.
        if !self.tools.is_empty() {
            request["tools"] = self.tools.clone().into();
        }
        let response = self.chat.send(request, reports).await?;

        let mut reply = Reply::default();
        let mut lines = Lines::default();
        let mut body = response.bytes_stream();
        'stream: while let Some(chunk) = body.next().await {
            let chunk = chunk.map_err(|error| ServiceError::unreachable(service, &error))?;
            for line in lines.push(&chunk) {
                let Some(data) = line.strip_prefix("data:").map(str::trim) else { continue };
                if data == "[DONE]" {
                    break 'stream;
                }
                let event: Value = serde_json::from_str(data).map_err(|error| {
                    ServiceError::Unreachable { service, detail: error.to_string() }
                })?;
                if let Some(message) = event.pointer("/error/message").and_then(Value::as_str) {
                    return Err(ServiceError::Rejected { service, detail: message.to_owned() });
                }
                if let Some(text) = reply.push(&event) {
                    // The receiver only goes away when the turn is cancelled.
                    let _ = reports.send(Report::Text(text)).await;
                }
            }
            if lines.pending.len() > MAX_LINE_BYTES {
                let detail = "the reply is malformed".to_owned();
                return Err(ServiceError::Unreachable { service, detail });
            }
        }
        let _ = reports.send(Report::Used(reply.tokens)).await;
        match reply.finish_reason.as_deref() {
            Some("stop" | "tool_calls" | "function_call") => {}
            Some("length") => {
                return Err(ServiceError::Stopped("the reply was too long".into()));
            }
            Some(other) => return Err(ServiceError::Stopped(other.to_owned())),
            // Tool calls in a reply that was cut off may be incomplete.
            None => {
                let detail = "the reply was cut off".to_owned();
                return Err(ServiceError::Unreachable { service, detail });
            }
        }
        let calls = reply.calls(&self.view);
        self.messages.push(reply.into_message());
        Ok(calls)
    }

    pub(super) fn answer(&mut self, results: Vec<ToolResult>, seen: Option<&Observation>) {
        for result in results {
            let text = if result.failed { format!("Error: {}", result.text) } else { result.text };
            self.messages.push(json!({"role": "tool", "tool_call_id": result.id, "content": text}));
        }
        // Tool messages cannot carry images, so the new screen follows as the user.
        if let Some(seen) = seen {
            self.forget();
            self.view = seen.view(self.chat.units);
            let content = show(seen, self.chat.units);
            self.shown = Some(Shown { message: self.messages.len(), parts: content.len() });
            self.messages.push(json!({"role": "user", "content": content}));
        }
    }

    /// Takes the last screen out of the conversation. It is out of date, and every later step
    /// would have to pay for it again.
    ///
    /// These servers keep no state, and what they want back unchanged is what the model said.
    fn forget(&mut self) {
        let Some(Shown { message, parts }) = self.shown.take() else { return };
        let Some(content) = self.messages[message]["content"].as_array_mut() else { return };
        content.drain(..parts);
        if content.is_empty() {
            self.messages.remove(message);
        }
    }
}

/// Returns the least a model can be asked to think, or `None` if it should decide itself.
fn least_effort(choice: &ModelChoice) -> Option<&'static str> {
    match (choice.pace, choice.provider) {
        // The small models think least by default already, and `low` would be more than that.
        (Pace::Quick, Provider::Gemini) if choice.model.contains("flash-lite") => Some("minimal"),
        (Pace::Quick, Provider::Gemini | Provider::Openai) => Some("low"),
        // Other servers often ignore or refuse what they do not know.
        _ => None,
    }
}

/// Returns whether a Gemini model takes part in a chat, going by its name.
fn does_chat(id: &str) -> bool {
    id.starts_with("gemini") && !id.split('-').any(|part| OTHER_GEMINI.contains(&part))
}

fn show(seen: &Observation, units: Units) -> Vec<Value> {
    let mut content = Vec::with_capacity(2);
    if let Some(jpeg) = seen.jpeg() {
        let url = format!("data:image/jpeg;base64,{}", BASE64_STANDARD.encode(jpeg));
        content.push(json!({"type": "image_url", "image_url": {"url": url}}));
    }
    content.push(text(seen.describe(units)));
    content
}

fn text(text: impl Into<String>) -> Value {
    json!({"type": "text", "text": text.into()})
}

/// Splits a byte stream into lines without breaking characters that span two chunks.
#[derive(Default)]
struct Lines {
    pending: Vec<u8>,
}

impl Lines {
    fn push(&mut self, chunk: &[u8]) -> Vec<String> {
        self.pending.extend_from_slice(chunk);
        let Some(end) = self.pending.iter().rposition(|byte| *byte == b'\n') else {
            return Vec::new();
        };
        let rest = self.pending.split_off(end + 1);
        let complete = std::mem::replace(&mut self.pending, rest);
        String::from_utf8_lossy(&complete).lines().map(str::to_owned).collect()
    }
}

/// A reply assembled from stream events.
#[derive(Default)]
struct Reply {
    text: String,
    calls: Vec<PartialCall>,
    finish_reason: Option<String>,
    /// What the server counted so far. The last number is for the whole step.
    tokens: Option<u32>,
}

#[derive(Default)]
struct PartialCall {
    id: String,
    name: String,
    arguments: String,
    /// Opaque data, such as Gemini's thought signature, that must be sent back unchanged.
    extra: Option<Value>,
}

impl Reply {
    /// Adds an event and returns the text it contained.
    fn push(&mut self, event: &Value) -> Option<String> {
        // The last event has only this and no choices.
        if let Some(tokens) = event.pointer("/usage/total_tokens").and_then(Value::as_u64) {
            self.tokens = u32::try_from(tokens).ok();
        }
        let choice = event.pointer("/choices/0")?;
        if let Some(reason) = choice["finish_reason"].as_str() {
            self.finish_reason = Some(reason.to_owned());
        }
        let delta = &choice["delta"];
        for call in delta["tool_calls"].as_array().into_iter().flatten() {
            self.push_call(call);
        }
        let text = delta["content"].as_str().filter(|text| !text.is_empty())?;
        self.text.push_str(text);
        Some(text.to_owned())
    }

    fn push_call(&mut self, delta: &Value) {
        let id = delta["id"].as_str().filter(|id| !id.is_empty());
        // Some servers leave out the index. Then a new id marks a new call.
        let index = match delta["index"].as_u64() {
            Some(index) => usize::try_from(index).unwrap_or(usize::MAX),
            None if id.is_some() => self.calls.len(),
            None => self.calls.len().saturating_sub(1),
        };
        // Calls arrive in order, so anything beyond the next one is nonsense.
        if index > self.calls.len() {
            return;
        }
        if index == self.calls.len() {
            self.calls.push(PartialCall::default());
        }
        let call = &mut self.calls[index];
        if let Some(id) = id {
            id.clone_into(&mut call.id);
        }
        if let Some(name) = delta.pointer("/function/name").and_then(Value::as_str) {
            call.name.push_str(name);
        }
        if let Some(arguments) = delta.pointer("/function/arguments").and_then(Value::as_str) {
            call.arguments.push_str(arguments);
        }
        if let Some(extra) = delta.get("extra_content") {
            call.extra = Some(extra.clone());
        }
    }

    fn calls(&self, view: &View) -> Vec<ToolCall> {
        self.calls
            .iter()
            .map(|call| {
                // A tool without parameters may come with no arguments at all.
                let arguments =
                    if call.arguments.trim().is_empty() { "{}" } else { &call.arguments };
                let input = serde_json::from_str(arguments)
                    .map_err(|error| format!("invalid input: {error}"));
                ToolCall::new(call.id.clone(), &call.name, input, view)
            })
            .collect()
    }

    fn into_message(self) -> Value {
        let mut message = json!({"role": "assistant", "content": self.text});
        if !self.calls.is_empty() {
            message["tool_calls"] = self
                .calls
                .into_iter()
                .map(|call| {
                    let mut value = json!({
                        "id": call.id,
                        "type": "function",
                        "function": {"name": call.name, "arguments": call.arguments},
                    });
                    if let Some(extra) = call.extra {
                        value["extra_content"] = extra;
                    }
                    value
                })
                .collect();
        }
        message
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use dex_core::action::Action;
    use dex_core::media::Frame;
    use wiremock::matchers::{body_partial_json, header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    fn model(server: &MockServer) -> Chat {
        let choice = ModelChoice {
            provider: Provider::Compatible,
            model: "test-model".into(),
            base_url: Some(format!("{}/v1/", server.uri())),
            pace: Pace::Quick,
        };
        Chat::new(&choice, Some(&"sk-test".into()))
    }

    fn seen() -> Observation {
        let screen = Frame { width: 100, height: 100, bgra: vec![0; 40_000].into(), display: None };
        Observation { screen: Some(screen), ..Observation::default() }
    }

    fn stream(events: &[Value]) -> ResponseTemplate {
        let mut body = String::new();
        for event in events {
            write!(body, "data: {event}\n\n").unwrap();
        }
        body.push_str("data: [DONE]\n\n");
        ResponseTemplate::new(200).set_body_raw(body, "text/event-stream")
    }

    #[tokio::test]
    async fn streams_text_and_assembles_a_split_tool_call() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v1/chat/completions"))
            .and(header("authorization", "Bearer sk-test"))
            .and(body_partial_json(json!({"model": "test-model", "stream": true})))
            .respond_with(stream(&[
                json!({"choices": [{"delta": {"content": "On "}}]}),
                json!({"choices": [{"delta": {"content": "it."}}]}),
                json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "c1",
                    "extra_content": {"google": {"thought_signature": "abc"}},
                    "function": {"name": "click", "arguments": "{\"x\": 50,"}}]}}]}),
                json!({"choices": [{"delta": {"tool_calls": [{"index": 0,
                    "function": {"arguments": " \"y\": 25}"}}]}}]}),
                json!({"choices": [{"delta": {}, "finish_reason": "tool_calls"}]}),
            ]))
            .expect(1)
            .mount(&server)
            .await;

        let mut turn = model(&server).begin(&[], "click it", &seen());
        let (say, mut said) = mpsc::channel(8);
        let calls = turn.step(&say).await.unwrap();

        assert_eq!(
            [said.recv().await.unwrap(), said.recv().await.unwrap()],
            [Report::Text("On ".into()), Report::Text("it.".into())]
        );
        assert_eq!(calls.len(), 1);
        assert!(matches!(calls[0].actions.as_deref(), Ok([Action::Click { .. }])), "{calls:?}");
        // Gemini rejects the next step if its signature is not returned.
        let echoed = &turn.messages.last().unwrap()["tool_calls"][0];
        assert_eq!(echoed["extra_content"]["google"]["thought_signature"], "abc");
    }

    #[tokio::test]
    async fn only_the_newest_screen_is_sent() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(stream(&[json!({"choices": [{"delta": {"tool_calls": [{"index": 0,
                "id": "c1", "extra_content": {"google": {"thought_signature": "abc"}},
                "function": {"name": "note", "arguments": "{\"text\": \"room 12\"}"}}]},
                "finish_reason": "tool_calls"}]})]))
            .mount(&server)
            .await;
        let screen = |app: String| {
            let mut seen = seen();
            seen.context.app = Some(app);
            seen
        };
        let first =
            Observation { similar: vec!["Photoshop".into()], ..screen("Application 0".into()) };
        let mut turn = model(&server).begin(&[], "book the room", &first);
        let (say, _said) = mpsc::channel(64);
        for step in 1..=6 {
            let calls = turn.step(&say).await.unwrap();
            let results = calls
                .into_iter()
                .map(|call| ToolResult { id: call.id, text: "done".into(), failed: false })
                .collect();
            // Pointing at something, for example, does not change the screen.
            let seen = (step != 3).then(|| screen(format!("Application {step}")));
            turn.answer(results, seen.as_ref());
        }
        let bodies: Vec<String> = server
            .received_requests()
            .await
            .unwrap()
            .into_iter()
            .map(|request| String::from_utf8(request.body).unwrap())
            .collect();
        for (body, newest) in bodies.iter().zip([0, 1, 2, 2, 4, 5]) {
            assert_eq!(body.matches("data:image/jpeg").count(), 1, "one picture: {body}");
            assert_eq!(body.matches("Application: Application").count(), 1, "{body}");
            assert!(body.contains(&format!("Application: Application {newest}.")), "{body}");
            assert!(body.contains("book the room") && body.contains("Photoshop"), "{body}");
        }
        let last = &bodies[5];
        assert_eq!(last.matches("room 12").count(), 5, "what the model noted stays: {last}");
        assert_eq!(last.matches("thought_signature").count(), 5, "Gemini wants them back");
    }

    #[tokio::test]
    async fn gemini_works_in_thousandths() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(stream(&[
                json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "c1",
                    "function": {"name": "click", "arguments": "{\"x\": 500, \"y\": 250}"}}]},
                    "finish_reason": "tool_calls"}]}),
            ]))
            .mount(&server)
            .await;
        let choice = ModelChoice {
            provider: Provider::Compatible,
            model: "google/gemini-test".into(),
            base_url: Some(server.uri()),
            pace: Pace::Quick,
        };
        let mut turn = Chat::new(&choice, None).begin(&[], "click it", &seen());
        let (say, _said) = mpsc::channel(8);
        let calls = turn.step(&say).await.unwrap();
        let Ok([Action::Click { at, .. }]) = calls[0].actions.as_deref() else {
            panic!("{calls:?}")
        };
        assert_eq!(*at, dex_core::geometry::Point::new(0.5, 0.25).unwrap());
    }

    #[tokio::test]
    async fn says_what_a_step_cost_or_that_it_does_not_know() {
        let hi = json!({"choices": [{"delta": {"content": "Hi."}, "finish_reason": "stop"}]});
        let usage = json!({"choices": [], "usage": {"prompt_tokens": 900, "total_tokens": 925}});
        for (events, cost) in [(vec![hi.clone(), usage], Some(925)), (vec![hi], None)] {
            let server = MockServer::start().await;
            Mock::given(method("POST"))
                .and(body_partial_json(json!({"stream_options": {"include_usage": true}})))
                .respond_with(stream(&events))
                .mount(&server)
                .await;
            let (say, mut said) = mpsc::channel(8);
            model(&server).begin(&[], "hi", &seen()).step(&say).await.unwrap();
            assert_eq!(said.recv().await, Some(Report::Text("Hi.".into())));
            assert_eq!(said.recv().await, Some(Report::Used(cost)));
        }
    }

    #[tokio::test]
    async fn waits_when_the_server_asks_for_a_pause() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "0"))
            .up_to_n_times(1)
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .respond_with(stream(&[
                json!({"choices": [{"delta": {"content": "Hi."}, "finish_reason": "stop"}]}),
            ]))
            .expect(1)
            .mount(&server)
            .await;
        let (say, mut said) = mpsc::channel(8);
        let result = model(&server).begin(&[], "hi", &seen()).step(&say).await;
        assert!(result.is_ok(), "{result:?}");
        // The user should not wonder why nothing happens.
        let first = said.recv().await.unwrap();
        assert_eq!(first, Report::Waiting { service: "The model server", pause: MIN_WAIT });
    }

    #[tokio::test]
    async fn a_model_that_cannot_think_less_is_asked_only_once() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(body_partial_json(json!({"reasoning_effort": "low"})))
            .respond_with(ResponseTemplate::new(400).set_body_string("unknown value"))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .respond_with(stream(&[
                json!({"choices": [{"delta": {"content": "Hi."}, "finish_reason": "stop"}]}),
            ]))
            .with_priority(9)
            .expect(2)
            .mount(&server)
            .await;
        let chat = Chat { effort: Some("low"), ..model(&server) };
        let (say, _said) = mpsc::channel(8);
        for _ in 0..2 {
            let result = chat.begin(&[], "hi", &seen()).step(&say).await;
            assert!(result.is_ok(), "{result:?}");
        }
    }

    #[tokio::test]
    async fn a_server_that_is_busy_does_not_change_the_pace() {
        let server = MockServer::start().await;
        let quick = || {
            Mock::given(method("POST")).and(body_partial_json(json!({"reasoning_effort": "low"})))
        };
        quick()
            .respond_with(ResponseTemplate::new(503).set_body_string("overloaded"))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        quick()
            .respond_with(stream(&[
                json!({"choices": [{"delta": {"content": "Hi."}, "finish_reason": "stop"}]}),
            ]))
            .expect(1)
            .mount(&server)
            .await;
        let chat = Chat { effort: Some("low"), ..model(&server) };
        let (say, _said) = mpsc::channel(8);
        let busy = chat.begin(&[], "hi", &seen()).step(&say).await;
        assert!(matches!(busy, Err(ServiceError::Rejected { .. })), "{busy:?}");
        let result = chat.begin(&[], "hi", &seen()).step(&say).await;
        assert!(result.is_ok(), "{result:?}");
    }

    #[test]
    fn only_quick_models_with_a_known_api_are_told_to_think_less() {
        let effort = |provider, model: &str, pace| {
            least_effort(&ModelChoice { provider, model: model.into(), base_url: None, pace })
        };
        let flash = "gemini-3.8-flash";
        assert_eq!(effort(Provider::Gemini, flash, Pace::Quick), Some("low"));
        assert_eq!(effort(Provider::Gemini, "gemini-3.5-flash-lite", Pace::Quick), Some("minimal"));
        assert_eq!(effort(Provider::Gemini, flash, Pace::Careful), None);
        assert_eq!(effort(Provider::Compatible, flash, Pace::Quick), None);
    }

    #[tokio::test]
    async fn does_not_wait_for_ages() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "3600"))
            .expect(1)
            .mount(&server)
            .await;
        let (say, _said) = mpsc::channel(8);
        let result = model(&server).begin(&[], "hi", &seen()).step(&say).await;
        assert!(matches!(result, Err(ServiceError::RateLimited { .. })), "{result:?}");
    }

    #[test]
    fn only_gemini_models_that_chat_are_offered() {
        for id in ["gemini-3.8-flash", "gemini-3.5-flash-lite", "gemini-helium"] {
            assert!(does_chat(id), "{id}");
        }
        for id in ["gemini-3.8-live", "gemini-3-flash-image", "text-embedding-004", "veo-3"] {
            assert!(!does_chat(id), "{id}");
        }
    }

    #[tokio::test]
    async fn a_reply_that_is_cut_off_runs_nothing() {
        let server = MockServer::start().await;
        let body = format!(
            "data: {}\n\n",
            json!({"choices": [{"delta": {"tool_calls": [{"index": 0, "id": "c1",
                "function": {"name": "clear_highlights", "arguments": "{}"}}]}}]})
        );
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(body, "text/event-stream"))
            .mount(&server)
            .await;
        let (say, _said) = mpsc::channel(8);
        let result = model(&server).begin(&[], "hi", &seen()).step(&say).await;
        assert!(matches!(result, Err(ServiceError::Unreachable { .. })), "{result:?}");
    }

    #[tokio::test]
    async fn a_wrong_key_is_explained_without_showing_it() {
        let server = MockServer::start().await;
        Mock::given(path("/v1/models"))
            .respond_with(ResponseTemplate::new(401).set_body_string("bad key sk-test"))
            .mount(&server)
            .await;
        let error = model(&server).list().await.unwrap_err();
        assert!(matches!(error, ServiceError::Unauthorized { .. }));
        assert!(!error.to_string().contains("sk-test"), "{error}");
    }

    #[test]
    fn characters_split_across_chunks_survive() {
        let mut lines = Lines::default();
        let bytes = "data: caf\u{e9}\n".as_bytes();
        assert_eq!(lines.push(&bytes[..10]), Vec::<String>::new());
        assert_eq!(lines.push(&bytes[10..]), ["data: caf\u{e9}"]);
    }
}
