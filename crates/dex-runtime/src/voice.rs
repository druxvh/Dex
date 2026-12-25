//! Speaks captions with the operating system's own voice.
//!
//! The audio is rendered to a file and played through Dex's own output instead of letting
//! the system play it, because the echo canceller has to know what comes out of the
//! speakers.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use dex_core::event::Event;
use dex_core::media::AudioChunk;
use dex_perception::audio::Speaker;
use tokio::sync::mpsc;

use crate::Shared;

/// Queues sentences for speaking.
#[derive(Debug)]
pub(crate) struct Narrator {
    lines: mpsc::UnboundedSender<Line>,
    /// Sentences that are queued or being rendered.
    unspoken: Arc<AtomicUsize>,
}

#[derive(Debug)]
struct Line {
    text: String,
    /// How often Dex had been silenced when this was to be said.
    hushes: u64,
}

impl Narrator {
    /// Returns the narrator and the loop that does its work.
    pub(crate) fn new(
        shared: Arc<Shared>,
        speaker: Speaker,
    ) -> (Self, impl Future<Output = ()> + Send) {
        let (lines, queue) = mpsc::unbounded_channel();
        let unspoken = Arc::new(AtomicUsize::new(0));
        let work = narrate(shared, speaker, queue, Arc::clone(&unspoken));
        (Self { lines, unspoken }, work)
    }

    /// Speaks `text` after everything already queued, unless Dex is silenced before that.
    pub(crate) fn say(&self, text: String, hushes: u64) {
        self.unspoken.fetch_add(1, Ordering::Relaxed);
        if self.lines.send(Line { text, hushes }).is_err() {
            self.unspoken.fetch_sub(1, Ordering::Relaxed);
        }
    }

    /// Returns whether something still has to be rendered.
    pub(crate) fn is_busy(&self) -> bool {
        self.unspoken.load(Ordering::Relaxed) > 0
    }
}

async fn narrate(
    shared: Arc<Shared>,
    speaker: Speaker,
    mut queue: mpsc::UnboundedReceiver<Line>,
    unspoken: Arc<AtomicUsize>,
) {
    let mut complained = false;
    while let Some(Line { text, hushes }) = queue.recv().await {
        if shared.hushes() == hushes {
            match render(&text).await {
                Ok(chunk) if shared.hushes() == hushes => {
                    speaker.play(&chunk);
                    if shared.hushes() != hushes {
                        speaker.silence(); // it came in between
                    }
                }
                Err(error) if !complained => {
                    complained = true;
                    let message = format!("The system voice does not work: {error}");
                    shared.bus.publish(Event::Problem { message });
                }
                Ok(_) | Err(_) => {}
            }
        }
        // Only now, so there is no gap between "being rendered" and "playing".
        unspoken.fetch_sub(1, Ordering::Relaxed);
    }
}

#[derive(Debug, thiserror::Error)]
enum RenderError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[cfg(target_os = "macos")]
    #[error("`say` failed with {0}")]
    Failed(std::process::ExitStatus),
    #[cfg(target_os = "macos")]
    #[error("`say` wrote an unexpected file")]
    Format,
    #[cfg(not(target_os = "macos"))]
    #[error("it is only available on macOS so far. Choose another voice in Settings")]
    Unsupported,
}

#[cfg(target_os = "macos")]
async fn render(text: &str) -> Result<AudioChunk, RenderError> {
    use std::process::Stdio;
    use tokio::io::AsyncWriteExt as _;

    const SAMPLE_RATE: u32 = 24_000;

    let file = tempfile::Builder::new().prefix("dex-").suffix(".wav").tempfile()?;
    let mut say = tokio::process::Command::new("/usr/bin/say")
        .arg("--output-file")
        .arg(file.path())
        .args(["--file-format=WAVE", "--data-format=LEI16@24000", "--input-file=-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()?;
    if let Some(mut stdin) = say.stdin.take() {
        // `[[` starts a command, such as a long silence. The text comes from a model.
        stdin.write_all(text.replace("[[", "").as_bytes()).await?;
    }
    let status = say.wait().await?;
    if !status.success() {
        return Err(RenderError::Failed(status));
    }
    let wav = tokio::fs::read(file.path()).await?;
    let samples = wav_samples(&wav).ok_or(RenderError::Format)?;
    Ok(AudioChunk { sample_rate: SAMPLE_RATE, samples })
}

#[cfg(not(target_os = "macos"))]
async fn render(_text: &str) -> Result<AudioChunk, RenderError> {
    Err(RenderError::Unsupported)
}

/// Finds the 16-bit samples in a WAV file.
#[cfg(target_os = "macos")]
fn wav_samples(file: &[u8]) -> Option<Arc<[i16]>> {
    let mut rest = file.strip_prefix(b"RIFF")?.get(4..)?.strip_prefix(b"WAVE")?;
    loop {
        let (id, after) = rest.split_first_chunk::<4>()?;
        let (size, after) = after.split_first_chunk::<4>()?;
        let size = usize::try_from(u32::from_le_bytes(*size)).ok()?;
        if id == b"data" {
            let data = &after[..size.min(after.len())];
            let (pairs, _) = data.as_chunks::<2>();
            return Some(pairs.iter().map(|pair| i16::from_le_bytes(*pair)).collect());
        }
        // Chunks are padded to an even length.
        rest = after.get(size.checked_next_multiple_of(2)?..)?;
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn samples_are_found_behind_other_chunks() {
        let mut file = b"RIFF\0\0\0\0WAVEJUNK\x03\0\0\0abc\0data\x04\0\0\0".to_vec();
        file.extend([1, 0, 254, 255]);
        assert_eq!(*wav_samples(&file).unwrap(), [1, -2]);
        assert_eq!(wav_samples(b"RIFF\0\0\0\0WAVEdata"), None);
        assert_eq!(wav_samples(b"not a wav"), None);
    }

    #[tokio::test]
    async fn the_system_voice_renders_text_that_looks_like_an_option() {
        let chunk = render("--version is not an option.").await.unwrap();
        let second = usize::try_from(chunk.sample_rate).unwrap();
        let length = chunk.samples.len();
        assert!((second / 2..second * 10).contains(&length), "{length} samples");
        assert!(chunk.samples.iter().any(|sample| sample.unsigned_abs() > 500), "is audible");
    }
}
