//! Writes down what is said in what the Mac plays, until it is over.
//!
//! This only begins when the user asks for it. The sound is gone as soon as it has become words, and
//! the words are gone once the user has got their answer.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use dex_core::kill::Generation;
use dex_core::media::MIC_SAMPLE_RATE;
use dex_core::sound::Span;
use futures_util::FutureExt as _;
use futures_util::future::BoxFuture;
use tokio::time::{Instant, sleep, sleep_until};

use crate::ServiceError;
use crate::listener::{Hear, SHORTEST};
use crate::speech::Transcript;

const SECOND: usize = MIC_SAMPLE_RATE as usize;

/// Sound that becomes words at once. Whisper looks at half a minute at a time, however short the
/// recording is.
const PIECE: usize = SECOND * 25;
/// A piece ends at the quietest place in its last seconds, so that no word is cut in half.
const SEAM: usize = SECOND * 5;
/// Length of what counts as a place.
const PLACE: usize = SECOND / 10;
/// How much to listen to for a question about this moment.
const MOMENT: usize = SECOND * 20;
/// Longest recording. After that the user gets what there is.
const LONGEST: usize = SECOND * 60 * 60;
/// Longest text, in bytes. An hour of speech is about as long.
const LONGEST_TEXT: usize = 60_000;
/// Silence after which it is over. The next video often begins by itself some seconds later.
const OVER: usize = SECOND * 6;
/// The same if people talk to each other, who may have to think.
const OVER_IF_LIVE: usize = SECOND * 90;
/// How long to wait for the first sound.
const PATIENCE: Duration = Duration::from_secs(60);
/// The desktop sends silence as well. If nothing comes for so long, nothing ever will.
const GONE: Duration = Duration::from_secs(10);
/// What plays nothing sends zeros. Everything else is louder than this.
const SILENCE: u16 = 6;
/// How much of the text helps with the next piece, in bytes.
const HINT: usize = 200;
/// How often the server gets a piece that it fails with, and how long to wait in between.
const TRIES: usize = 3;
const PAUSE: Duration = Duration::from_secs(2);
/// How many pieces in a row may be lost before Dex gives up.
const MOST_LOST: usize = 2;
/// Stands for one that is lost.
const GAP: &str = "[some of it is missing here]";
/// How much of the end of the text is for a question in between, in bytes. Those are about ten
/// minutes.
const SO_FAR: usize = 8_000;

/// What the user wants to know about what is playing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Wish {
    /// In their words.
    pub(crate) request: String,
    pub(crate) span: Span,
    /// The stamp of what they have said last about it.
    pub(crate) generation: Generation,
}

/// How it ended.
#[derive(Debug)]
pub(crate) enum Ending {
    /// This was said.
    Over(String),
    /// The server does not understand anything.
    Failed(ServiceError),
}

/// Puts a piece into words, and gives it back.
type Work = BoxFuture<'static, (Arc<[i16]>, Result<Transcript, ServiceError>)>;

/// What has been heard so far.
pub(crate) struct Recorder<H> {
    ears: H,
    /// Nobody gets anything out of this before it is known what for.
    pub(crate) wish: Option<Wish>,
    began: Instant,
    /// Sound that has not become words yet.
    samples: Vec<i16>,
    /// Length of all the sound, and of the silence at the end of it.
    length: usize,
    quiet: usize,
    /// When the last of it came. Silence comes as well, unless something is wrong.
    last: Instant,
    text: String,
    /// A piece on its way to become words.
    work: Option<Work>,
    /// How often the server has failed with that one, and how many are lost since it last worked.
    failures: usize,
    lost: usize,
    /// Why the last one was lost, if nothing at all has become words.
    error: Option<ServiceError>,
    has_words: bool,
    is_over: bool,
}

/// Leaves out what was said.
impl<H> fmt::Debug for Recorder<H> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Recorder").field("length", &self.length).finish_non_exhaustive()
    }
}

impl<H: Hear> Recorder<H> {
    pub(crate) fn new(ears: H) -> Self {
        Self {
            ears,
            wish: None,
            began: Instant::now(),
            samples: Vec::new(),
            length: 0,
            quiet: 0,
            last: Instant::now(),
            text: String::new(),
            work: None,
            failures: 0,
            lost: 0,
            error: None,
            has_words: false,
            is_over: false,
        }
    }

