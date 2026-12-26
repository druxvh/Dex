//! Finds what is meant for Dex in everything the microphone picks up.
//!
//! Speech is looked at while it is still being said. That is how the name is noticed at once,
//! how a request gets through music that never pauses, and why the transcript is usually ready
//! by the time the user counts as done speaking.

use std::collections::VecDeque;
use std::fmt;
use std::time::Duration;

use dex_core::attention::{self, Order};
use dex_core::event::Attention;
use dex_core::kill::Generation;
use dex_core::media::{MIC_SAMPLE_RATE, SPEECH_PAUSE};
use futures_util::future::BoxFuture;
use tokio::time::{Instant, sleep_until};

use crate::ServiceError;

const SECOND: usize = MIC_SAMPLE_RATE as usize;

/// Shortest sound worth transcribing.
pub(crate) const SHORTEST: usize = SECOND / 4;
/// Sound after which to look for the name for the first time: enough for "Hey Dex".
const FIRST_LOOK: usize = SECOND * 6 / 5;
/// New sound between two looks for the name, in speech that goes on and on.
const NEXT_LOOK: usize = SECOND * 5 / 2;
/// Sound that is looked at twice, so that a name on the edge is not cut in half.
const OVERLAP: usize = SECOND;
/// How much of the beginning is kept in any case, because the name is usually there.
const BEGINNING: usize = SECOND * 5;
/// New sound between two looks at a request.
const REQUEST_LOOK: usize = SECOND * 3 / 10;
/// Added to the pause after speech, because the last sound fades out in it.
const FADING: usize = SECOND / 10;
/// A request is complete if nothing is added to it for this long, even if the music plays on.
const COMPLETE: usize = SECOND;
/// Longest request.
const LONGEST: usize = SECOND * 20;

/// How long Dex waits for the request after its name.
const INVITATION: Duration = Duration::from_secs(8);
/// How soon "… and then" has to follow a request to belong to it.
const CONTINUATION: Duration = Duration::from_millis(2_500);
/// How long after hearing others Dex does not take an unnamed word for a request.
const COMPANY: Duration = Duration::from_secs(20);

/// Turns sound into text.
pub(crate) trait Hear: Clone + Send + Sync + 'static {
    /// Returns whether looking often costs nothing and tells nobody.
    fn is_local(&self) -> bool;

    /// Transcribes `samples`. The hint makes it know Dex's name, and see it where it is not.
    fn transcribe(
        &self,
        samples: &[i16],
        hint: Option<&'static str>,
    ) -> impl Future<Output = Result<String, ServiceError>> + Send;
}

/// Teaches speech recognition the name, in both ways of saying it.
const HINT: &str = "Hey Dex, open Safari. Dex, stop.";

/// Something worth knowing.
#[derive(Debug)]
pub(crate) enum Noticed {
    /// The user is speaking to Dex, and has said this much.
    Speaking(String),
    /// The user is done, and wants this.
    Asked(Order, Generation),
    /// It was not meant for Dex, or nothing came after the name.
    Nothing,
    /// Speech recognition does not work.
    Failed(ServiceError),
}

/// Sound from when someone starts speaking until they stop.
#[derive(Debug)]
struct Utterance {
    generation: Generation,
    began: Instant,
    /// What may still matter of it.
    samples: Vec<i16>,
    /// Samples that were dropped from the front. Every position below counts them.
    dropped: usize,
    ended: bool,
    /// How it is known that it is meant for Dex.
    call: Call,
    /// Dex has asked something, so "great" can be a yes.
    answers: bool,
    /// Up to where it has been looked at, and what was said to Dex there.
    seen: usize,
    said: String,
    /// Up to where that last changed.
    changed: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Call {
    /// It is not, so far.
    No,
    /// Dex expects an answer, so it probably is.
    Expected,
    /// It contains the name.
    Named,
}

impl Utterance {
    fn new(generation: Generation, call: Call) -> Self {
        Self {
            generation,
            began: Instant::now(),
            samples: Vec::new(),
            dropped: 0,
            ended: false,
            call,
            answers: false,
            seen: 0,
            said: String::new(),
            changed: 0,
        }
    }

    fn length(&self) -> usize {
        self.dropped + self.samples.len()
    }

    /// Forgets the sound before `position`.
    fn drop_before(&mut self, position: usize) {
        let count = position.saturating_sub(self.dropped).min(self.samples.len());
        self.samples.drain(..count);
        self.dropped += count;
    }

