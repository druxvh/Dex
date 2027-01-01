//! Speech recognition inside Dex, or over the OpenAI audio protocol, and synthesis over that.
//!
//! OpenAI, Groq and local servers such as `whisper.cpp` and Kokoro all speak it.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use dex_core::attention;
use dex_core::media::{AudioChunk, MIC_SAMPLE_RATE};
use dex_core::settings::is_local;
use reqwest::multipart::{Form, Part};
use secrecy::{ExposeSecret, SecretString};
use serde_json::{Value, json};

use crate::built_in::BuiltIn;
use crate::listener::Hear;
use crate::{ServiceError, check, http};

const SERVICE: &str = "The speech server";

/// Sample rate of the protocol's raw PCM format.
pub const SPEECH_SAMPLE_RATE: u32 = 24_000;

/// From here on a server is sure of a word.
///
/// Whisper gave "Hey Dex" 0.93 or more where somebody said it. It is no less sure of a bare "Dex,"
/// that it puts in front of what people say to each other: that got up to 0.97.
const SURE: f64 = 0.9;

/// What somebody is likely to say.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Hint {
    /// A text in the same style, for a server. Whatever is in it may turn up in the transcript of a
    /// silence.
    pub(crate) text: Arc<str>,
    /// Names that would be misheard otherwise, for speech recognition inside Dex.
    pub(crate) names: Arc<[String]>,
}

/// What somebody said.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Transcript {
    /// All of it.
    pub text: String,
    /// How sure the server is of each word, from 0 to 1. Empty if it does not tell.
    words: Vec<(String, f64)>,
}

impl Transcript {
    /// Reads an answer. Only the text is in every one.
    fn read(answer: &Value) -> Option<Self> {
        // Some servers put long speech on several lines.
        let text = answer["text"].as_str()?.split_whitespace().collect::<Vec<_>>().join(" ");
        let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
        let mut words: Vec<(String, f64)> = Vec::new();
        for piece in list(&answer["segments"]).iter().flat_map(|segment| list(&segment["words"])) {
            let (Some(text), Some(sure)) = (piece["word"].as_str(), piece["probability"].as_f64())
            else {
                continue;
            };
            if !text.contains(char::is_alphanumeric) {
                continue;
            }
            // A long word comes in pieces, and only the first begins with a space.
            match words.last_mut() {
                Some((word, least)) if !text.starts_with(' ') => {
                    word.push_str(text);
                    *least = least.min(sure);
                }
                _ => words.push((text.trim().to_owned(), sure)),
            }
        }
        Some(Self { text, words })
    }

    /// Takes what Dex has heard without a server. That does not tell how sure it is, but it has never
    /// imagined a "Hey Dex" that nobody had said.
    pub(crate) fn from_within(text: String) -> Self {
        let words = text.split_whitespace().map(|word| (word.to_owned(), 1.0)).collect();
        Self { text, words }
    }

    /// Returns whether Dex was greeted by name beyond doubt, and `with_rest` also what follows.
    ///
    /// The name alone is never beyond doubt: it is what the hint makes a server imagine.
    pub(crate) fn is_sure(&self, with_rest: bool) -> bool {
        let is_call = |pair: &[(String, f64)]| {
            attention::is_greeting(&pair[0].0) && attention::is_name(&pair[1].0)
        };
        let Some(call) = self.words.windows(2).position(is_call) else { return false };
        let count = if with_rest { usize::MAX } else { 2 };
        self.words.iter().skip(call).take(count).all(|(_, sure)| *sure >= SURE)
    }

    /// A transcript in which the server is as sure as this of every word.
    #[cfg(test)]
    pub(crate) fn with(text: &str, sure: f64) -> Self {
        let words = text.split_whitespace().map(|word| (word.to_owned(), sure)).collect();
        Self { text: text.to_owned(), words }
    }
}

impl From<&str> for Transcript {
    fn from(text: &str) -> Self {
        Self { text: text.to_owned(), words: Vec::new() }
    }
}

/// Turns recordings into text.
#[derive(Debug, Clone)]
pub struct Ears(Kind);

#[derive(Debug, Clone)]
enum Kind {
    BuiltIn(BuiltIn),
    Server(Server),
}

impl Ears {
    /// Prepares a transcriber that is a server.
    #[must_use]
    pub fn new(base_url: &str, model: &str, key: Option<SecretString>) -> Self {
        Self(Kind::Server(Server::new(base_url, model, key)))
    }

