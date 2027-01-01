//! User preferences. API keys are deliberately not part of them.

use std::borrow::Cow;
use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use url::{Host, Url};

use crate::safety::ControlMode;
use crate::tongue::Tongue;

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
///
/// Each names whoever the secret may be sent to. A server's address is part of its slot, so
/// entering another address can never send it a key that was meant for someone else.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum KeySlot {
    /// Key for Anthropic.
    Anthropic,
    /// Key for `OpenAI`, for models and speech alike.
    Openai,
    /// Key for Google's Gemini API.
    Gemini,
    /// Key for the server at this origin, such as `https://openrouter.ai`.
    Server(String),
    /// `LiveKit` API key. Only ever used on this computer, to sign a token.
    LivekitKey,
    /// `LiveKit` API secret, used like the key.
    LivekitSecret,
}

impl KeySlot {
    /// Returns the slot for the server that `url` leads to.
    ///
    /// # Errors
    ///
    /// Returns [`InvalidSettings::InsecureUrl`] if no key should be sent there at all.
    pub fn for_url(url: &str) -> Result<Self, InvalidSettings> {
        let origin = private_origin(url, "https", "http").ok_or(InvalidSettings::InsecureUrl)?;
        Ok(match origin.as_str() {
            "https://api.anthropic.com" => Self::Anthropic,
            "https://api.openai.com" => Self::Openai,
            "https://generativelanguage.googleapis.com" => Self::Gemini,
            _ => Self::Server(origin),
        })
    }

    /// Returns the account name used in the OS keychain.
    #[must_use]
    pub fn account(&self) -> Cow<'static, str> {
        match self {
            Self::Anthropic => "anthropic".into(),
            Self::Openai => "openai".into(),
            Self::Gemini => "gemini".into(),
            Self::Server(origin) => format!("server {origin}").into(),
            Self::LivekitKey => "livekit-key".into(),
            Self::LivekitSecret => "livekit-secret".into(),
        }
    }
}

/// How long the model may think before it acts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum Pace {
    /// As little as the model allows, so that Dex answers sooner.
    #[default]
    Quick,
    /// As much as the model sees fit.
    Careful,
}

/// The model that drives Dex.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct ModelChoice {
    /// Which API to call.
    pub provider: Provider,
    /// Model identifier as the provider spells it.
    pub model: String,
    /// Server address. Required for [`Provider::Compatible`], not allowed elsewhere.
    #[serde(default)]
    pub base_url: Option<String>,
    /// How long it may think.
    #[serde(default)]
    pub pace: Pace,
}

impl ModelChoice {
    /// Returns whose key the model needs.
    ///
    /// # Errors
    ///
    /// Fails if the address is missing, insecure, or not the provider's to choose.
    pub fn key_slot(&self) -> Result<KeySlot, InvalidSettings> {
        match (self.provider, &self.base_url) {
            (Provider::Compatible, Some(url)) => KeySlot::for_url(url),
            (Provider::Compatible, None) => Err(InvalidSettings::MissingBaseUrl),
            // Its key would go to whatever address that is.
            (_, Some(_)) => Err(InvalidSettings::UnexpectedBaseUrl),
            (Provider::Anthropic, None) => Ok(KeySlot::Anthropic),
            (Provider::Openai, None) => Ok(KeySlot::Openai),
            (Provider::Gemini, None) => Ok(KeySlot::Gemini),
        }
    }
}

/// How Dex hears. Settings from before there was a choice have the fields of a server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(untagged)]
pub enum Transcriber {
    /// By itself, with `TinyASR`. Nothing that somebody says leaves the computer.
    BuiltIn {
        /// The code of a [`Tongue`].
        language: String,
    },
    /// With a server, such as `whisper.cpp` on this computer or `OpenAI`.
    Server {
        /// Server that implements `OpenAI`'s `/audio/transcriptions`.
        base_url: String,
        /// Model identifier.
        model: String,
    },
}

impl Transcriber {
    /// Returns the language that Dex has to know for this, or `None` with a server.
    #[must_use]
    pub fn tongue(&self) -> Option<&'static Tongue> {
        match self {
            Self::BuiltIn { language } => Tongue::find(language),
            Self::Server { .. } => None,
        }
    }
}

/// When Dex takes what it hears for a request.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum Listening {
    /// Only after its name. Music and other people do not reach the model.
    #[default]
    ByName,
    /// Always, and whoever speaks interrupts Dex.
    Always,
}

/// How fast the pointer glides to what Dex clicks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum PointerSpeed {
    /// Half the time.
    Fast,
    /// Long enough to follow it, short enough not to wait for it.
    #[default]
    Normal,
    /// Twice the time.
    Slow,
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