    /// Returns whether nothing was said after the last look.
    fn is_seen(&self) -> bool {
        self.ended && self.seen > 0 && self.seen + SPEECH_PAUSE >= self.length() + FADING
    }

    /// Returns whether it is time to look at it.
    fn is_due(&self, is_local: bool) -> bool {
        let new = self.length() - self.seen;
        match self.call {
            _ if self.ended => true,
            _ if !is_local => false,
            Call::No if self.seen == 0 => new >= FIRST_LOOK,
            Call::No => new >= NEXT_LOOK,
            Call::Expected | Call::Named => new >= REQUEST_LOOK.max(SHORTEST),
        }
    }
}

/// What a look at an utterance found.
#[derive(Debug)]
struct Look {
    upto: usize,
    /// What was said to Dex, or `None` if it was not called.
    said: Option<String>,
    /// The name was in it.
    named: bool,
}

/// Decides what is meant for Dex.
pub(crate) struct Listener<H> {
    ears: H,
    /// In the order they were said. Only the first is looked at, and only the last can grow.
    utterances: VecDeque<Utterance>,
    /// The look at the first one.
    look: Option<BoxFuture<'static, Result<Look, ServiceError>>>,
    /// Until when the next words need no name, because it was said on its own.
    invited: Option<Instant>,
    /// Until when "and then …" belongs to the last request.
    continues: Option<Instant>,
    /// Until when kind words need no name, because Dex has just done something.
    thanked: Option<Instant>,
    /// When someone last spoke to someone else. That can be a singer.
    company: Option<Instant>,
    /// The user already knows that speech recognition does not work.
    complained: bool,
}

impl<H> fmt::Debug for Listener<H> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Listener").field("engaged", &self.is_engaged()).finish_non_exhaustive()
    }
}

impl<H> Listener<H> {
    pub(crate) const fn new(ears: H) -> Self {
        Self {
            ears,
            utterances: VecDeque::new(),
            look: None,
            invited: None,
            continues: None,
            thanked: None,
            company: None,
            complained: false,
        }
    }

    /// Someone started speaking.
    pub(crate) fn begin(&mut self, generation: Generation, attention: Attention) {
        self.end();
        let now = Instant::now();
        let is_invited = self.invited.is_some_and(|until| now < until);
        let has_company = self.company.is_some_and(|last| now < last + COMPANY);
        let is_expected = is_invited || (attention == Attention::FollowUp && !has_company);
        let call = if is_expected { Call::Expected } else { Call::No };
        let answers = is_expected && !is_invited;
        self.utterances.push_back(Utterance { answers, ..Utterance::new(generation, call) });
    }

    /// Dex has done something, so the next kind words are probably for it.
    pub(crate) fn expect_thanks(&mut self) {
        self.thanked = Some(Instant::now() + INVITATION);
    }

    /// They said this.
    pub(crate) fn hear(&mut self, samples: &[i16]) {
        let Some(utterance) = self.utterances.back_mut().filter(|last| !last.ended) else { return };
        utterance.samples.extend_from_slice(samples);
        // Only if nobody looks at it, because the server is slow or not on this computer.
        if utterance.call == Call::No && utterance.samples.len() > LONGEST {
            utterance.drop_before(utterance.length() - LONGEST * 3 / 4);
        }
    }

    /// They stopped speaking.
    pub(crate) fn end(&mut self) {
        if let Some(utterance) = self.utterances.back_mut() {
            utterance.ended = true;
        }
    }

    /// Forgets everything that was said.
    pub(crate) fn clear(&mut self) {
        self.utterances.clear();
        self.look = None;
        self.invited = None;
        self.continues = None;
    }

    /// Returns whether the user is speaking to Dex, or about to.
    pub(crate) fn is_engaged(&self) -> bool {
        self.invited.is_some() || self.utterances.iter().any(|said| said.call != Call::No)
    }
}

impl<H: Hear> Listener<H> {
    /// Waits until there is something to know.
    ///
    /// Cancel safe: a look that has started goes on with the next call.
    pub(crate) async fn next(&mut self) -> Noticed {
        loop {
            if self.look.is_none()
                && let Some(noticed) = self.look_again()
            {
                return noticed;
            }
            let invited = self.invited;
            let look = async {
                match &mut self.look {
                    Some(look) => look.await,
                    None => std::future::pending().await,
                }
            };
            let look = tokio::select! {
                look = look => look,
                () = async {
                    match invited {
                        Some(until) => sleep_until(until).await,
                        None => std::future::pending().await,
                    }
                } => {
                    self.invited = None;
                    return Noticed::Nothing;
                }
            };
            self.look = None;
            let noticed = match look {
                Ok(look) => {
                    self.complained = false;
                    self.learn(look)
                }
                Err(error) => self.complain(error),
            };
            if let Some(noticed) = noticed {
                return noticed;
            }
        }
    }

