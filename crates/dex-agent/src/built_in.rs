//! Speech recognition inside Dex, with `TinyASR` by Telegram.
//!
//! There is no server, so nothing that somebody says leaves the computer, and one look at a sentence takes
//! less than a tenth of a second. It does not say how sure it is. What it can imagine was measured instead:
//! see [`STRONG`] and [`WEAK`].

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use dex_core::media::MIC_SAMPLE_RATE;
use tinyasr::{DEFAULT_BEAM, Files, Models, Transcription};
use tokio::sync::OnceCell;
use tokio::task::spawn_blocking;
use tracing::info;

use crate::ServiceError;
use crate::speech::{Hint, Transcript};

const SECOND: usize = MIC_SAMPLE_RATE as usize;
/// Longest sound that is looked at in one piece. Anything longer is cut at pauses.
const ONE_PIECE: usize = SECOND * 20;
/// A word on its own can be so short that the model writes nothing. Said twice, it is understood.
const SINGLE_WORD: usize = SECOND * 2;
/// Quiet at the ends of such a word, where the two meet.
const EDGE: usize = SECOND / 6;
/// Cores that work on it. More of them are not faster, because the others are slower ones.
const THREADS: usize = 4;

/// How much the model expects Dex's name and those of applications.
///
/// With this, 300 cuts of English talk led to five calls that nobody had made, all of them "Dex" without a
/// greeting and most in place of "text". In 150 cuts of Hindi there was none.
const STRONG: f32 = 2.5;
/// The same for a second opinion. None of the 450 had a call in it then.
const WEAK: f32 = 1.3;
/// What the user calls, and what is easily taken for the name of an application: "mute" for "Music".
pub(crate) const CALLS: [&str; 3] = ["Hey Dex", "Dex", "mute"];

/// Hears one language.
#[derive(Clone)]
pub struct BuiltIn {
    file: PathBuf,
    /// The Silero model, which finds the pauses in a long recording.
    voice: &'static [u8],
    language: &'static str,
    models: Arc<OnceCell<Arc<Models>>>,
}

impl fmt::Debug for BuiltIn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BuiltIn").field("language", &self.language).finish_non_exhaustive()
    }
}

impl BuiltIn {
    /// Prepares to hear `language`, which is in `file`. Nothing is loaded yet.
    #[must_use]
    pub fn new(file: PathBuf, voice: &'static [u8], language: &'static str) -> Self {
        Self { file, voice, language, models: Arc::default() }
    }

    /// Loads the model, so that the first words need not wait for it.
    pub(crate) async fn load(&self) -> Result<Arc<Models>, ServiceError> {
        let load = || async {
            let (file, voice) = (self.file.clone(), self.voice);
            let from = Instant::now();
            let models = spawn_blocking(move || {
                let model = std::fs::read(&file).map_err(|error| error.to_string())?;
                let files = Files { asr: &model, vad: voice };
                let mut models = Models::load(files).map_err(|error| {
                    // It was whole when it came. Without it, Dex fetches another one.
                    let _ = std::fs::remove_file(&file);
                    error.to_owned()
                })?;
                models.set_threads(THREADS);
                Ok::<_, String>(Arc::new(models))
            });
            let models = models.await.map_err(|error| ServiceError::Deaf(error.to_string()))?;
            let took = u64::try_from(from.elapsed().as_millis()).unwrap_or(u64::MAX);
            info!(ms = took, language = self.language, "ready to hear");
            models.map_err(ServiceError::Deaf)
        };
        self.models.get_or_try_init(load).await.map(Arc::clone)
    }

    /// Turns speech into text. Expects the names in the hint. Without one, it hardly expects that somebody
    /// calls Dex.
    pub(crate) async fn transcribe(
        &self,
        samples: &[i16],
        hint: Option<&Hint>,
    ) -> Result<Transcript, ServiceError> {
        let models = self.load().await?;
        let audio: Vec<f32> = samples.iter().map(|sample| f32::from(*sample) / 32_768.0).collect();
        let language = self.language;
        let (names, strength) = match hint {
            Some(hint) => (Arc::clone(&hint.names), STRONG),
            None => (CALLS.map(str::to_owned).into(), WEAK),
        };
        let work = move || {
            let phrases: Vec<&str> = names.iter().map(String::as_str).collect();
            if audio.len() > ONE_PIECE {
                return in_pieces(&models, &audio, language);
            }
            let hear =
                |audio: &[f32]| models.recognize(audio, language, DEFAULT_BEAM, &phrases, strength);
            let text = hear(&audio)?;
            if !text.is_empty() || audio.len() > SINGLE_WORD {
                return Ok(text);
            }
            Ok(once(&hear(&twice(&audio))?).unwrap_or_default())
        };
        // It works on the processor, and a bug in there must not take Dex with it.
        let text =
            spawn_blocking(work).await.map_err(|error| ServiceError::Deaf(error.to_string()))?;
        Ok(Transcript::from_within(text.map_err(ServiceError::Deaf)?))
    }
}

/// Goes through a long recording. Names are of no use there: nobody calls Dex in a video.
fn in_pieces(models: &Models, audio: &[f32], language: &str) -> Result<String, String> {
    let mut recording = Transcription::new(models, language, DEFAULT_BEAM)?;
    recording.push(audio);
    recording.finish();
    let mut text = String::new();
    for word in recording.flatten() {
        if !text.is_empty() && !word.join {
            text.push(' ');
        }
        text.push_str(&word.text);
    }
    Ok(text)
}

/// Returns a sound and the same again, close to each other.
fn twice(audio: &[f32]) -> Vec<f32> {
    let edge = EDGE.min(audio.len() / 4);
    [&audio[..audio.len() - edge], &audio[edge..]].concat()
}

/// Returns what was said, if `text` says the same twice: "Stop, stop." Anything else was made up.
fn once(text: &str) -> Option<String> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let (first, second) = words.split_at(words.len() / 2);
    let plain = |words: &[&str]| -> Vec<String> {
        let letters =
            |word: &&str| word.chars().filter(|c| c.is_alphanumeric()).collect::<String>();
        words.iter().map(letters).map(|word| word.to_lowercase()).collect()
    };
    (!first.is_empty() && plain(first) == plain(second)).then(|| first.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_that_was_played_twice_was_said_once() {
        assert_eq!(once("Stop, stop.").as_deref(), Some("Stop,"));
        assert_eq!(once("Go back. Go back!").as_deref(), Some("Go back."));
        for text in ["", "Stop.", "Stark, stalk.", "Stop it, stop."] {
            assert_eq!(once(text), None, "{text}");
        }
        let sound: Vec<f32> = [vec![0.0; EDGE], vec![1.0; SECOND / 2], vec![0.0; EDGE]].concat();
        let both = twice(&sound);
        assert_eq!(both.len(), 2 * (sound.len() - EDGE));
        assert!(twice(&[]).is_empty() && twice(&[1.0]).len() == 2);
    }

    #[tokio::test]
    async fn says_what_is_wrong_with_a_file() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("en.tzf");
        let ears = BuiltIn::new(file.clone(), &[], "en");
        let error = ears.transcribe(&[0; 1_600], None).await.unwrap_err();
        assert!(error.to_string().contains("Settings"), "{error}");
        // It looks again, because somebody may have fetched it by now.
        std::fs::write(&file, b"not a model").unwrap();
        let error = ears.transcribe(&[0; 1_600], None).await.unwrap_err();
        assert!(matches!(error, ServiceError::Deaf(_)), "{error}");
        assert!(!file.exists(), "a broken one is in the way of a new one");
    }
}