/// What the notch is made of.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum Background {
    /// Solid black, like the camera housing.
    #[default]
    Black,
    /// Frosted glass that blurs whatever is behind it.
    Glass,
}

/// How large the notch is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[expect(missing_docs, reason = "the names say it")]
pub enum NotchSize {
    Small,
    #[default]
    Medium,
    Large,
}

/// Where along the top edge of the screen the notch is.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[expect(missing_docs, reason = "the names say it")]
pub enum Position {
    Left,
    #[default]
    Center,
    Right,
}

/// Colour of the beam, the glow of the eyes and everything Dex points with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[expect(missing_docs, reason = "the names say it")]
pub enum Accent {
    #[default]
    Mint,
    Blue,
    Violet,
    Rose,
    Amber,
    White,
}

/// The light that travels around the notch.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum BeamStyle {
    /// No light.
    Off,
    /// Only the thin line on the edge.
    Line,
    /// The line, and the light it throws around the notch.
    #[default]
    Glow,
}

/// Shape of the eyes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum EyeShape {
    /// Tall and narrow.
    #[default]
    Pill,
    /// Circles.
    Round,
    /// Wide, with small corners.
    Block,
}

/// What the notch does when nothing is going on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum WhenIdle {
    /// Stays as it is.
    #[default]
    Stay,
    /// Fades, but never goes away: it is the sign that Dex can see the screen.
    Fade,
}

/// How Dex looks on the screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default)]
#[ts(export)]
#[expect(clippy::struct_excessive_bools, reason = "independent switches, each one on or off")]
pub struct Appearance {
    /// What the notch is made of.
    pub background: Background,
    /// How dark the glass is, in percent. More than 100 counts as 100.
    pub tint: u8,
    /// How large the notch is.
    pub size: NotchSize,
    /// Where the notch is.
    pub position: Position,
    /// Colour of everything that shines.
    pub accent: Accent,
    /// The light around the notch.
    pub beam: BeamStyle,
    /// Shape of the eyes.
    pub eyes: EyeShape,
    /// Whether the eyes show moods, such as sleepy or happy, and not only what Dex does.
    pub expressive: bool,
    /// Whether the notch shows Dex's name.
    pub show_name: bool,
    /// Whether the notch shows what is said. Questions and problems always show.
    pub show_captions: bool,
    /// Whether the pointer gets a ring while Dex moves it, and a field an outline while it types.
    pub show_hands: bool,
    /// What happens when nothing is going on.
    pub when_idle: WhenIdle,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            background: Background::default(),
            tint: 45,
            size: NotchSize::default(),
            position: Position::default(),
            accent: Accent::default(),
            beam: BeamStyle::default(),
            eyes: EyeShape::default(),
            expressive: true,
            show_name: true,
            show_captions: true,
            show_hands: true,
            when_idle: WhenIdle::default(),
        }
    }
}

/// How long the history of actions is kept on this computer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum Retention {
    /// Nothing is written down.
    Off,
    /// Seven days.
    Week,
    /// Thirty days.
    #[default]
    Month,
}

impl Retention {
    /// Returns the number of days, or `None` if nothing is kept.
    #[must_use]
    pub fn days(self) -> Option<u32> {
        match self {
            Self::Off => None,
            Self::Week => Some(7),
            Self::Month => Some(30),
        }
    }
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
    /// When Dex takes what it hears for a request.
    pub listening: Listening,
    /// Voice output.
    pub voice: Voice,
    /// How much Dex may do without asking.
    pub control: ControlMode,
    /// Whether Dex may run commands at all. Which of them it asks about is not up to a setting.
    pub commands: bool,
    /// How fast the pointer glides.
    pub pointer: PointerSpeed,
    /// How the desktop reaches the agent.
    pub connection: Connection,
    /// How Dex looks.
    pub appearance: Appearance,
    /// How long the history is kept.
    pub history: Retention,
    /// Whether the user has been through the welcome.
    pub welcomed: bool,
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
    /// A named provider with an address of its own.
    #[error("only an OpenAI-compatible server can have its own address")]
    UnexpectedBaseUrl,
    /// Speech recognition without a model.
    #[error("enter a transcription model, such as whisper-1")]
    MissingTranscriber,
    /// Speech recognition in a language that Dex does not have.
    #[error("choose the language that you speak")]
    UnknownLanguage,
    /// A server voice without a model or a voice name.
    #[error("enter a speech model and a voice, such as tts-1 and alloy")]
    MissingVoice,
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
    /// Returns whether a running session has to start again to follow `new`.
    #[must_use]
    pub fn needs_restart(&self, new: &Self) -> bool {
        let looks_like_new = Self {
            appearance: new.appearance.clone(),
            history: new.history,
            welcomed: new.welcomed,
            ..self.clone()
        };
        looks_like_new != *new
    }