    /// Starts to look at the first utterance if it is time, or finishes with it.
    fn look_again(&mut self) -> Option<Noticed> {
        let first = self.utterances.front()?;
        if first.is_seen() || (first.ended && first.length() < SHORTEST) {
            return Some(self.finish());
        }
        if !first.is_due(self.ears.is_local()) {
            return None;
        }
        let ears = self.ears.clone();
        let samples = first.samples.clone();
        let (upto, call, from_start) = (first.length(), first.call, first.dropped == 0);
        self.look = Some(Box::pin(async move {
            let (said, named) = look(&ears, &samples, call, from_start).await?;
            Ok(Look { upto, said, named })
        }));
        None
    }

    /// Takes in what a look found.
    fn learn(&mut self, look: Look) -> Option<Noticed> {
        let first = self.utterances.front_mut()?;
        let is_first_look = std::mem::replace(&mut first.seen, look.upto) == 0;
        let Some(said) = look.said else {
            let was_expected = first.call != Call::No;
            first.call = Call::No;
            first.said.clear();
            if !first.ended {
                if !is_first_look {
                    self.company = Some(Instant::now());
                }
                if look.upto > BEGINNING {
                    first.drop_before(look.upto.saturating_sub(OVERLAP));
                }
            }
            return was_expected.then_some(Noticed::Nothing);
        };
        if look.named {
            first.call = Call::Named;
        }
        let is_belated = first.call == Call::No;
        if !attention::same_words(&first.said, &said) || first.changed == 0 {
            first.said = said;
            first.changed = look.upto;
        }
        if first.is_seen() || is_belated {
            return None; // finished next
        }
        let quiet = first.seen - first.changed;
        let is_complete = first.call == Call::Named
            && quiet >= COMPLETE
            // After kind words there is often more.
            && matches!(attention::order(&first.said), Some(Order::Task(_) | Order::Stop { .. }));
        let is_too_long = first.length() - first.dropped >= LONGEST;
        let is_nothing = quiet >= LONGEST / 2;
        if is_complete || is_too_long || is_nothing {
            return Some(self.split());
        }
        Some(Noticed::Speaking(first.said.clone()))
    }

    /// Ends a request in the middle of a sound that goes on.
    fn split(&mut self) -> Noticed {
        self.company = Some(Instant::now());
        let Some(first) = self.utterances.front_mut() else { return Noticed::Nothing };
        let (order, call) = (attention::order(&first.said), first.call);
        first.drop_before(first.seen);
        first.said.clear();
        (first.call, first.changed) = (Call::No, 0);
        self.invited = None;
        match order {
            // Twenty seconds without a pause, and nobody said its name: that is a song.
            Some(order) if call == Call::Named => Noticed::Asked(order, first.generation),
            _ => Noticed::Nothing,
        }
    }

    /// Takes the first utterance off the list, and decides what it was.
    fn finish(&mut self) -> Noticed {
        let Some(first) = self.utterances.pop_front() else { return Noticed::Nothing };
        let continues = self.continues.is_some_and(|until| first.began < until)
            && attention::continues(&first.said);
        let is_thanked = self.thanked.is_some_and(|until| first.began < until);
        match (first.call, attention::order(&first.said)) {
            (Call::Expected, Some(Order::Enjoy(feeling)))
                if first.answers && feeling.can_answer() =>
            {
                Noticed::Asked(Order::Task(first.said), first.generation)
            }
            (Call::No, Some(order @ Order::Enjoy(_))) if is_thanked => {
                Noticed::Asked(order, first.generation)
            }
            (Call::Named | Call::Expected, Some(order)) => {
                self.invited = None;
                self.continues = Some(Instant::now() + CONTINUATION);
                Noticed::Asked(order, first.generation)
            }
            (Call::Named, None) => {
                self.invited = Some(Instant::now() + INVITATION);
                // The request may already have begun.
                for next in &mut self.utterances {
                    next.call = Call::Expected;
                }
                Noticed::Speaking(String::new())
            }
            (Call::Expected, None) => Noticed::Nothing,
            (Call::No, Some(order)) if continues => Noticed::Asked(order, first.generation),
            (Call::No, _) => {
                if first.length() >= SHORTEST {
                    self.company = Some(Instant::now());
                }
                Noticed::Nothing
            }
        }
    }

