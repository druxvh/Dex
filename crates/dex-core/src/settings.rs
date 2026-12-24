//! User preferences. API keys are deliberately not part of them.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::safety::ControlMode;

/// A family of model APIs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    /// Anthropic's Messages API.
    Anthropic,
    /// `OpenAI`'s API.
    Openai,
    /// Google's Gemini API.
    Gemini,
    /// Any server that speaks the `OpenAI` chat protocol: `OpenRouter`, Groq, Ollama, LM Studio.
    Compatible,
}

/// Something the user can store a secret for in the OS keychain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum KeySlot {
    /// Key for [`Provider::Anthropic`].
    Anthropic,
    /// Key for [`Provider::Openai`].
    Openai,
    /// Key for [`Provider::Gemini`].
    Gemini,
    /// Key for [`Provider::Compatible`]. Local servers usually need none.
    Compatible,
    /// Key for the speech server.
    Speech,
    /// `LiveKit` API key.
    LivekitKey,
    /// `LiveKit` API secret.
    LivekitSecret,
}

impl KeySlot {
    /// Every slot, in the order settings shows them.
    pub const ALL: [Self; 7] = [
        Self::Anthropic,
        Self::Openai,
        Self::Gemini,
        Self::Compatible,
        Self::Speech,
        Self::LivekitKey,
        Self::LivekitSecret,
    ];

    /// Returns the account name used in the OS keychain.
    #[must_use]
    pub const fn account(self) -> &'static str {
        match self {
            Self::Anthropic => "anthropic",
            Self::Openai => "openai",
            Self::Gemini => "gemini",
            Self::Compatible => "compatible",
            Self::Speech => "speech",
            Self::LivekitKey => "livekit-key",
            Self::LivekitSecret => "livekit-secret",
        }
    }
}

impl From<Provider> for KeySlot {
    fn from(provider: Provider) -> Self {
        match provider {
            Provider::Anthropic => Self::Anthropic,
            Provider::Openai => Self::Openai,
            Provider::Gemini => Self::Gemini,
            Provider::Compatible => Self::Compatible,
        }
    }
}

/// The model that drives Dex.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ModelChoice {
    /// Which API to call.
    pub provider: Provider,
    /// Model identifier as the provider spells it.
    pub model: String,
    /// Server address. Required for [`Provider::Compatible`], optional elsewhere.
    #[serde(default)]
    pub base_url: Option<String>,
}

/// How Dex hears.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Transcriber {
    /// Server that implements `OpenAI`'s `/audio/transcriptions`.
    pub base_url: String,
    /// Model identifier.
    pub model: String,
}

/// How Dex speaks.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Voice {
    /// Captions only.
    Silent,
    /// The operating system's voice. Needs no key.
    #[default]
    System,
    /// A server that implements `OpenAI`'s `/audio/speech`.
    Server {
        /// Server address.
        base_url: String,
        /// Model identifier.
        model: String,
        /// Voice name.
        voice: String,
    },
}

/// How the desktop reaches the agent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Connection {
    /// The agent runs inside the app and calls the model directly.
    #[default]
    Local,
    /// The agent joins a `LiveKit` room, possibly from another machine.
    Livekit {
        /// Server address, starting with `ws://` or `wss://`.
        url: String,
        /// Room to join.
        room: String,
    },
}

/// Everything the user can configure except secrets.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
pub struct Settings {
    /// `None` until the user picks one; Dex then runs its scripted demo.
    pub model: Option<ModelChoice>,
    /// `None` turns voice input off.
    pub transcriber: Option<Transcriber>,
    /// Voice output.
    pub voice: Voice,
    /// How much Dex may do without asking.
    pub control: ControlMode,
    /// How the desktop reaches the agent.
    pub connection: Connection,
}