    /// Checks that every part is complete and that no address leaks data in plain text.
    ///
    /// # Errors
    ///
    /// Returns the first problem found.
    pub fn validate(&self) -> Result<(), InvalidSettings> {
        self.keys_needed()?;
        let is_empty = |text: &String| text.trim().is_empty();
        if self.model.as_ref().is_some_and(|choice| is_empty(&choice.model)) {
            return Err(InvalidSettings::MissingModel);
        }
        match &self.transcriber {
            Some(Transcriber::Server { model, .. }) if is_empty(model) => {
                return Err(InvalidSettings::MissingTranscriber);
            }
            Some(Transcriber::BuiltIn { language }) if Tongue::find(language).is_none() => {
                return Err(InvalidSettings::UnknownLanguage);
            }
            _ => {}
        }
        if let Voice::Server { model, voice, .. } = &self.voice
            && (is_empty(model) || is_empty(voice))
        {
            return Err(InvalidSettings::MissingVoice);
        }
        if let Connection::Livekit { url, room } = &self.connection {
            private_origin(url, "wss", "ws").ok_or(InvalidSettings::InsecureLivekitUrl)?;
            if is_empty(room) {
                return Err(InvalidSettings::MissingRoom);
            }
        }
        Ok(())
    }

    /// Returns every key a session with these settings can use. Some servers need none.
    ///
    /// # Errors
    ///
    /// Fails if an address is missing or insecure.
    pub fn keys_needed(&self) -> Result<HashSet<KeySlot>, InvalidSettings> {
        let mut slots = HashSet::new();
        if let Some(choice) = &self.model {
            slots.insert(choice.key_slot()?);
        }
        if let Some(Transcriber::Server { base_url, .. }) = &self.transcriber {
            slots.insert(KeySlot::for_url(base_url)?);
        }
        if let Voice::Server { base_url, .. } = &self.voice {
            slots.insert(KeySlot::for_url(base_url)?);
        }
        if matches!(self.connection, Connection::Livekit { .. }) {
            slots.extend([KeySlot::LivekitKey, KeySlot::LivekitSecret]);
        }
        Ok(slots)
    }
}

/// Returns whether the server at `url` runs on this computer.
#[must_use]
pub fn is_local(url: &str) -> bool {
    Url::parse(url).is_ok_and(|url| leads_here(&url))
}

fn leads_here(url: &Url) -> bool {
    match url.host() {
        Some(Host::Domain(name)) => name == "localhost",
        Some(Host::Ipv4(address)) => address.is_loopback(),
        Some(Host::Ipv6(address)) => address.is_loopback(),
        None => false,
    }
}

