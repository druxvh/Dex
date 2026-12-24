//! Runs the agent on its own and joins the desktop in a LiveKit room.
//!
//! Configuration comes from the environment, see `.env.example`.

use std::env::{self, VarError};
use std::process::ExitCode;

use dex_agent::agent::Agent;
use dex_agent::model::Model;
use dex_agent::speech::{Ears, Mouth};
use dex_core::settings::{KeySlot, ModelChoice, Pace, Provider};
use dex_transport::livekit::{RoomConfig, join_as_agent};
use secrecy::SecretString;
use tracing::{error, info};
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> ExitCode {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    tracing_subscriber::fmt().with_env_filter(filter).init();
    match serve().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(problem) => {
            error!("{problem}");
            ExitCode::FAILURE
        }
    }
}

async fn serve() -> Result<(), Box<dyn std::error::Error>> {
    let room = RoomConfig {
        url: required("LIVEKIT_URL")?,
        room: optional("DEX_ROOM")?.unwrap_or_else(|| "dex".into()),
        api_key: required("LIVEKIT_API_KEY")?,
        api_secret: required("LIVEKIT_API_SECRET")?,
    };
    let provider: Provider = serde_json::from_value(required("DEX_PROVIDER")?.into())
        .map_err(|_| "DEX_PROVIDER must be one of: anthropic, openai, gemini, compatible")?;
    let choice = ModelChoice {
        provider,
        model: required("DEX_MODEL")?,
        base_url: optional("DEX_BASE_URL")?,
        pace: Pace::default(),
    };
    let key = optional("DEX_API_KEY")?.map(SecretString::from);
    let speech_url = optional("DEX_SPEECH_URL")?;
    // Refuses to send keys, screenshots or speech over a connection anyone can read.
    choice.key_slot()?;
    if let Some(url) = &speech_url {
        KeySlot::for_url(url)?;
    }
    let speech_key = optional("DEX_SPEECH_KEY")?.map(SecretString::from);
    let ears = match (&speech_url, optional("DEX_STT_MODEL")?) {
        (Some(url), Some(model)) => Some(Ears::new(url, &model, speech_key.clone())),
        _ => None,
    };
    let mouth = match (&speech_url, optional("DEX_TTS_MODEL")?) {
        (Some(url), Some(model)) => {
            let voice = optional("DEX_TTS_VOICE")?.unwrap_or_else(|| "alloy".into());
            Some(Mouth::new(url, &model, &voice, speech_key))
        }
        _ => None,
    };
    let agent = Agent { model: Model::new(&choice, key.as_ref())?, ears, mouth };

    let end = join_as_agent(&room).await?;
    info!(room = room.room, model = choice.model, "waiting for the desktop");
    agent.run(end).await;
    Ok(())
}

fn required(name: &str) -> Result<String, String> {
    optional(name)?.ok_or_else(|| format!("{name} is not set. See .env.example"))
}

fn optional(name: &str) -> Result<Option<String>, String> {
    match env::var(name) {
        Ok(value) if value.is_empty() => Ok(None),
        Ok(value) => Ok(Some(value)),
        Err(VarError::NotPresent) => Ok(None),
        Err(VarError::NotUnicode(_)) => Err(format!("{name} is not valid text")),
    }
}