    /// Returns the last minutes of what was said until now.
    pub(crate) fn so_far(&self) -> String {
        let from = self.text.ceil_char_boundary(self.text.len().saturating_sub(SO_FAR));
        self.text[from..].to_owned()
    }

    /// The Mac has played this.
    pub(crate) fn hear(&mut self, samples: &[i16]) {
        if self.is_over {
            return;
        }
        self.last = Instant::now();
        let is_quiet = samples.iter().all(|sample| sample.unsigned_abs() <= SILENCE);
        if is_quiet && !self.has_begun() {
            return;
        }
        self.quiet = if is_quiet { self.quiet + samples.len() } else { 0 };
        self.length += samples.len();
        self.samples.extend_from_slice(samples);
        let (longest, over) = match self.wish.as_ref().map(|wish| wish.span) {
            Some(Span::Moment) => (MOMENT, OVER),
            Some(Span::Whole) => (LONGEST, OVER),
            Some(Span::Live) | None => (LONGEST, OVER_IF_LIVE),
        };
        if self.length >= longest || self.quiet >= over || self.text.len() >= LONGEST_TEXT {
            self.end();
        }
    }

    /// The user has heard enough.
    pub(crate) fn end(&mut self) {
        self.is_over = true;
    }

    /// Returns whether there was any sound.
    const fn has_begun(&self) -> bool {
        self.length > 0
    }

    /// Waits until it is over and everything has become words. Nothing is lost if this is dropped
    /// before that.
    pub(crate) async fn finish(&mut self) -> Ending {
        loop {
            if self.work.is_none() {
                if let Some(piece) = self.next_piece() {
                    self.understand(piece.into(), Duration::ZERO);
                } else if self.is_over {
                    return match self.error.take().filter(|_| !self.has_words) {
                        Some(error) => Ending::Failed(error),
                        None => Ending::Over(std::mem::take(&mut self.text)),
                    };
                }
            }
            let end = if self.has_begun() { self.last + GONE } else { self.began + PATIENCE };
            tokio::select! {
                (piece, heard) = async {
                    match &mut self.work {
                        Some(work) => work.await,
                        None => std::future::pending().await,
                    }
                } => {
                    self.work = None;
                    match heard {
                        Ok(heard) => {
                            (self.failures, self.lost) = (0, 0);
                            self.has_words |= !heard.text.trim().is_empty();
                            self.add(&heard.text);
                        }
                        Err(error) => self.fail(piece, error),
                    }
                }
                () = sleep_until(end), if !self.is_over => self.end(),
            }
        }
    }

    /// Has the server put a piece into words.
    fn understand(&mut self, piece: Arc<[i16]>, after: Duration) {
        let (ears, hint) = (self.ears.clone(), self.hint());
        let work = async move {
            sleep(after).await;
            let heard = ears.transcribe(&piece, hint.as_deref()).await;
            (piece, heard)
        };
        self.work = Some(work.boxed());
    }

    /// The server did not understand a piece. It gets it again, until it is clear that this is of no
    /// use. What there is so far is better than nothing then.
    fn fail(&mut self, piece: Arc<[i16]>, error: ServiceError) {
        self.failures += 1;
        if self.failures < TRIES {
            return self.understand(piece, PAUSE);
        }
        self.failures = 0;
        self.lost += 1;
        self.error = Some(error);
        self.add(GAP);
        if self.lost >= MOST_LOST {
            self.end();
            self.samples.clear();
        }
    }

    /// Returns the next sound that is to become words, if there is enough of it.
    fn next_piece(&mut self) -> Option<Vec<i16>> {
        let end = if self.samples.len() >= PIECE {
            seam(&self.samples[..PIECE])
        } else if self.is_over {
            self.samples.len()
        } else {
            return None;
        };
        let rest = self.samples.split_off(end);
        let piece = std::mem::replace(&mut self.samples, rest);
        let is_quiet = piece.iter().all(|sample| sample.unsigned_abs() <= SILENCE);
        if piece.len() < SHORTEST || is_quiet {
            // Speech recognition makes something up if there is nothing.
            return if self.samples.is_empty() { None } else { self.next_piece() };
        }
        Some(piece)
    }