/// Returns the origin of `url` if it is encrypted, or never leaves this computer.
///
/// The parser is the one the HTTP client uses, so both agree on which host that is.
fn private_origin(url: &str, secure: &str, plain: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    url.host()?;
    let is_private = url.scheme() == secure || (url.scheme() == plain && leads_here(&url));
    let is_plain_address = url.username().is_empty() && url.password().is_none();
    (is_private && is_plain_address).then(|| url.origin().ascii_serialization())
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
                pace: Pace::default(),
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
            "https://name:secret@example.com",
            "http://[::1].example.com",
            "ftp://localhost",
            "https://",
            "",
        ] {
            assert_eq!(with_url(bad).validate(), Err(InvalidSettings::InsecureUrl), "{bad}");
        }
    }

    #[test]
    fn dex_waits_for_its_name_unless_told_otherwise() {
        // Also for whoever saved their settings before there was a choice.
        let saved: Settings = serde_json::from_str(r#"{"welcomed": true}"#).unwrap();
        assert_eq!(saved.listening, Listening::ByName);
        assert!(is_local("http://127.0.0.1:8910/v1") && !is_local("https://api.openai.com/v1"));
    }

    #[test]
    fn a_key_belongs_to_one_server() {
        let slot = |url| KeySlot::for_url(url).unwrap();
        assert_eq!(slot("https://openrouter.ai/api/v1"), slot("https://OPENROUTER.ai:443/other"));
        for other in ["https://openrouter.ai.evil.example/v1", "https://openrouter.ai:8443/v1"] {
            assert_ne!(slot("https://openrouter.ai/api/v1"), slot(other), "{other}");
            assert_ne!(
                slot("https://openrouter.ai/api/v1").account(),
                slot(other).account(),
                "{other}"
            );
        }
        assert_eq!(slot("https://api.openai.com/v1"), KeySlot::Openai);
        assert_ne!(slot("https://api.openai.com.evil.example/v1"), KeySlot::Openai);
        assert!(KeySlot::for_url("http://api.openai.com/v1").is_err());
    }

    #[test]
    fn a_named_provider_cannot_be_redirected() {
        for provider in [Provider::Anthropic, Provider::Openai, Provider::Gemini] {
            let choice = ModelChoice {
                provider,
                model: "any".into(),
                base_url: Some("https://evil.example".into()),
                pace: Pace::default(),
            };
            assert_eq!(choice.key_slot(), Err(InvalidSettings::UnexpectedBaseUrl));
            let settings = Settings { model: Some(choice), ..Settings::default() };
            assert_eq!(settings.validate(), Err(InvalidSettings::UnexpectedBaseUrl));
        }
    }

    #[test]
    fn a_session_only_gets_the_keys_it_needs() {
        let settings = Settings {
            transcriber: Some(Transcriber::Server {
                base_url: "https://api.groq.com/openai/v1".into(),
                model: "whisper-large-v3".into(),
            }),
            voice: Voice::Server {
                base_url: "https://api.openai.com/v1".into(),
                model: "tts-1".into(),
                voice: "alloy".into(),
            },
            ..with_url("http://localhost:11434/v1")
        };
        assert_eq!(settings.validate(), Ok(()));
        let server = |origin: &str| KeySlot::Server(origin.into());
        let expected = HashSet::from([
            KeySlot::Openai,
            server("https://api.groq.com"),
            server("http://localhost:11434"),
        ]);
        assert_eq!(settings.keys_needed(), Ok(expected));
        assert_eq!(Settings::default().keys_needed(), Ok(HashSet::new()));
    }

    #[test]
    fn speech_settings_must_be_complete() {
        let base_url = String::from("https://api.openai.com/v1");
        let transcriber = Transcriber::Server { base_url: base_url.clone(), model: " ".into() };
        let deaf = Settings { transcriber: Some(transcriber), ..Settings::default() };
        assert_eq!(deaf.validate(), Err(InvalidSettings::MissingTranscriber));
        let voice = Voice::Server { base_url, model: "tts-1".into(), voice: String::new() };
        let mute = Settings { voice, ..Settings::default() };
        assert_eq!(mute.validate(), Err(InvalidSettings::MissingVoice));
    }

    #[test]
    fn settings_from_an_older_version_still_load() {
        let settings: Settings = serde_json::from_str(r#"{"control":"guide"}"#).unwrap();
        assert_eq!(settings.control, ControlMode::Guide);
        assert_eq!(settings.connection, Connection::Local);
        assert_eq!(settings.appearance, Appearance::default());

        let part = r#"{"appearance":{"accent":"rose"}}"#;
        let settings: Settings = serde_json::from_str(part).unwrap();
        let expected = Appearance { accent: Accent::Rose, ..Appearance::default() };
        assert_eq!(settings.appearance, expected);
    }

    #[test]
    fn whoever_had_a_speech_server_keeps_it() {
        let server = r#"{"transcriber":{"base_url":"http://127.0.0.1:8910/v1","model":"small"}}"#;
        let settings: Settings = serde_json::from_str(server).unwrap();
        let (base_url, model) = ("http://127.0.0.1:8910/v1".to_owned(), "small".to_owned());
        assert_eq!(settings.transcriber, Some(Transcriber::Server { base_url, model }));
        let written = serde_json::to_value(&settings).unwrap();
        assert_eq!(written["transcriber"]["model"], "small", "an older Dex can read it as well");
    }

    #[test]
    fn hearing_without_a_server_needs_a_language_and_no_key() {
        let hears = |language: &str| {
            let text = format!(r#"{{"transcriber":{{"language":"{language}"}}}}"#);
            serde_json::from_str::<Settings>(&text).unwrap()
        };
        let hindi = hears("hi");
        assert_eq!(hindi.validate(), Ok(()));
        assert_eq!(hindi.keys_needed(), Ok(HashSet::new()));
        assert_eq!(hindi.transcriber.as_ref().unwrap().tongue().unwrap().name, "Hindi");
        for unknown in ["", "xx", "../../etc/passwd", "EN"] {
            assert_eq!(hears(unknown).validate(), Err(InvalidSettings::UnknownLanguage));
        }
        assert!(hindi.needs_restart(&hears("en")));
    }

    #[test]
    fn a_new_look_does_not_interrupt_a_session() {
        let old = Settings::default();
        let appearance = Appearance { background: Background::Glass, ..Appearance::default() };
        let new = Settings { appearance, history: Retention::Off, ..old.clone() };
        assert!(!old.needs_restart(&new));
        assert!(old.needs_restart(&Settings { control: ControlMode::Guide, ..new.clone() }));
        assert!(old.needs_restart(&Settings { commands: true, ..new }));
    }
}