    /// Gets ready, so that nobody has to wait later. If that fails, the first words say so.
    pub(crate) async fn prepare(&self) {
        if let Kind::BuiltIn(ears) = &self.0 {
            let _ = ears.load().await;
        }
    }

    /// Transcribes one utterance recorded at [`MIC_SAMPLE_RATE`].
    ///
    /// # Errors
    ///
    /// Fails if the server cannot be reached or rejects the request, or if Dex does not have the language.
    pub async fn transcribe(
        &self,
        samples: &[i16],
        hint: Option<&Hint>,
    ) -> Result<Transcript, ServiceError> {
        match &self.0 {
            Kind::BuiltIn(ears) => ears.transcribe(samples, hint).await,
            Kind::Server(server) => server.transcribe(samples, hint.map(|hint| &*hint.text)).await,
        }
    }
}

impl From<BuiltIn> for Ears {
    fn from(ears: BuiltIn) -> Self {
        Self(Kind::BuiltIn(ears))
    }
}

/// A server that turns recordings into text.
#[derive(Debug, Clone)]
struct Server {
    http: reqwest::Client,
    base_url: String,
    /// The server runs on this computer.
    is_local: bool,
    model: String,
    key: Option<SecretString>,
    /// The server has refused to say how sure it is.
    is_curt: Arc<AtomicBool>,
}

impl Server {
    fn new(base_url: &str, model: &str, key: Option<SecretString>) -> Self {
        Self {
            http: http(),
            base_url: base_url.trim_end_matches('/').to_owned(),
            is_local: is_local(base_url),
            model: model.to_owned(),
            key,
            is_curt: Arc::default(),
        }
    }

    /// `hint` is a text in the same style, with words that would otherwise be misheard.
    async fn transcribe(
        &self,
        samples: &[i16],
        hint: Option<&str>,
    ) -> Result<Transcript, ServiceError> {
        let in_detail = self.is_local && !self.is_curt.load(Ordering::Relaxed);
        let heard = self.ask(samples, hint, in_detail).await;
        if !in_detail
            || !matches!(heard, Err(ServiceError::Invalid { .. } | ServiceError::Rejected { .. }))
        {
            return heard;
        }
        // Not every server knows that format.
        let transcript = self.ask(samples, hint, false).await?;
        self.is_curt.store(true, Ordering::Relaxed);
        Ok(transcript)
    }

    async fn ask(
        &self,
        samples: &[i16],
        hint: Option<&str>,
        in_detail: bool,
    ) -> Result<Transcript, ServiceError> {
        let mut form = Form::new()
            .text("model", self.model.clone())
            .part("file", Part::bytes(wav(samples)).file_name("speech.wav"));
        if let Some(hint) = hint {
            form = form.text("prompt", hint.to_owned());
        }
        if self.is_local {
            // `whisper.cpp` works through half a minute of silence otherwise, and starts over if
            // it is not sure of itself. Other servers ignore what they do not know, but only those
            // on this computer were tried.
            form = form
                .text("audio_ctx", audio_context(samples.len()).to_string())
                .text("temperature_inc", "0");
        }
        if in_detail {
            // It says how sure it is then, and need not work out the language for that.
            form = form
                .text("response_format", "verbose_json")
                .text("no_language_probabilities", "true");
        }
        let request =
            self.http.post(format!("{}/audio/transcriptions", self.base_url)).multipart(form);
        let response = check(SERVICE, authorize(request, self.key.as_ref()).send().await).await?;
        let answer: Value =
            response.json().await.map_err(|error| ServiceError::unreachable(SERVICE, &error))?;
        Transcript::read(&answer).ok_or_else(|| ServiceError::Rejected {
            service: SERVICE,
            detail: "its answer has no text".to_owned(),
        })
    }
}

impl Hear for Ears {
    fn is_local(&self) -> bool {
        match &self.0 {
            Kind::BuiltIn(_) => true,
            Kind::Server(server) => server.is_local,
        }
    }

    fn transcribe(
        &self,
        samples: &[i16],
        hint: Option<&Hint>,
    ) -> impl Future<Output = Result<Transcript, ServiceError>> + Send {
        Self::transcribe(self, samples, hint)
    }
}