/// A setting cannot work as entered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum InvalidSettings {
    /// No model identifier.
    #[error("choose a model")]
    MissingModel,
    /// [`Provider::Compatible`] without an address.
    #[error("enter the server address of the OpenAI-compatible API")]
    MissingBaseUrl,
    /// Sending a key or a screenshot over plain HTTP would expose it to the network.
    #[error("use an https:// address (http:// is only allowed for this computer)")]
    InsecureUrl,
    /// Same as [`Self::InsecureUrl`], for `LiveKit`.
    #[error("use a wss:// address (ws:// is only allowed for this computer)")]
    InsecureLivekitUrl,
    /// No room name.
    #[error("enter a room name")]
    MissingRoom,
}

impl Settings {
    /// Checks that every part is complete and that no address leaks data in plain text.
    ///
    /// # Errors
    ///
    /// Returns the first problem found.
    pub fn validate(&self) -> Result<(), InvalidSettings> {
        if let Some(choice) = &self.model {
            if choice.model.trim().is_empty() {
                return Err(InvalidSettings::MissingModel);
            }
            match &choice.base_url {
                Some(url) => require_http(url)?,
                None if choice.provider == Provider::Compatible => {
                    return Err(InvalidSettings::MissingBaseUrl);
                }
                None => {}
            }
        }
        if let Some(transcriber) = &self.transcriber {
            require_http(&transcriber.base_url)?;
        }
        if let Voice::Server { base_url, .. } = &self.voice {
            require_http(base_url)?;
        }
        if let Connection::Livekit { url, room } = &self.connection {
            if !is_private(url, "wss://", "ws://") {
                return Err(InvalidSettings::InsecureLivekitUrl);
            }
            if room.trim().is_empty() {
                return Err(InvalidSettings::MissingRoom);
            }
        }
        Ok(())
    }
}

fn require_http(url: &str) -> Result<(), InvalidSettings> {
    is_private(url, "https://", "http://").then_some(()).ok_or(InvalidSettings::InsecureUrl)
}

/// Returns whether `url` is encrypted, or never leaves this computer.
fn is_private(url: &str, secure: &str, plain: &str) -> bool {
    if let Some(rest) = url.strip_prefix(secure) {
        return !rest.is_empty();
    }
    let Some(rest) = url.strip_prefix(plain) else { return false };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    // `http://localhost@evil.example` has the host `evil.example`.
    if authority.contains('@') {
        return false;
    }
    let host = match authority.strip_prefix("[::1]") {
        Some(port) => return port.is_empty() || port.starts_with(':'),
        None => authority.split(':').next().unwrap_or_default(),
    };
    host == "localhost" || host == "127.0.0.1"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_url(base_url: &str) -> Settings {
        Settings {
            model: Some(ModelChoice {
                provider: Provider::Compatible,
                model: "llama".into(),
                base_url: Some(base_url.into()),
            }),
            ..Settings::default()
        }
    }

    #[test]
    fn defaults_are_valid_and_cautious() {
        let settings = Settings::default();
        assert_eq!(settings.validate(), Ok(()));
        assert_eq!(settings.control, ControlMode::Guarded);
        assert_eq!(settings.model, None);
    }

    #[test]
    fn keys_only_travel_encrypted_or_locally() {
        for good in [
            "https://openrouter.ai/api/v1",
            "http://localhost:11434/v1",
            "http://127.0.0.1:1234",
            "http://[::1]:8080/v1",
        ] {
            assert_eq!(with_url(good).validate(), Ok(()), "{good}");
        }
        for bad in [
            "http://example.com/v1",
            "http://localhost.example.com",
            "http://localhost@example.com",
            "http://[::1].example.com",
            "ftp://localhost",
            "https://",
            "",
        ] {
            assert_eq!(with_url(bad).validate(), Err(InvalidSettings::InsecureUrl), "{bad}");
        }
    }

    #[test]
    fn settings_from_an_older_version_still_load() {
        let settings: Settings = serde_json::from_str(r#"{"control":"guide"}"#).unwrap();
        assert_eq!(settings.control, ControlMode::Guide);
        assert_eq!(settings.connection, Connection::Local);
    }
}
