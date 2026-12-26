//! Turns noisy per-chunk speech probabilities into clean "started" and "stopped" edges.

use dex_core::media::{SHORT_PAUSE, SPEECH_PAUSE};

/// Samples the Silero model reads at once, fixed at 16 kHz.
pub(crate) const VAD_CHUNK: usize = 512;

/// The user started or stopped speaking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    /// Speech began a few chunks ago.
    Started,
    /// Nothing was said for a moment.
    Paused,
    /// It was only a gap between two words.
    Resumed,
    /// Speech ended and a natural pause has passed.
    Ended,
}

/// What counts as the beginning of speech.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Start {
    /// Whatever can be one, such as a voice over loud music. For somebody who looks at the words
    /// before anything happens.
    Possible,
    /// Only what surely is one, because it interrupts Dex.
    #[default]
    Certain,
}

impl Start {
    /// Probability above which a chunk counts as speech.
    const fn threshold(self) -> f32 {
        match self {
            Self::Possible => 0.4,
            Self::Certain => 0.6,
        }
    }
}

/// Probability below which a chunk counts as silence. The gap avoids flicker.
const SILENCE: f32 = 0.35;
/// Chunks of speech needed to start: about 100 ms, so a cough or a click does not interrupt.
pub(crate) const START_AFTER: usize = 3;
/// A chunk this much fainter than the user's voice counts as silence as well. The model takes up to
/// half a second to forget a voice, and everybody would have to wait for that.
const FAINT: f32 = 0.05;
/// How much of the loudness counts one chunk later, because somebody may go on more quietly.
const FADES: f32 = 0.97;
/// Chunks of silence needed to stop: about 600 ms, so a pause between words does not either.
const END_AFTER: usize = SPEECH_PAUSE / VAD_CHUNK;
/// Chunks of silence after which speech pauses: about 130 ms, so the gaps inside of words do not
/// count.
const PAUSE_AFTER: usize = SHORT_PAUSE / VAD_CHUNK;

/// Debounces voice activity.
#[derive(Debug, Default)]
pub struct SpeechGate {
    start: Start,
    speaking: bool,
    /// Consecutive chunks that contradict the current state.
    streak: usize,
    /// How loud the user speaks.
    loudness: f32,
}

impl SpeechGate {
    /// Waits for speech to begin.
    #[must_use]
    pub fn new(start: Start) -> Self {
        Self { start, ..Self::default() }
    }

    /// Feeds the speech probability of the next chunk, and how loud it is.
    pub fn push(&mut self, probability: f32, level: f32) -> Option<Edge> {
        self.loudness *= FADES;
        let is_speech = probability > self.start.threshold();
        if is_speech {
            self.loudness = self.loudness.max(level);
        }
        let is_faint = level < self.loudness * FAINT;
        let contradicts =
            if self.speaking { probability < SILENCE || is_faint } else { is_speech && !is_faint };
        let was_paused = self.is_paused();
        self.streak = if contradicts { self.streak + 1 } else { 0 };
        let needed = if self.speaking { END_AFTER } else { START_AFTER };
        if self.streak < needed {
            return match (was_paused, self.is_paused()) {
                (false, true) => Some(Edge::Paused),
                (true, false) => Some(Edge::Resumed),
                _ => None,
            };
        }
        self.streak = 0;
        self.speaking = !self.speaking;
        Some(if self.speaking { Edge::Started } else { Edge::Ended })
    }

    const fn is_paused(&self) -> bool {
        self.speaking && self.streak >= PAUSE_AFTER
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
        probabilities.into_iter().filter_map(|p| gate.push(p, 1_000.0)).collect()
    }

    #[test]
    fn a_voice_in_loud_music_only_counts_if_nobody_is_interrupted() {
        let begins = |start| {
            let mut gate = SpeechGate::new(start);
            (0..START_AFTER).filter_map(|_| gate.push(0.5, 1_000.0)).count() == 1
        };
        assert!(begins(Start::Possible) && !begins(Start::Certain));
    }

    #[test]
    fn a_click_is_not_speech() {
        assert_eq!(edges([0.1, 0.9, 0.95, 0.1, 0.9, 0.1]), []);
    }

    #[test]
    fn a_short_pause_does_not_split_a_sentence() {
        let sentence = [vec![0.9; 20], vec![0.1; 15], vec![0.9; 20], vec![0.1; 40]].concat();
        let expected = [Edge::Started, Edge::Paused, Edge::Resumed, Edge::Paused, Edge::Ended];
        assert_eq!(edges(sentence), expected);
    }

    #[test]
    fn silence_counts_before_the_model_has_noticed_it() {
        let mut gate = SpeechGate::default();
        let mut push = |level: f32, chunks: usize| -> Vec<Edge> {
            (0..chunks).filter_map(|_| gate.push(0.9, level)).collect()
        };
        assert_eq!(push(3_000.0, 20), [Edge::Started]);
        assert_eq!(push(400.0, 20), [], "the end of a word is quieter");
        assert_eq!(push(20.0, PAUSE_AFTER), [Edge::Paused]);
        assert_eq!(push(400.0, 1), [Edge::Resumed]);
        assert_eq!(push(20.0, END_AFTER), [Edge::Paused, Edge::Ended]);
        assert_eq!(push(20.0, 20), [], "it is over, whatever the model says");
        assert_eq!(push(400.0, START_AFTER), [Edge::Started]);
    }

    #[test]
    fn whoever_speaks_softly_after_a_loud_noise_is_still_heard() {
        let mut gate = SpeechGate::default();
        for _ in 0..5 {
            gate.push(0.2, 20_000.0); // a door
        }
        let edges: Vec<Edge> = (0..5).filter_map(|_| gate.push(0.9, 300.0)).collect();
        assert_eq!(edges, [Edge::Started]);
    }

    #[test]
    fn a_gap_inside_a_word_is_no_pause() {
        let word = [vec![0.9; 5], vec![0.1; PAUSE_AFTER - 1], vec![0.9; 5]].concat();
        assert_eq!(edges(word), [Edge::Started]);
    }

    #[test]
    fn uncertain_chunks_keep_the_current_state() {
        assert_eq!(edges([vec![0.9; 5], vec![0.5; 100]].concat()), [Edge::Started]);
        assert_eq!(edges([0.5; 100]), []);
    }
}
