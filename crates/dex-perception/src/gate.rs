//! Turns noisy per-chunk speech probabilities into clean "started" and "stopped" edges.

use dex_core::media::SPEECH_PAUSE;

/// Samples the Silero model reads at once, fixed at 16 kHz.
pub(crate) const VAD_CHUNK: usize = 512;

/// The user started or stopped speaking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    /// Speech began a few chunks ago.
    Started,
    /// Speech ended and a natural pause has passed.
    Ended,
}

/// Probability above which a chunk counts as speech.
const SPEECH: f32 = 0.6;
/// Probability below which a chunk counts as silence. The gap avoids flicker.
const SILENCE: f32 = 0.35;
/// Chunks of speech needed to start: about 100 ms, so a cough or a click does not interrupt.
pub(crate) const START_AFTER: usize = 3;
/// Chunks of silence needed to stop: about 500 ms, so a pause between words does not either.
const END_AFTER: usize = SPEECH_PAUSE / VAD_CHUNK;

/// Debounces voice activity.
#[derive(Debug, Default)]
pub struct SpeechGate {
    speaking: bool,
    /// Consecutive chunks that contradict the current state.
    streak: usize,
}

impl SpeechGate {
    /// Feeds the speech probability of the next chunk.
    pub fn push(&mut self, probability: f32) -> Option<Edge> {
        let contradicts = if self.speaking { probability < SILENCE } else { probability > SPEECH };
        self.streak = if contradicts { self.streak + 1 } else { 0 };
        let needed = if self.speaking { END_AFTER } else { START_AFTER };
        if self.streak < needed {
            return None;
        }
        self.streak = 0;
        self.speaking = !self.speaking;
        Some(if self.speaking { Edge::Started } else { Edge::Ended })
    }

    /// Returns whether the user is speaking.
    #[must_use]
    pub const fn is_speaking(&self) -> bool {
        self.speaking
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edges(probabilities: impl IntoIterator<Item = f32>) -> Vec<Edge> {
        let mut gate = SpeechGate::default();
        probabilities.into_iter().filter_map(|p| gate.push(p)).collect()
    }

    #[test]
    fn a_click_is_not_speech() {
        assert_eq!(edges([0.1, 0.9, 0.95, 0.1, 0.9, 0.1]), []);
    }

    #[test]
    fn a_short_pause_does_not_split_a_sentence() {
        let sentence = [vec![0.9; 20], vec![0.1; 15], vec![0.9; 20], vec![0.1; 40]].concat();
        assert_eq!(edges(sentence), [Edge::Started, Edge::Ended]);
    }

    #[test]
    fn uncertain_chunks_keep_the_current_state() {
        assert_eq!(edges([vec![0.9; 5], vec![0.5; 100]].concat()), [Edge::Started]);
        assert_eq!(edges([0.5; 100]), []);
    }
}
