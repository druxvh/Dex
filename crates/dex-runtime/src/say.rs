//! Runs `say`, the voice of macOS.
//!
//! It needs up to a second to start and to load its voice, so one is started ahead and waits
//! for a text. And it writes its file while it speaks, so the beginning can be heard before the
//! rest is ready.

use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use dex_core::media::AudioChunk;
use tempfile::NamedTempFile;
use tokio::fs::File;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::process::{Child, Command};

const SAMPLE_RATE: u32 = 24_000;
/// 10 ms, the smallest piece that the speakers take.
const BLOCK: usize = SAMPLE_RATE as usize / 100;
/// Audio to wait for before the first is played, so that no gap follows it.
const HEAD_START: usize = 20 * BLOCK;
/// How often to look for more audio.
const POLL: Duration = Duration::from_millis(10);

#[derive(Debug, thiserror::Error)]
pub(crate) enum SayError {
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("`say` failed with {0}")]
    Failed(ExitStatus),
    #[error("`say` wrote an unexpected file")]
    Format,
    #[error("it is only available on macOS so far. Choose another voice in Settings")]
    Unsupported,
}

/// A voice that waits for its text. Dropping it ends it.
#[derive(Debug)]
pub(crate) struct Say {
    process: Child,
    file: NamedTempFile,
}

impl Say {
    /// Starts a voice.
    pub(crate) fn start() -> Result<Self, SayError> {
        if !cfg!(target_os = "macos") {
            return Err(SayError::Unsupported);
        }
        let file = tempfile::Builder::new().prefix("dex-").suffix(".wav").tempfile()?;
        let process = Command::new("/usr/bin/say")
            .arg("--output-file")
            .arg(file.path())
            .args(["--file-format=WAVE", "--data-format=LEI16@24000", "--input-file=-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        Ok(Self { process, file })
    }

    /// Speaks `text` and passes on the audio as it comes, until `play` returns `false`.
    pub(crate) async fn speak(
        mut self,
        text: &str,
        mut play: impl FnMut(&AudioChunk) -> bool,
    ) -> Result<(), SayError> {
        if let Some(mut stdin) = self.process.stdin.take() {
            // `[[` starts a command, such as a long silence. The text comes from a model.
            stdin.write_all(text.replace("[[", "").as_bytes()).await?;
        }
        let mut file = File::open(self.file.path()).await?;
        let mut bytes = Vec::new();
        // Where the audio begins that was not played yet.
        let mut next = None;
        let mut least = HEAD_START;
        loop {
            // Asked before reading, so that nothing it wrote at the end is missed.
            let ended = self.process.try_wait()?;
            file.read_to_end(&mut bytes).await?;
            next = next.or_else(|| audio_start(&bytes));
            if let Some(start) = next {
                let (pairs, _) = bytes[start..].as_chunks::<2>();
                let whole =
                    if ended.is_some() { pairs.len() } else { pairs.len() - pairs.len() % BLOCK };
                if whole > 0 && (whole >= least || ended.is_some()) {
                    let samples = pairs[..whole].iter().map(|pair| i16::from_le_bytes(*pair));
                    // The speakers take whole blocks only.
                    let rest = whole.next_multiple_of(BLOCK) - whole;
                    let samples = samples.chain(std::iter::repeat_n(0, rest)).collect();
                    if !play(&AudioChunk { sample_rate: SAMPLE_RATE, samples }) {
                        return Ok(());
                    }
                    next = Some(start + 2 * whole);
                    least = BLOCK;
                }
            }
            match ended {
                Some(status) if !status.success() => return Err(SayError::Failed(status)),
                Some(_) => return next.map(|_| ()).ok_or(SayError::Format),
                None => tokio::time::sleep(POLL).await,
            }
        }
    }
}

/// Finds where the samples begin in a WAV file that may still be growing. Its header says how
/// many there are only at the end.
fn audio_start(file: &[u8]) -> Option<usize> {
    file.strip_prefix(b"RIFF")?.get(4..)?.strip_prefix(b"WAVE")?;
    let mut at = 12;
    loop {
        let (id, after) = file.get(at..)?.split_first_chunk::<4>()?;
        let (size, _) = after.split_first_chunk::<4>()?;
        at += 8;
        if id == b"data" {
            return Some(at);
        }
        // Chunks are padded to an even length.
        let size = usize::try_from(u32::from_le_bytes(*size)).ok()?;
        at = at.checked_add(size.checked_next_multiple_of(2)?)?;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_are_found_behind_other_chunks() {
        let file = b"RIFF\0\0\0\0WAVEJUNK\x03\0\0\0abc\0data\0\0\0\0\x01\0";
        assert_eq!(audio_start(file), Some(32));
        for length in 0..32 {
            assert_eq!(audio_start(&file[..length]), None, "{length} bytes are not enough");
        }
        assert_eq!(audio_start(b"not a wav, whatever comes after it"), None);
        assert_eq!(audio_start(b"RIFF\0\0\0\0WAVEJUNK\xff\xff\xff\xffdata\0\0\0\0"), None);
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn the_beginning_is_heard_before_the_end_is_ready() {
        // The text looks like an option.
        let text = "--version is not an option, and this sentence goes on for quite a while.";
        let mut pieces = Vec::new();
        let say = Say::start().unwrap();
        say.speak(text, |piece| {
            pieces.push(piece.clone());
            true
        })
        .await
        .unwrap();
        assert!(pieces.len() > 1, "it came in one piece");
        assert!(pieces.iter().all(|piece| piece.samples.len() % BLOCK == 0));
        let samples: Vec<i16> = pieces.iter().flat_map(|piece| piece.samples.to_vec()).collect();
        let second = SAMPLE_RATE as usize;
        assert!((second * 2..second * 15).contains(&samples.len()), "{} samples", samples.len());
        assert!(samples.iter().any(|sample| sample.unsigned_abs() > 500), "is audible");
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn it_stops_when_nobody_listens_any_more() {
        let mut pieces = 0;
        let text = "One, two, three, four, five, six, seven, eight, nine, ten, eleven, twelve.";
        let say = Say::start().unwrap();
        say.speak(text, |_| {
            pieces += 1;
            false
        })
        .await
        .unwrap();
        assert_eq!(pieces, 1);
    }
}