/// Returns how much of its attention Whisper needs for a recording: 50 steps per second, and some
/// room, without which it loses the last words.
fn audio_context(samples: usize) -> usize {
    (samples * 50 / MIC_SAMPLE_RATE as usize + 128).clamp(256, 1_500)
}

/// Turns text into audio.
#[derive(Debug, Clone)]
pub struct Mouth {
    http: reqwest::Client,
    base_url: String,
    model: String,
    voice: String,
    key: Option<SecretString>,
}

impl Mouth {
    /// Prepares a voice.
    #[must_use]
    pub fn new(base_url: &str, model: &str, voice: &str, key: Option<SecretString>) -> Self {
        Self {
            http: http(),
            base_url: base_url.trim_end_matches('/').to_owned(),
            model: model.to_owned(),
            voice: voice.to_owned(),
            key,
        }
    }

    /// Synthesizes one sentence.
    ///
    /// # Errors
    ///
    /// Fails if the server cannot be reached or rejects the request.
    pub async fn say(&self, text: &str) -> Result<AudioChunk, ServiceError> {
        let request = self.http.post(format!("{}/audio/speech", self.base_url)).json(&json!({
            "model": self.model,
            "voice": self.voice,
            "input": text,
            "response_format": "pcm",
        }));
        let response = check(SERVICE, authorize(request, self.key.as_ref()).send().await).await?;
        let bytes =
            response.bytes().await.map_err(|error| ServiceError::unreachable(SERVICE, &error))?;
        let (pairs, _) = bytes.as_chunks::<2>();
        let samples = pairs.iter().map(|pair| i16::from_le_bytes(*pair)).collect();
        Ok(AudioChunk { sample_rate: SPEECH_SAMPLE_RATE, samples })
    }
}

fn authorize(
    request: reqwest::RequestBuilder,
    key: Option<&SecretString>,
) -> reqwest::RequestBuilder {
    match key {
        Some(key) => request.bearer_auth(key.expose_secret()),
        None => request,
    }
}

/// Wraps mono 16-bit samples at [`MIC_SAMPLE_RATE`] in a WAV header.
fn wav(samples: &[i16]) -> Vec<u8> {
    const BYTES_PER_SAMPLE: u16 = 2;
    let size = u32::try_from(samples.len() * usize::from(BYTES_PER_SAMPLE)).unwrap_or(u32::MAX);
    let mut file = Vec::with_capacity(44 + samples.len() * 2);
    file.extend(b"RIFF");
    file.extend((size.saturating_add(36)).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16_u32.to_le_bytes()); // size of the format block
    file.extend(1_u16.to_le_bytes()); // PCM
    file.extend(1_u16.to_le_bytes()); // channels
    file.extend(MIC_SAMPLE_RATE.to_le_bytes());
    file.extend((MIC_SAMPLE_RATE * u32::from(BYTES_PER_SAMPLE)).to_le_bytes());
    file.extend(BYTES_PER_SAMPLE.to_le_bytes());
    file.extend((BYTES_PER_SAMPLE * 8).to_le_bytes());
    file.extend(b"data");
    file.extend(size.to_le_bytes());
    file.extend(samples.iter().flat_map(|sample| sample.to_le_bytes()));
    file
}

#[cfg(test)]
mod tests {
    use wiremock::matchers::{body_partial_json, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    #[test]
    fn wav_header_describes_the_samples() {
        let file = wav(&[1, -1, 300]);
        assert_eq!(file.len(), 44 + 6);
        assert_eq!(&file[..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(file[4..8].try_into().unwrap()), 36 + 6);
        assert_eq!(u32::from_le_bytes(file[24..28].try_into().unwrap()), MIC_SAMPLE_RATE);
        assert_eq!(u32::from_le_bytes(file[40..44].try_into().unwrap()), 6);
        assert_eq!(i16::from_le_bytes(file[46..48].try_into().unwrap()), -1);
    }

    #[tokio::test]
    async fn only_a_server_on_this_computer_is_told_how_to_be_quick() {
        let server = MockServer::start().await;
        Mock::given(path("/audio/transcriptions"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"text": " Hey Dex. "})))
            .mount(&server)
            .await;
        let mut ears = Server::new(&server.uri(), "small", None);
        let silence = vec![0; 16_000];
        assert_eq!(ears.transcribe(&silence, Some("Hey Dex.")).await.unwrap().text, "Hey Dex.");
        ears.is_local = false;
        ears.transcribe(&silence, None).await.unwrap();

        let requests = server.received_requests().await.unwrap();
        let has = |index: usize, name: &str| {
            String::from_utf8_lossy(&requests[index].body).contains(&format!("name=\"{name}\""))
        };
        assert!(has(0, "prompt"));
        assert!(!has(1, "prompt"));
        for name in ["audio_ctx", "temperature_inc", "response_format", "no_language_probabilities"]
        {
            assert!(has(0, name) && !has(1, name), "{name}");
        }
        assert_eq!(audio_context(0), 256);
        assert_eq!(audio_context(16_000 * 10), 628);
        assert_eq!(audio_context(16_000 * 60), 1_500);
    }