    fn complain(&mut self, error: ServiceError) -> Option<Noticed> {
        let first = self.utterances.front_mut()?;
        let was_called = first.call != Call::No;
        if first.ended {
            self.utterances.pop_front();
        } else {
            first.seen = first.length(); // not again right away
        }
        let is_news = !std::mem::replace(&mut self.complained, true);
        (is_news || was_called).then_some(Noticed::Failed(error))
    }
}

/// Transcribes `samples`, and returns what was said to Dex and whether by name.
async fn look<H: Hear>(
    ears: &H,
    samples: &[i16],
    call: Call,
    from_start: bool,
) -> Result<(Option<String>, bool), ServiceError> {
    let heard = ears.transcribe(samples, Some(HINT)).await?;
    let Some(rest) = attention::addressed(&heard, from_start) else {
        return Ok(match call {
            Call::No if attention::continues(&heard) || attention::is_kind(&heard) => {
                (Some(heard), false)
            }
            Call::No => (None, false),
            Call::Expected | Call::Named => (Some(heard), false),
        });
    };
    // With a hint, silence and music sound like the hint. Then only a second opinion counts.
    if call == Call::Named && !attention::is_part_of(rest, HINT) {
        return Ok((Some(rest.to_owned()), true));
    }
    let plain = ears.transcribe(samples, None).await?;
    if attention::confirms(rest, &plain) {
        return Ok((Some(rest.to_owned()), true));
    }
    Ok(match call {
        Call::No => (None, false),
        // It said something, but not what the hint suggests.
        Call::Expected | Call::Named => {
            let rest = attention::addressed(&plain, from_start).unwrap_or(&plain);
            (Some(rest.to_owned()), false)
        }
    })
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// What the microphone can pick up in these tests. A word takes a third of a second.
    const WORDS: [&str; 22] = [
        "", "hey", "dex", "open", "mail", "stop", "the", "music", "and", "then", "maps", "love",
        "me", "tender", "what", "is", "that", "no", "close", "it", "(music)", "cool",
    ];
    const WORD: usize = SECOND / 3;
    const MUSIC: i16 = 20;

    /// Hears one word for each stretch of equal samples, and is as gullible as the real thing:
    /// with a hint, music sounds like the hint.
    #[derive(Clone, Default)]
    struct FakeEars {
        is_remote: bool,
        is_deaf: bool,
        /// Makes no sense of anything shorter, as with someone who speaks over music.
        needs: usize,
        looks: Arc<AtomicUsize>,
    }

    impl Hear for FakeEars {
        fn is_local(&self) -> bool {
            !self.is_remote
        }

        async fn transcribe(
            &self,
            samples: &[i16],
            hint: Option<&'static str>,
        ) -> Result<String, ServiceError> {
            self.looks.fetch_add(1, Ordering::Relaxed);
            tokio::task::yield_now().await;
            if self.is_deaf {
                return Err(ServiceError::Stopped("deaf".into()));
            }
            if samples.len() < self.needs {
                return Ok("There.".into());
            }
            let parts = samples.chunk_by(|one, other| one == other);
            let heard: Vec<i16> = parts
                .filter(|part| part.len() > WORD / 2 && part[0] != 0)
                .map(|part| part[0])
                .collect();
            if hint.is_some() && !heard.is_empty() && heard.iter().all(|word| *word == MUSIC) {
                return Ok("Dex, stop.".into());
            }
            let words = heard.iter().map(|word| WORDS[usize::try_from(*word).unwrap()]);
            Ok(words.collect::<Vec<_>>().join(" "))
        }
    }

    struct Room {
        listener: Listener<FakeEars>,
        noticed: Vec<String>,
    }

    impl Room {
        fn new(ears: FakeEars) -> Self {
            Self { listener: Listener::new(ears), noticed: Vec::new() }
        }

        /// Lets the listener work until it has to wait.
        async fn settle(&mut self) {
            while let Ok(noticed) =
                tokio::time::timeout(Duration::from_millis(1), self.listener.next()).await
            {
                self.noticed.push(match noticed {
                    Noticed::Speaking(text) => format!("... {text}"),
                    Noticed::Asked(Order::Task(task), _) => format!("do {task}"),
                    Noticed::Asked(Order::Stop { .. }, _) => "stop".into(),
                    Noticed::Asked(Order::Enjoy(feeling), _) => format!("enjoy {feeling:?}"),
                    Noticed::Nothing => continue,
                    Noticed::Failed(_) => "failed".into(),
                });
            }
        }

        async fn sound(&mut self, value: i16, length: usize) {
            for chunk in vec![value; length].chunks(512) {
                self.listener.hear(chunk);
                self.settle().await;
            }
        }

        /// Someone says this, with music after it that never pauses if `goes_on`.
        async fn say(&mut self, attention: Attention, text: &str, goes_on: bool) {
            self.listener.begin(Generation::default(), attention);
            for word in text.split(' ') {
                let value = WORDS.iter().position(|known| *known == word).unwrap();
                self.sound(i16::try_from(value).unwrap(), WORD).await;
                self.sound(0, 200).await;
            }
            if !goes_on {
                self.sound(0, SPEECH_PAUSE).await;
                self.listener.end();
                self.settle().await;
            }
        }

        /// What was noticed since the last time, without what was only half said.
        fn orders(&mut self) -> Vec<String> {
            let noticed = std::mem::take(&mut self.noticed);
            noticed.into_iter().filter(|what| !what.starts_with("...")).collect()
        }
    }

    #[tokio::test(start_paused = true)]
    async fn kind_words_need_the_name_or_something_to_be_kind_about() {
        let mut room = Room::new(FakeEars::default());
        room.say(Attention::Name, "cool", false).await;
        assert_eq!(room.orders(), [""; 0], "somebody else was meant");
        room.say(Attention::Name, "hey dex cool", false).await;
        assert_eq!(room.orders(), ["enjoy Praised"]);
        room.listener.expect_thanks();
        room.say(Attention::Name, "cool", false).await;
        assert_eq!(room.orders(), ["enjoy Praised"]);
        tokio::time::sleep(INVITATION + COMPANY).await;
        room.say(Attention::Name, "cool", false).await;
        assert_eq!(room.orders(), [""; 0], "that was too long ago");
        tokio::time::sleep(COMPANY).await;
        room.say(Attention::FollowUp, "cool", false).await;
        assert_eq!(room.orders(), ["do cool"], "Dex asked, and this is a yes");
    }

    #[tokio::test(start_paused = true)]
    async fn lyrics_and_music_reach_nobody() {
        let mut room = Room::new(FakeEars::default());
        room.say(Attention::Name, "love me tender", false).await;
        room.say(Attention::Name, "stop the music", false).await;
        room.say(Attention::Name, "(music)", false).await;
        room.say(Attention::Name, "love", true).await;
        room.sound(MUSIC, SECOND * 60).await;
        assert_eq!(room.noticed, [""; 0], "not even for a moment");
        assert!(!room.listener.is_engaged());
        let kept = room.listener.utterances[0].samples.len();
        assert!(kept < SECOND * 5, "{kept} samples of a song are kept");
    }

    #[tokio::test(start_paused = true)]
    async fn the_name_is_noticed_while_the_user_still_speaks() {
        let mut room = Room::new(FakeEars::default());
        room.say(Attention::Name, "hey dex open mail and then maps", true).await;
        assert!(room.listener.is_engaged());
        assert!(room.noticed[0].starts_with("... "), "{:?}", room.noticed);
        let before = room.listener.ears.looks.load(Ordering::Relaxed);
        // What is said is known before the pause that ends it is over.
        room.sound(0, SPEECH_PAUSE).await;
        let during = room.listener.ears.looks.load(Ordering::Relaxed);
        room.listener.end();
        room.settle().await;
        assert_eq!(room.orders(), ["do open mail and then maps"]);
        assert!(during > before);
        assert_eq!(room.listener.ears.looks.load(Ordering::Relaxed), during, "no wait at the end");
        assert!(!room.listener.is_engaged());
    }

    #[tokio::test(start_paused = true)]
    async fn a_name_that_was_missed_at_first_is_still_there_later() {
        let mut room = Room::new(FakeEars { needs: SECOND * 2, ..FakeEars::default() });
        room.say(Attention::Name, "dex close it and then open mail", false).await;
        assert_eq!(room.orders(), ["do close it and then open mail"]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_short_stop_is_checked_twice_and_obeyed() {
        let mut room = Room::new(FakeEars::default());
        room.say(Attention::Name, "dex stop", false).await;
        assert_eq!(room.orders(), ["stop"]);
        room.say(Attention::Name, "dex stop the music", false).await;
        assert_eq!(room.orders(), ["do stop the music"]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_request_gets_through_music_that_never_pauses() {
        let mut room = Room::new(FakeEars::default());
        room.say(
            Attention::Name,
            "love me tender love me tender love me tender hey dex open mail",
            true,
        )
        .await;
        room.sound(0, SECOND * 2).await;
        assert_eq!(room.orders(), ["do open mail"]);
        room.sound(MUSIC, SECOND * 10).await;
        assert_eq!(room.orders(), [""; 0], "the music goes on without Dex");
    }

    #[tokio::test(start_paused = true)]
    async fn the_name_alone_waits_for_the_request() {
        let mut room = Room::new(FakeEars::default());
        room.say(Attention::Name, "hey dex", false).await;
        assert!(room.listener.is_engaged() && room.orders().is_empty());
        room.say(Attention::Name, "open maps", false).await;
        assert_eq!(room.orders(), ["do open maps"]);
        assert!(!room.listener.is_engaged());

        room.say(Attention::Name, "hey dex", false).await;
        tokio::time::sleep(INVITATION).await;
        room.settle().await;
        assert!(!room.listener.is_engaged(), "it does not wait for ever");
        room.say(Attention::Name, "open maps", false).await;
        assert_eq!(room.orders(), [""; 0]);
    }

    #[tokio::test(start_paused = true)]
    async fn an_afterthought_needs_no_name_but_only_right_away() {
        let mut room = Room::new(FakeEars::default());
        room.say(Attention::Name, "hey dex open mail", false).await;
        room.say(Attention::Name, "and then open maps", false).await;
        room.say(Attention::Name, "what is that", false).await;
        assert_eq!(room.orders(), ["do open mail", "do and then open maps"]);
        tokio::time::sleep(CONTINUATION).await;
        room.say(Attention::Name, "and then open maps", false).await;
        assert_eq!(room.orders(), [""; 0]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_follow_up_needs_no_name_unless_others_are_talking() {
        let mut room = Room::new(FakeEars::default());
        room.say(Attention::FollowUp, "close it", false).await;
        assert_eq!(room.orders(), ["do close it"]);
        room.say(Attention::FollowUp, "(music)", false).await;
        assert_eq!(room.orders(), [""; 0], "music is not a request, and least of all to stop");

        room.say(Attention::Name, "love me tender", false).await;
        room.say(Attention::FollowUp, "love me tender", false).await;
        assert_eq!(room.orders(), [""; 0]);
        room.say(Attention::FollowUp, "hey dex close it", false).await;
        assert_eq!(room.orders(), ["do close it"]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_server_elsewhere_is_asked_once_per_utterance() {
        let ears = FakeEars { is_remote: true, ..FakeEars::default() };
        let mut room = Room::new(ears);
        room.say(Attention::Name, "love me tender love me tender love me tender", false).await;
        assert_eq!(room.listener.ears.looks.load(Ordering::Relaxed), 1);
        room.say(Attention::Name, "hey dex open mail", false).await;
        assert_eq!(room.orders(), ["do open mail"]);
        // Nothing is sent of a sound that never ends, and little of it is kept.
        let before = room.listener.ears.looks.load(Ordering::Relaxed);
        room.listener.begin(Generation::default(), Attention::Name);
        room.sound(MUSIC, SECOND * 60).await;
        assert_eq!(room.listener.ears.looks.load(Ordering::Relaxed), before);
        assert!(room.listener.utterances[0].samples.len() <= LONGEST);
    }

    #[tokio::test(start_paused = true)]
    async fn deaf_ears_are_reported_once() {
        let mut room = Room::new(FakeEars { is_deaf: true, ..FakeEars::default() });
        for _ in 0..3 {
            room.say(Attention::Name, "love me tender love me", false).await;
        }
        assert_eq!(room.orders(), ["failed"]);
    }

    #[tokio::test(start_paused = true)]
    async fn the_kill_switch_forgets_what_was_being_said() {
        let mut room = Room::new(FakeEars::default());
        room.say(Attention::Name, "hey dex open mail and", true).await;
        assert!(room.listener.is_engaged());
        room.listener.clear();
        room.sound(4, WORD).await;
        room.listener.end();
        room.settle().await;
        assert_eq!(room.orders(), [""; 0]);
        assert!(!room.listener.is_engaged());
    }
}
