//! Speech recognition and synthesis over the OpenAI audio protocol.
//!
//! OpenAI, Groq and local servers such as `whisper.cpp` and Kokoro all speak it.

use dex_core::media::{AudioChunk, MIC_SAMPLE_RATE};
use dex_core::settings::is_local;
use reqwest::multipart::{Form, Part};
use secrecy::{ExposeSecret, SecretString};
use serde::Deserialize;
use serde_json::json;

use crate::listener::Hear;
use crate::{ServiceError, check, http};

const SERVICE: &str = "The speech server";

/// Sample rate of the protocol's raw PCM format.
pub const SPEECH_SAMPLE_RATE: u32 = 24_000;

/// Turns recordings into text.
#[derive(Debug, Clone)]
pub struct Ears {
    http: reqwest::Client,
    base_url: String,
    /// The server runs on this computer.
    is_local: bool,
    model: String,
    key: Option<SecretString>,
}

impl Ears {
    /// Prepares a transcriber.
    #[must_use]
    pub fn new(base_url: &str, model: &str, key: Option<SecretString>) -> Self {
        Self {
            http: http(),
            base_url: base_url.trim_end_matches('/').to_owned(),
            is_local: is_local(base_url),
            model: model.to_owned(),
            key,
        }
    }

    /// Transcribes one utterance recorded at [`MIC_SAMPLE_RATE`].
    ///
    /// `hint` is a text in the same style, with words that would otherwise be misheard. Whatever
    /// is in it may turn up in the transcript of a silence.
    ///
    /// # Errors
    ///
    /// Fails if the server cannot be reached or rejects the request.
    pub async fn transcribe(
        &self,
        samples: &[i16],
        hint: Option<&'static str>,
    ) -> Result<String, ServiceError> {
        #[derive(Deserialize)]
        struct Transcript {
            text: String,
        }
        let mut form = Form::new()
            .text("model", self.model.clone())
            .part("file", Part::bytes(wav(samples)).file_name("speech.wav"));
        if let Some(hint) = hint {
            form = form.text("prompt", hint);
        }
        if self.is_local {
            // `whisper.cpp` works through half a minute of silence otherwise, and starts over if
            // it is not sure of itself. Other servers ignore what they do not know, but only
            // those on this computer were tried.
            form = form
                .text("audio_ctx", audio_context(samples.len()).to_string())
                .text("temperature_inc", "0");
        }
        let request =
            self.http.post(format!("{}/audio/transcriptions", self.base_url)).multipart(form);
        let response = check(SERVICE, authorize(request, self.key.as_ref()).send().await).await?;
        let transcript: Transcript =
            response.json().await.map_err(|error| ServiceError::unreachable(SERVICE, &error))?;
        // Some servers put long speech on several lines.
        Ok(transcript.text.split_whitespace().collect::<Vec<_>>().join(" "))
    }
}

impl Hear for Ears {
    fn is_local(&self) -> bool {
        self.is_local
    }

    fn transcribe(
        &self,
        samples: &[i16],
        hint: Option<&'static str>,
    ) -> impl Future<Output = Result<String, ServiceError>> + Send {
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
        let mut ears = Ears::new(&server.uri(), "small", None);
        let silence = vec![0; 16_000];
        assert_eq!(ears.transcribe(&silence, Some("Hey Dex.")).await.unwrap(), "Hey Dex.");
        ears.is_local = false;
        ears.transcribe(&silence, None).await.unwrap();

        let requests = server.received_requests().await.unwrap();
        let has = |index: usize, name: &str| {
            String::from_utf8_lossy(&requests[index].body).contains(&format!("name=\"{name}\""))
        };
        assert!(has(0, "prompt") && has(0, "audio_ctx") && has(0, "temperature_inc"));
        assert!(!has(1, "prompt") && !has(1, "audio_ctx") && !has(1, "temperature_inc"));
        assert_eq!(audio_context(0), 256);
        assert_eq!(audio_context(16_000 * 10), 628);
        assert_eq!(audio_context(16_000 * 60), 1_500);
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