    #[tokio::test]
    async fn a_server_that_does_not_know_the_format_is_asked_without_it() {
        let server = MockServer::start().await;
        let answer = |request: &wiremock::Request| {
            if String::from_utf8_lossy(&request.body).contains("verbose_json") {
                return ResponseTemplate::new(400).set_body_string("unknown response_format");
            }
            ResponseTemplate::new(200).set_body_json(json!({ "text": "Hey Dex." }))
        };
        Mock::given(path("/audio/transcriptions")).respond_with(answer).mount(&server).await;
        let ears = Ears::new(&server.uri(), "small", None);
        let silence = vec![0; 16_000];
        for asked in [2, 3] {
            assert_eq!(ears.transcribe(&silence, None).await.unwrap().text, "Hey Dex.");
            assert_eq!(server.received_requests().await.unwrap().len(), asked, "it remembers");
        }
    }

    #[test]
    fn a_name_that_was_made_up_is_told_from_one_that_was_said() {
        let read = |pieces: &[(&str, f64)]| {
            let word = |(word, sure): &(&str, f64)| json!({ "word": word, "probability": sure });
            let words: Vec<_> = pieces.iter().map(word).collect();
            Transcript::read(&json!({ "text": "", "segments": [{ "words": words }] })).unwrap()
        };
        let said = read(&[(" Hey", 0.9), (" De", 0.95), ("x", 1.0), (",", 0.3), (" open", 0.4)]);
        assert!(said.is_sure(false) && !said.is_sure(true));
        let hey = (" Hey", 0.95);
        assert!(read(&[hey, (" Dex", 0.9), (",", 0.2), (" mute", 0.9), (".", 0.1)]).is_sure(true));
        assert!(!read(&[hey, (" De", 0.76), ("x", 0.9), (" mute", 0.9)]).is_sure(false));
        assert!(!read(&[(" Hey", 0.5), (" Dex", 0.9)]).is_sure(false), "somebody else was greeted");
        assert!(!read(&[(" Dex", 0.97), (" it", 0.9)]).is_sure(false), "servers imagine that");
        assert!(!read(&[hey, (" in", 0.9), ("-", 0.9), ("dex", 0.9)]).is_sure(false), "a word");
        assert!(!read(&[hey, (" De", 0.9), ("x", 0.9), ("ter", 0.9)]).is_sure(false), "a name");
    }

    #[test]
    fn a_server_that_only_sends_the_text_is_never_sure() {
        for answer in [
            json!({ "text": " Hey\n Dex. " }),
            json!({ "text": "Hey Dex.", "segments": null }),
            json!({ "text": "Hey Dex.", "segments": [{ "words": null }, { "id": 1 }] }),
            json!({ "text": "Hey Dex.", "segments": [{ "words": [{ "word": " Dex" }] }] }),
        ] {
            let transcript = Transcript::read(&answer).unwrap();
            assert_eq!(transcript.text, "Hey Dex.", "{answer}");
            assert!(!transcript.is_sure(false), "{answer}");
        }
        assert_eq!(Transcript::read(&json!({ "error": "no" })), None);
        assert_eq!(Transcript::read(&json!([1])), None);
    }

    #[tokio::test]
    async fn speech_is_requested_as_raw_samples() {
        let server = MockServer::start().await;
        Mock::given(path("/audio/speech"))
            .and(body_partial_json(json!({"input": "Hello.", "response_format": "pcm"})))
            .respond_with(ResponseTemplate::new(200).set_body_bytes([1, 0, 255, 255]))
            .expect(1)
            .mount(&server)
            .await;
        let chunk = Mouth::new(&server.uri(), "tts", "alloy", None).say("Hello.").await.unwrap();
        assert_eq!(*chunk.samples, [1, -1]);
    }
}