    /// Returns the end of the text, so that the next piece goes on in the same way.
    fn hint(&self) -> Option<String> {
        let from = self.text.ceil_char_boundary(self.text.len().saturating_sub(HINT));
        (!self.text.is_empty()).then(|| self.text[from..].to_owned())
    }

    fn add(&mut self, heard: &str) {
        let heard = heard.trim();
        // Over music without words it says the same again and again.
        if heard.is_empty() || self.text.ends_with(heard) {
            return;
        }
        if !self.text.is_empty() {
            self.text.push('\n');
        }
        self.text.push_str(heard);
    }
}

/// Returns where to cut a piece: in the middle of the quietest place near its end.
fn seam(piece: &[i16]) -> usize {
    let from = piece.len() - SEAM;
    let loudness =
        |place: &[i16]| place.iter().map(|sample| u64::from(sample.unsigned_abs())).sum::<u64>();
    let places = piece[from..].as_chunks::<PLACE>().0.iter();
    // Of several, the last one, so that the piece is as long as possible.
    let quietest = places.enumerate().min_by_key(|(at, place)| (loudness(*place), SEAM - at));
    quietest.map_or(piece.len(), |(at, _)| from + at * PLACE + PLACE / 2)
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use tokio::time::timeout;

    use super::*;

    /// Writes down how many seconds a sound has, and remembers the hints.
    #[derive(Clone, Default)]
    struct FakeEars {
        /// What happens with the next pieces. After that, it understands everything.
        fails: Arc<Mutex<Vec<bool>>>,
        lengths: Arc<Mutex<Vec<usize>>>,
        hints: Arc<Mutex<Vec<Option<String>>>>,
    }

    impl Hear for FakeEars {
        fn is_local(&self) -> bool {
            true
        }

        async fn transcribe(
            &self,
            samples: &[i16],
            hint: Option<&str>,
        ) -> Result<Transcript, ServiceError> {
            tokio::task::yield_now().await;
            let mut fails = self.fails.lock().unwrap();
            if !fails.is_empty() && fails.remove(0) {
                return Err(ServiceError::Stopped("deaf".into()));
            }
            let mut lengths = self.lengths.lock().unwrap();
            lengths.push(samples.len());
            self.hints.lock().unwrap().push(hint.map(str::to_owned));
            Ok(format!("piece {}", lengths.len()).as_str().into())
        }
    }

    fn failing(fails: &[bool]) -> Arc<Mutex<Vec<bool>>> {
        Arc::new(Mutex::new(fails.to_vec()))
    }

    fn recorder(ears: &FakeEars, span: Span) -> Recorder<FakeEars> {
        let generation = Generation::default();
        let wish = Wish { request: "listen to this".into(), span, generation };
        Recorder { wish: Some(wish), ..Recorder::new(ears.clone()) }
    }

    /// Plays so many seconds, a tenth at a time, and lets it work meanwhile. Returns the text if it
    /// is over by then.
    async fn play(
        recorder: &mut Recorder<FakeEars>,
        sample: i16,
        seconds: usize,
    ) -> Option<String> {
        for _ in 0..seconds * 10 {
            recorder.hear(&[sample; SECOND / 10]);
            if let Ok(ending) = timeout(Duration::from_millis(1), recorder.finish()).await {
                return Some(text(ending));
            }
        }
        None
    }

    fn text(ending: Ending) -> String {
        match ending {
            Ending::Over(text) => text,
            Ending::Failed(error) => panic!("{error}"),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_video_is_over_when_it_is_silent() {
        let ears = FakeEars::default();
        let mut recorder = recorder(&ears, Span::Whole);
        // Nobody has pressed play yet, and then there is a pause in the middle.
        for (sample, seconds) in [(0, 3), (500, 60), (0, 4), (500, 5)] {
            assert_eq!(play(&mut recorder, sample, seconds).await, None);
        }
        let heard = play(&mut recorder, 0, 7).await;
        assert_eq!(heard.as_deref(), Some("piece 1\npiece 2\npiece 3"));
        let lengths = ears.lengths.lock().unwrap();
        // All of it, once. Only of the silence at the end some may be missing.
        let missing = 75 * SECOND - lengths.iter().sum::<usize>();
        assert!(missing < SHORTEST, "{lengths:?}");
        let hints = ears.hints.lock().unwrap();
        assert_eq!(hints[..2], [None, Some("piece 1".to_owned())]);
    }

    #[tokio::test(start_paused = true)]
    async fn people_in_a_meeting_may_think() {
        let ears = FakeEars::default();
        let mut recorder = recorder(&ears, Span::Live);
        assert_eq!(play(&mut recorder, 500, 5).await, None);
        assert_eq!(play(&mut recorder, 0, 60).await, None);
        recorder.end();
        assert_eq!(text(recorder.finish().await), "piece 1", "silence is not put into words");
    }

    #[tokio::test(start_paused = true)]
    async fn a_question_about_this_moment_does_not_take_long() {
        let ears = FakeEars::default();
        let mut recorder = recorder(&ears, Span::Moment);
        assert_eq!(play(&mut recorder, 500, 60).await.as_deref(), Some("piece 1"));
        assert_eq!(*ears.lengths.lock().unwrap(), [MOMENT]);
    }

    #[tokio::test(start_paused = true)]
    async fn it_does_not_wait_forever_for_a_sound() {
        let began = Instant::now();
        let mut recorder = recorder(&FakeEars::default(), Span::Whole);
        assert_eq!(text(recorder.finish().await), "");
        assert_eq!(began.elapsed(), PATIENCE);
    }

    #[tokio::test(start_paused = true)]
    async fn it_gives_up_if_nothing_can_be_understood() {
        for (span, seconds) in [(Span::Whole, 80), (Span::Moment, 20)] {
            let ears = FakeEars { fails: failing(&[true; 9]), ..FakeEars::default() };
            let mut recorder = recorder(&ears, span);
            for _ in 0..=seconds {
                recorder.hear(&vec![500; SECOND]);
            }
            assert!(matches!(recorder.finish().await, Ending::Failed(_)), "{span:?}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_server_that_fails_now_and_then_misses_nothing() {
        let ears = FakeEars { fails: failing(&[true, false, true, true]), ..FakeEars::default() };
        let mut recorder = recorder(&ears, Span::Whole);
        recorder.hear(&vec![500; PIECE * 2]);
        recorder.end();
        assert_eq!(text(recorder.finish().await), "piece 1\npiece 2");
        let heard: usize = ears.lengths.lock().unwrap().iter().sum();
        assert!(PIECE * 2 - heard < SHORTEST, "{heard}");
    }

    #[tokio::test(start_paused = true)]
    async fn what_is_lost_is_not_kept_quiet() {
        let fails = [vec![false], vec![true; TRIES], vec![false]].concat();
        let ears = FakeEars { fails: failing(&fails), ..FakeEars::default() };
        let mut recorder = recorder(&ears, Span::Whole);
        recorder.hear(&vec![500; PIECE * 3]);
        recorder.end();
        assert_eq!(text(recorder.finish().await), format!("piece 1\n{GAP}\npiece 2"));
    }

    #[tokio::test(start_paused = true)]
    async fn the_text_so_far_is_there_while_it_goes_on() {
        let ears = FakeEars::default();
        let mut recorder = recorder(&ears, Span::Live);
        assert_eq!(recorder.so_far(), "");
        assert_eq!(play(&mut recorder, 500, 60).await, None);
        assert_eq!(recorder.so_far(), "piece 1\npiece 2");
        recorder.text = "\u{e4}".repeat(SO_FAR);
        assert!(recorder.so_far().len() <= SO_FAR);
    }

    #[test]
    fn a_piece_ends_where_it_is_quiet() {
        let mut piece = vec![1_000; PIECE];
        let gap = PIECE - 2 * SECOND;
        piece[gap..gap + PLACE].fill(3);
        assert_eq!(seam(&piece), gap + PLACE / 2);
        assert_eq!(seam(&vec![0; PIECE]), PIECE - PLACE / 2, "as long as possible");
    }
}
