//! Finds what is meant for Dex in everything the microphone picks up.
//!
//! Speech is looked at while it is still being said. That is how the name is noticed at once,
//! how a request gets through music that never pauses, and why the transcript is usually ready
//! by the time the user counts as done speaking. What is clear and harmless does not even wait
//! for that, and whoever stops to think in the middle of a sentence can go on.

use std::collections::VecDeque;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use dex_core::apps;
use dex_core::attention::{self, Order};
use dex_core::event::Attention;
use dex_core::instant;
use dex_core::kill::Generation;
use dex_core::media::{MIC_SAMPLE_RATE, SHORT_PAUSE, SPEECH_PAUSE};
use dex_core::scroll::{self, Motion};
use dex_core::sound;
use futures_util::future::BoxFuture;
use tokio::time::{Instant, sleep_until};

use crate::ServiceError;
use crate::built_in::CALLS;
use crate::speech::{Hint, Transcript};

const SECOND: usize = MIC_SAMPLE_RATE as usize;

/// Shortest sound worth transcribing.
pub(crate) const SHORTEST: usize = SECOND / 4;
/// Sound after which to look for the name for the first time: enough for "Hey Dex", and for the
/// moment before it that is recorded as well.
const FIRST_LOOK: usize = SECOND * 9 / 10;
/// New sound after which to look again if that was only half a call.
const SECOND_LOOK: usize = SECOND * 4 / 10;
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
/// The same if it is clear and harmless.
const COMPLETE_IF_CLEAR: usize = SECOND / 2;
/// Longest request.
const LONGEST: usize = SECOND * 20;

/// How long Dex waits for the request after its name.
const INVITATION: Duration = Duration::from_secs(8);
/// How soon "\u{2026} and then" has to follow a request to belong to it.
const CONTINUATION: Duration = Duration::from_millis(2_500);
/// How soon anything else has to follow a request to belong to it.
const AFTERTHOUGHT: Duration = Duration::from_millis(900);
/// Longest second half that needs no name. Whoever goes on for longer sings, or speaks to somebody
/// else.
const LONGEST_REST: usize = SECOND * 6;
/// How long Dex waits for the rest of a request that cannot be over.
const PATIENCE: Duration = Duration::from_millis(2_500);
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
        hint: Option<&Hint>,
    ) -> impl Future<Output = Result<Transcript, ServiceError>> + Send;
}

/// Applications the hint names. Whisper only reads the end of a long hint, and Dex's own name is
/// at its beginning.
const MOST_NAMES: usize = 24;
/// Those that are named if nobody must hear what is installed here.
const COMMON: [&str; 10] = [
    "Safari", "Chrome", "Notes", "Mail", "Calendar", "Music", "WhatsApp", "Slack", "Spotify",
    "VS Code",
];

/// Teaches speech recognition the name, in both ways of saying it, and what is asked for most.
fn hint(names: &[&str]) -> Hint {
    let all = match names {
        [] => "Safari".to_owned(),
        [name] => (*name).to_owned(),
        [others @ .., last] => format!("{} and {last}", others.join(", ")),
    };
    Hint {
        text: format!("Hey Dex, open {all}. Dex, mute. Dex, stop.").into(),
        names: CALLS.iter().chain(names).map(|name| (*name).to_owned()).collect(),
    }
}

/// Something worth knowing.
#[derive(Debug)]
pub(crate) enum Noticed {
    /// The user is speaking to Dex, and has said this much.
    Speaking(String),
    /// The user wants this.
    Asked(Order, Generation),
    /// There is more to the request before.
    Added(Addition),
    /// It was not meant for Dex, or nothing came after the name.
    Nothing,
    /// Speech recognition does not work.
    Failed(ServiceError),
}

/// The second half of a request that was passed on too early.
#[derive(Debug)]
pub(crate) struct Addition {
    /// What was passed on.
    pub(crate) before: String,
    /// What has come now.
    pub(crate) rest: String,
    /// Both together.
    pub(crate) whole: String,
    pub(crate) generation: Generation,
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
    /// Where the last word ended, if nothing has been said since.
    quiet: Option<usize>,
    /// Up to where it has been dealt with, if its first part did not have to wait for the rest.
    done: usize,
    /// How it is known that it is meant for Dex.
    call: Call,
    /// Dex has asked something, so "great" can be a yes.
    answers: bool,
    /// Up to where it has been looked at, and what was said to Dex there.
    seen: usize,
    said: String,
    /// Up to where that last changed.
    changed: usize,
    /// What was seen can end in the middle of a call.
    is_opening: bool,
    /// What Dex did when it began.
    meanwhile: Meanwhile,
}

/// What Dex does meanwhile. A word that can only be about that needs no name.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Meanwhile {
    /// This scrolls by itself.
    scrolls: Option<Motion>,
    /// It listens to what the Mac plays.
    listens: bool,
}

impl Meanwhile {
    fn is_meant(self, text: &str) -> bool {
        let is_stop = || matches!(attention::order(text), Some(Order::Stop { then: None }));
        (self.scrolls.is_some() && (scroll::read(text, self.scrolls).is_some() || is_stop()))
            || (self.listens && sound::says_enough(text))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Call {
    /// It is not, so far.
    No,
    /// It follows a request so closely that it may be the rest of it.
    More,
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
            quiet: None,
            done: 0,
            call,
            answers: false,
            seen: 0,
            said: String::new(),
            changed: 0,
            is_opening: true,
            meanwhile: Meanwhile::default(),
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

    /// Returns whether nothing was said after `position`.
    fn is_quiet_after(&self, position: usize) -> bool {
        position > 0 && self.quiet.is_some_and(|quiet| position >= quiet + FADING)
    }

    /// Returns whether nothing was said after the last look.
    fn is_seen(&self) -> bool {
        self.is_quiet_after(self.seen)
    }

    /// Returns whether nothing was said after the part that has been dealt with.
    fn is_empty(&self) -> bool {
        self.is_quiet_after(self.done)
    }

    /// Returns whether it goes on for too long to be the rest of a request.
    fn is_talk(&self) -> bool {
        let end = self.quiet.unwrap_or(self.length());
        self.call == Call::More && end.saturating_sub(self.done) > LONGEST_REST
    }

    /// Returns whether it is time to look at it.
    fn is_due(&self, is_local: bool) -> bool {
        let new = self.length() - self.seen;
        let is_paused = self.quiet.is_some();
        match self.call {
            _ if self.ended => true,
            _ if !is_local => false,
            // Later pauses are too many in talk that is not for Dex.
            Call::No if is_paused && self.length() < BEGINNING => true,
            Call::No if self.seen == 0 => new >= FIRST_LOOK,
            Call::No if self.is_opening => new >= SECOND_LOOK,
            Call::No => new >= NEXT_LOOK,
            _ if is_paused => true,
            Call::More | Call::Expected | Call::Named => new >= REQUEST_LOOK.max(SHORTEST),
        }
    }
}

/// What a look at an utterance found.
#[derive(Debug)]
struct Look {
    /// What was said to Dex, or `None` if it was not called.
    said: Option<String>,
    /// The name was in it.
    named: bool,
    /// It can end in the middle of a call.
    is_opening: bool,
}

/// A look that is not over yet.
struct Looking {
    upto: usize,
    work: BoxFuture<'static, Result<Look, ServiceError>>,
}

/// What was last said to Dex.
#[derive(Debug)]
struct Last {
    text: String,
    generation: Generation,
    /// When it was over.
    at: Instant,
    /// It cannot be all, so Dex waits for the rest before it does anything.
    is_held: bool,
}

/// Decides what is meant for Dex.
pub(crate) struct Listener<H> {
    ears: H,
    hint: Hint,
    /// What is installed, to know which commands are clear.
    apps: Arc<[String]>,
    /// In the order they were said. Only the first is looked at, and only the last can grow.
    utterances: VecDeque<Utterance>,
    /// The look at the first one.
    look: Option<Looking>,
    /// Until when the next words need no name, because it was said on its own.
    invited: Option<Instant>,
    /// What there may be more of.
    last: Option<Last>,
    /// Until when kind words need no name, because Dex has just done something.
    thanked: Option<Instant>,
    /// When someone last spoke to someone else. That can be a singer.
    company: Option<Instant>,
    meanwhile: Meanwhile,
    /// The user already knows that speech recognition does not work.
    complained: bool,
}

impl<H> fmt::Debug for Listener<H> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Listener").field("engaged", &self.is_engaged()).finish_non_exhaustive()
    }
}

impl<H> Listener<H> {
    pub(crate) fn new(ears: H) -> Self {
        Self {
            ears,
            hint: hint(&COMMON),
            apps: Arc::default(),
            utterances: VecDeque::new(),
            look: None,
            invited: None,
            last: None,
            thanked: None,
            company: None,
            meanwhile: Meanwhile::default(),
            complained: false,
        }
    }

    /// Someone started speaking.
    pub(crate) fn begin(&mut self, generation: Generation, attention: Attention) {
        self.end();
        let now = Instant::now();
        let has_company = self.company.is_some_and(|last| now < last + COMPANY);
        let is_awaited = self.invited.is_some_and(|until| now < until)
            || self.last.as_ref().is_some_and(|last| last.is_held);
        let is_answer = attention == Attention::FollowUp && !has_company;
        let is_close = self.last.as_ref().is_some_and(|last| now < last.at + AFTERTHOUGHT);
        let call = if is_awaited || is_answer {
            Call::Expected
        } else if is_close && !has_company {
            Call::More
        } else {
            Call::No
        };
        let answers = is_answer && !is_awaited;
        // A video that says "wait" must not end anything.
        let is_strict = attention == Attention::OnlyName;
        let meanwhile = if is_strict { Meanwhile::default() } else { self.meanwhile };
        let utterance = Utterance { answers, meanwhile, ..Utterance::new(generation, call) };
        self.utterances.push_back(utterance);
    }

    /// Something scrolls by itself from now on, or nothing does any more.
    pub(crate) const fn follow(&mut self, scrolls: Option<Motion>) {
        self.meanwhile.scrolls = scrolls;
    }

    /// Dex listens to what the Mac plays from now on, or it does not any more.
    pub(crate) const fn listen_along(&mut self, listens: bool) {
        self.meanwhile.listens = listens;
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

    /// They have said nothing for a moment.
    pub(crate) fn pause(&mut self) {
        let is_first = self.utterances.len() == 1;
        let Some(last) = self.utterances.back_mut().filter(|last| !last.ended) else { return };
        last.quiet = Some(last.length().saturating_sub(SHORT_PAUSE));
        // A look that misses the last words only keeps the one waiting that has them.
        let is_urgent = last.call != Call::No || last.length() < BEGINNING;
        self.look.take_if(|look| is_first && is_urgent && !last.is_quiet_after(look.upto));
    }

    /// They go on.
    pub(crate) fn resume(&mut self) {
        if let Some(last) = self.utterances.back_mut().filter(|last| !last.ended) {
            last.quiet = None;
        }
    }

    /// They stopped speaking.
    pub(crate) fn end(&mut self) {
        if let Some(last) = self.utterances.back_mut().filter(|last| !last.ended) {
            last.ended = true;
            last.quiet = Some(last.length().saturating_sub(SPEECH_PAUSE));
        }
    }

    /// Forgets everything that was said.
    pub(crate) fn clear(&mut self) {
        self.utterances.clear();
        self.look = None;
        self.invited = None;
        self.last = None;
    }

    /// Returns whether the user is speaking to Dex, or about to.
    pub(crate) fn is_engaged(&self) -> bool {
        self.invited.is_some()
            || self.last.as_ref().is_some_and(|last| last.is_held)
            || self.utterances.iter().any(|said| said.call != Call::No && !said.is_empty())
    }

    /// Returns until when to wait for words that have not come.
    fn deadline(&self) -> Option<Instant> {
        let held = self.last.as_ref().filter(|last| last.is_held && self.utterances.is_empty());
        self.invited.or(held.map(|last| last.at + PATIENCE))
    }

    /// Returns whether an order can be carried out before it is certain that nothing follows.
    fn is_ready(&self, order: &Order) -> bool {
        match order {
            Order::Stop { then } => then.is_none(),
            Order::Task(task) => {
                scroll::read(task, self.meanwhile.scrolls).is_some()
                    || (self.meanwhile.listens && sound::says_enough(task))
                    || instant::read(task, &self.apps)
                        .is_some_and(|actions| instant::is_harmless(&actions))
            }
            Order::Enjoy(_) => true,
        }
    }
}

impl<H: Hear> Listener<H> {
    /// Learns which applications the user may name: those that are open, and all others.
    pub(crate) fn know(&mut self, running: &[String], installed: &Arc<[String]>) {
        self.apps = Arc::clone(installed);
        // Nobody else learns what is on this computer.
        if self.ears.is_local() {
            let names = running.iter().chain(installed.iter()).map(String::as_str);
            self.hint = hint(&apps::spoken(names, MOST_NAMES));
        }
    }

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
            let deadline = self.deadline();
            let look = async {
                match &mut self.look {
                    Some(look) => (look.upto, (&mut look.work).await),
                    None => std::future::pending().await,
                }
            };
            let (upto, look) = tokio::select! {
                look = look => look,
                () = async {
                    match deadline {
                        Some(until) => sleep_until(until).await,
                        None => std::future::pending().await,
                    }
                } => return self.give_up(),
            };
            self.look = None;
            let noticed = match look {
                Ok(look) => {
                    self.complained = false;
                    self.learn(look, upto)
                }
                Err(error) => self.complain(error),
            };
            if let Some(noticed) = noticed {
                return noticed;
            }
        }
    }

    /// Nothing came after the name, or after half a sentence.
    fn give_up(&mut self) -> Noticed {
        self.invited = None;
        let Some(last) = self.last.as_mut().filter(|last| last.is_held) else {
            return Noticed::Nothing;
        };
        last.is_held = false;
        match attention::order(&last.text) {
            Some(order) => Noticed::Asked(order, last.generation),
            None => Noticed::Nothing,
        }
    }

    /// Starts to look at the first utterance if it is time, or finishes with it.
    fn look_again(&mut self) -> Option<Noticed> {
        let first = self.utterances.front()?;
        if first.ended && (first.is_seen() || first.length() < SHORTEST) {
            return Some(self.finish());
        }
        if first.is_seen() {
            return self.hurry();
        }
        if !first.is_due(self.ears.is_local()) {
            return None;
        }
        let (ears, hint) = (self.ears.clone(), self.hint.clone());
        let samples = first.samples.clone();
        let (upto, call, from_start) = (first.length(), first.call, first.dropped == 0);
        let meanwhile = first.meanwhile;
        let work =
            Box::pin(
                async move { look(&ears, &hint, &samples, call, from_start, meanwhile).await },
            );
        self.look = Some(Looking { upto, work });
        None
    }

    /// Takes in what a look found.
    fn learn(&mut self, look: Look, upto: usize) -> Option<Noticed> {
        let first = self.utterances.front_mut()?;
        first.seen = upto;
        first.is_opening = look.is_opening;
        let Some(said) = look.said else {
            let was_expected = first.call != Call::No;
            first.call = Call::No;
            first.said.clear();
            if !first.ended {
                if upto > NEXT_LOOK {
                    self.company = Some(Instant::now());
                }
                if upto > BEGINNING {
                    first.drop_before(upto.saturating_sub(OVERLAP));
                }
            }
            return was_expected.then_some(Noticed::Nothing);
        };
        if look.named {
            first.call = Call::Named;
        }
        if first.is_talk() {
            first.call = Call::No;
            first.said.clear();
            self.company = Some(Instant::now());
            return Some(Noticed::Nothing);
        }
        let is_belated = first.call == Call::No;
        if !attention::same_words(&first.said, &said) || first.changed == 0 {
            first.said = said;
            first.changed = upto;
        }
        if is_belated || (first.ended && first.is_seen()) {
            return None; // finished next
        }
        if first.is_seen() {
            let hurried = self.hurry();
            return hurried.or_else(|| self.speaking());
        }
        let (named, quiet) = (first.call == Call::Named, upto - first.changed);
        let is_too_long = first.length() - first.dropped >= LONGEST;
        let is_nothing = quiet >= LONGEST / 2;
        let is_complete = match attention::order(&self.utterances.front()?.said) {
            // After kind words there is often more.
            None | Some(Order::Enjoy(_)) => false,
            Some(order) if self.is_ready(&order) => quiet >= COMPLETE_IF_CLEAR,
            Some(_) => quiet >= COMPLETE,
        };
        if (named && is_complete) || is_too_long || is_nothing {
            return Some(self.split());
        }
        self.speaking()
    }

    /// Tells what has been said to Dex so far.
    fn speaking(&self) -> Option<Noticed> {
        let said = &self.utterances.front()?.said;
        let held = self.last.as_ref().filter(|last| last.is_held);
        Some(Noticed::Speaking(held.map_or_else(|| said.clone(), |last| last.with(" ", said))))
    }

    /// Passes a request on in the pause after it, without waiting for its end, if it is so clear
    /// and harmless that no harm is done if more follows.
    fn hurry(&mut self) -> Option<Noticed> {
        let first = self.utterances.front()?;
        let was_called = matches!(first.call, Call::Named | Call::Expected);
        if first.said.is_empty() || !(was_called || first.meanwhile.is_meant(&first.said)) {
            return None;
        }
        let held = self.last.as_ref().filter(|last| last.is_held && first.call != Call::Named);
        let text = held.map_or_else(|| first.said.clone(), |last| last.with(" ", &first.said));
        let order = attention::order(&text)?;
        let is_answer = matches!(order, Order::Enjoy(feeling) if feeling.can_answer());
        if (first.answers && is_answer) || !self.is_ready(&order) {
            return None;
        }
        let first = self.utterances.front_mut()?;
        let generation = first.generation;
        first.done = first.seen;
        first.drop_before(first.seen);
        first.said.clear();
        first.changed = 0;
        if was_called {
            first.call = Call::More;
            self.invited = None;
            self.last = Some(Last { text, generation, at: Instant::now(), is_held: false });
        } else {
            // One word was for Dex. What follows can be for anybody.
            first.call = Call::No;
        }
        Some(Noticed::Asked(order, generation))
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
        self.last = None;
        match order {
            // Twenty seconds without a pause, and nobody said its name: that is a song.
            Some(order) if call == Call::Named => Noticed::Asked(order, first.generation),
            _ => Noticed::Nothing,
        }
    }

    /// Takes the first utterance off the list, and decides what it was.
    fn finish(&mut self) -> Noticed {
        let Some(mut first) = self.utterances.pop_front() else { return Noticed::Nothing };
        if first.is_empty() {
            return Noticed::Nothing;
        }
        if first.is_talk() {
            first.call = Call::No;
        }
        // Whoever says the name again starts over.
        let last = self.last.take().filter(|_| first.call != Call::Named);
        if let Some(last) = last {
            let is_link = attention::continues(&first.said) && first.began < last.at + CONTINUATION;
            if last.is_held {
                if attention::order(&first.said).is_none() {
                    self.last = Some(last);
                    return Noticed::Nothing;
                }
                first.said = last.with(" ", &first.said);
            } else if first.call == Call::More || is_link {
                return self.add(last, first);
            } else {
                // A cough in between changes nothing.
                self.last = Some(last);
            }
        }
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
            (Call::No | Call::More, Some(order)) if first.meanwhile.is_meant(&first.said) => {
                Noticed::Asked(order, first.generation)
            }
            (Call::Named | Call::Expected, Some(order)) => {
                self.invited = None;
                let is_held =
                    matches!(order, Order::Task(_)) && attention::is_unfinished(&first.said);
                let (text, generation) = (first.said, first.generation);
                let at = Instant::now();
                self.last = Some(Last { text: text.clone(), generation, at, is_held });
                self.expect_next(if is_held { Call::Expected } else { Call::More });
                if is_held { Noticed::Speaking(text) } else { Noticed::Asked(order, generation) }
            }
            (Call::Named, None) => {
                self.invited = Some(Instant::now() + INVITATION);
                self.expect_next(Call::Expected);
                Noticed::Speaking(String::new())
            }
            (Call::Expected, None) => Noticed::Nothing,
            (Call::No | Call::More, _) => {
                if first.length() >= SHORTEST {
                    self.company = Some(Instant::now());
                }
                Noticed::Nothing
            }
        }
    }

    /// Expects what follows, which may already have begun.
    fn expect_next(&mut self, call: Call) {
        if let Some(next) = self.utterances.front_mut()
            && next.call == Call::No
        {
            next.call = call;
        }
    }

    /// Decides what somebody said right after a request that was passed on already.
    fn add(&mut self, last: Last, more: Utterance) -> Noticed {
        let (rest, generation) = (more.said, more.generation);
        let order = match attention::order(&rest) {
            Some(order @ Order::Task(_)) => order,
            // "Stop" and "thanks" are never the rest of something else.
            other => {
                self.last = Some(last);
                return other.map_or(Noticed::Nothing, |order| Noticed::Asked(order, generation));
            }
        };
        let scrolls = self.meanwhile.scrolls;
        let is_clear = |text: &str| {
            scroll::read(text, scrolls).is_some() || instant::read(text, &self.apps).is_some()
        };
        // "Open Notes" and "Calendar and Music", or "stop" and "the music".
        let ways = [" ", ", "].map(|link| last.with(link, &rest));
        let whole = ways.into_iter().find(|whole| is_clear(whole)).or_else(|| {
            let was_task = matches!(attention::order(&last.text), Some(Order::Task(_)));
            (was_task && !is_clear(&last.text)).then(|| last.with(" ", &rest))
        });
        let at = Instant::now();
        if let Some(whole) = whole {
            let before = last.text;
            self.last = Some(Last { text: whole.clone(), generation, at, is_held: false });
            return Noticed::Added(Addition { before, rest, whole, generation });
        }
        // What came before was complete. This is another request if it is said in the same breath.
        if more.done > 0 || attention::continues(&rest) || more.meanwhile.is_meant(&rest) {
            self.last = Some(Last { text: rest, generation, at, is_held: false });
            return Noticed::Asked(order, generation);
        }
        self.company = Some(at);
        self.last = Some(last);
        Noticed::Nothing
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

impl Last {
    /// Returns what was said with what followed, as one sentence.
    fn with(&self, link: &str, rest: &str) -> String {
        let text = self.text.trim_end_matches(|c: char| !c.is_alphanumeric() && c != '%');
        format!("{text}{link}{rest}")
    }
}

/// Transcribes `samples`, and returns what was said to Dex and whether by name.
async fn look<H: Hear>(
    ears: &H,
    hint: &Hint,
    samples: &[i16],
    call: Call,
    from_start: bool,
    meanwhile: Meanwhile,
) -> Result<Look, ServiceError> {
    let heard = ears.transcribe(samples, Some(hint)).await?;
    let text = heard.text.as_str();
    let has_just_begun = from_start && samples.len() < FIRST_LOOK + SECOND_LOOK;
    let found = |said: Option<&str>, named| {
        let is_opening = attention::may_become_call(text, has_just_begun);
        Ok(Look { said: said.map(str::to_owned), named, is_opening })
    };
    // A few words need no name, such as "faster" while a page scrolls.
    let needs_no_name = |text: &str| {
        attention::continues(text) || attention::is_kind(text) || meanwhile.is_meant(text)
    };
    let Some(rest) = attention::addressed(text, from_start) else {
        let is_meant = match call {
            Call::No => needs_no_name(text),
            // Before it was over, "Hey Dexter" sounded like a call.
            Call::Named => !attention::has_longer_name(text),
            Call::More | Call::Expected => true,
        };
        return found(is_meant.then_some(text), false);
    };
    // With a hint, silence and music sound like the hint, and what people say to each other begins
    // with the name. Then only a second opinion counts, unless "Hey Dex" is beyond doubt.
    let is_from_hint = attention::is_part_of(rest, &hint.text);
    if heard.is_sure(is_from_hint) || (call == Call::Named && !is_from_hint) {
        return found(Some(rest), true);
    }
    let plain = ears.transcribe(samples, None).await?.text;
    // Once they have said the name, it need not be heard again in what follows.
    let is_certain = call == Call::Named && attention::agrees(rest, &plain);
    if is_certain || attention::confirms(rest, &plain) {
        return found(Some(rest), true);
    }
    match call {
        // Only the name was made up. What was said can still be for Dex.
        Call::No => found(Some(plain.as_str()).filter(|plain| needs_no_name(plain)), false),
        // It said something, but not what the hint suggests.
        Call::More | Call::Expected | Call::Named => {
            found(Some(attention::addressed(&plain, from_start).unwrap_or(&plain)), false)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    /// What the microphone can pick up in these tests. A word takes a third of a second.
    const WORDS: [&str; 26] = [
        "", "hey", "dex", "open", "mail", "stop", "the", "music", "and", "then", "maps", "love",
        "me", "tender", "what", "is", "that", "no", "close", "it", "(music)", "cool", "dexter",
        "faster", "next", "enough",
    ];
    const WORD: usize = SECOND / 3;
    const MUSIC: i16 = 20;

    /// Hears one word for each stretch of equal samples, and is as gullible as the real thing:
    /// with a hint, music sounds like the hint.
    #[derive(Clone, Default)]
    struct FakeEars {
        is_remote: bool,
        is_deaf: bool,
        /// Without a hint, hears this in place of the name.
        mishears: Option<&'static str>,
        /// Says how sure it is, which is not very if it makes something up.
        tells: bool,
        /// With a hint, puts this in front of whatever does not have the name, and is sure of it.
        imagines: &'static str,
        /// How long it takes for a look.
        takes: Duration,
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
            hint: Option<&Hint>,
        ) -> Result<Transcript, ServiceError> {
            self.looks.fetch_add(1, Ordering::Relaxed);
            tokio::time::sleep(self.takes).await;
            let transcript = |text: &str, sure| {
                if self.tells { Transcript::with(text, sure) } else { text.into() }
            };
            if self.is_deaf {
                return Err(ServiceError::Stopped("deaf".into()));
            }
            if samples.len() < self.needs {
                return Ok(transcript("There.", 0.9));
            }
            let parts = samples.chunk_by(|one, other| one == other);
            let heard: Vec<i16> = parts
                .filter(|part| part.len() > WORD / 2 && part[0] != 0)
                .map(|part| part[0])
                .collect();
            if hint.is_some() && !heard.is_empty() && heard.iter().all(|word| *word == MUSIC) {
                return Ok(transcript("Dex, stop.", 0.44));
            }
            let words = heard.iter().map(|word| WORDS[usize::try_from(*word).unwrap()]);
            let said = words.collect::<Vec<_>>().join(" ");
            let is_made_up = hint.is_some() && !said.contains("dex");
            let start = if is_made_up { self.imagines } else { "" };
            let said = match self.mishears.filter(|_| hint.is_none()) {
                Some(name) => said.replace("dex", name),
                None => said,
            };
            Ok(transcript(&format!("{start}{said}"), 0.97))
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

        /// A room with a computer on which these are installed.
        fn with_apps(ears: FakeEars) -> Self {
            let mut room = Self::new(ears);
            room.listener.know(&[], &["Mail", "Maps"].map(str::to_owned).into());
            room
        }

        /// Lets the listener work for so long.
        async fn wait(&mut self, time: Duration) {
            let until = Instant::now() + time;
            while let Ok(noticed) = tokio::time::timeout_at(until, self.listener.next()).await {
                self.noticed.push(match noticed {
                    Noticed::Speaking(text) => format!("... {text}"),
                    Noticed::Asked(Order::Task(task), _) => format!("do {task}"),
                    Noticed::Asked(Order::Stop { .. }, _) => "stop".into(),
                    Noticed::Asked(Order::Enjoy(feeling), _) => format!("enjoy {feeling:?}"),
                    Noticed::Added(Addition { before, rest, whole, .. }) => {
                        format!("{before} + {rest} = {whole}")
                    }
                    Noticed::Nothing => continue,
                    Noticed::Failed(_) => "failed".into(),
                });
            }
        }

        async fn sound(&mut self, value: i16, length: usize) {
            for chunk in vec![value; length].chunks(512) {
                self.listener.hear(chunk);
                let samples = u32::try_from(chunk.len()).unwrap();
                self.wait(Duration::from_secs(1) * samples / MIC_SAMPLE_RATE).await;
            }
        }

        /// Someone says this a while after everything else, with music after it that never pauses
        /// if `goes_on`.
        async fn say(&mut self, attention: Attention, text: &str, goes_on: bool) {
            self.wait(CONTINUATION).await;
            self.listener.begin(Generation::default(), attention);
            self.words(text).await;
            if !goes_on {
                self.fall_silent().await;
            }
        }

        /// Someone says this so long after what was said last.
        async fn go_on(&mut self, after: Duration, text: &str) {
            self.wait(after).await;
            self.listener.begin(Generation::default(), Attention::Name);
            self.words(text).await;
            self.fall_silent().await;
        }

        /// Says it word by word, and hesitates at a dash.
        async fn words(&mut self, text: &str) {
            for word in text.split(' ') {
                if word == "-" {
                    self.sound(0, SHORT_PAUSE).await;
                    self.listener.pause();
                    self.sound(0, SHORT_PAUSE).await;
                    self.listener.resume();
                    continue;
                }
                let value = WORDS.iter().position(|known| *known == word).unwrap();
                self.sound(i16::try_from(value).unwrap(), WORD).await;
                self.sound(0, 200).await;
            }
        }

        async fn fall_silent(&mut self) {
            self.sound(0, SHORT_PAUSE).await;
            self.listener.pause();
            self.sound(0, SPEECH_PAUSE - SHORT_PAUSE).await;
            self.listener.end();
            self.wait(Duration::from_millis(1)).await;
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
    async fn a_word_is_enough_while_something_scrolls() {
        let mut room = Room::new(FakeEars::default());
        room.say(Attention::Name, "faster", false).await;
        assert_eq!(room.orders(), [""; 0], "nothing scrolls");
        room.listener.follow(Some(Motion::Page { speed: 30 }));
        for (words, order) in
            [("faster", "do faster"), ("stop", "stop"), ("hey dex faster", "do faster")]
        {
            room.say(Attention::Name, words, false).await;
            assert_eq!(room.orders(), [order]);
        }
        // Whoever says anything else speaks to somebody else.
        for words in ["stop the music", "next", "open mail", "love me tender"] {
            room.say(Attention::Name, words, false).await;
            assert_eq!(room.orders(), [""; 0], "{words}");
        }
        room.listener.follow(Some(Motion::Feed));
        room.say(Attention::Name, "next", false).await;
        assert_eq!(room.orders(), ["do next"]);
        // Something plays that Dex cannot tell apart from the user.
        room.say(Attention::OnlyName, "next", false).await;
        assert_eq!(room.orders(), [""; 0], "a video can say that as well");
        room.say(Attention::OnlyName, "hey dex next", false).await;
        assert_eq!(room.orders(), ["do next"]);
        room.wait(AFTERTHOUGHT).await;
        room.listener.follow(None);
        room.say(Attention::Name, "stop", false).await;
        assert_eq!(room.orders(), [""; 0], "it is over");
    }

    #[tokio::test(start_paused = true)]
    async fn a_word_without_the_name_lets_nothing_else_in() {
        for (word, order) in [("stop", "stop"), ("faster", "do faster")] {
            let mut room = Room::new(FakeEars::default());
            room.listener.follow(Some(Motion::Page { speed: 30 }));
            // "Stop. Close it", to somebody who has just walked in.
            room.say(Attention::Name, &format!("{word} - close it"), false).await;
            assert_eq!(room.orders(), [order]);
            room.say(Attention::Name, word, false).await;
            room.go_on(Duration::from_millis(400), "what is that").await;
            assert_eq!(room.orders(), [order]);
            // Whoever says the name may go on.
            room.say(Attention::Name, &format!("hey dex {word} - close it"), false).await;
            assert_eq!(room.orders().len(), 2, "{word}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn enough_needs_no_name_while_dex_listens_along() {
        let mut room = Room::new(FakeEars::default());
        room.say(Attention::Name, "enough", false).await;
        assert_eq!(room.orders(), [""; 0], "of what?");
        room.listener.listen_along(true);
        room.say(Attention::Name, "enough", false).await;
        assert_eq!(room.orders(), ["do enough"]);
        // In a call, people say this to each other.
        room.say(Attention::Name, "stop", false).await;
        room.say(Attention::OnlyName, "enough", false).await;
        assert_eq!(room.orders(), [""; 0]);
        room.say(Attention::Name, "hey dex enough", false).await;
        assert_eq!(room.orders(), ["do enough"]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_page_reacts_before_it_is_certain_that_nothing_follows() {
        let mut room = Room::new(FakeEars::default());
        room.listener.follow(Some(Motion::Page { speed: 30 }));
        room.say(Attention::Name, "faster", true).await;
        room.sound(0, SHORT_PAUSE).await;
        room.listener.pause();
        room.wait(Duration::from_millis(5)).await;
        assert_eq!(room.orders(), ["do faster"]);
        room.sound(0, SPEECH_PAUSE - SHORT_PAUSE).await;
        room.listener.end();
        room.wait(CONTINUATION).await;
        assert_eq!(room.orders(), [""; 0], "and only once");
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
        room.wait(Duration::from_millis(1)).await;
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
        room.wait(INVITATION).await;
        assert!(!room.listener.is_engaged(), "it does not wait for ever");
        room.say(Attention::Name, "open maps", false).await;
        assert_eq!(room.orders(), [""; 0]);
    }

    #[tokio::test(start_paused = true)]
    async fn an_afterthought_needs_no_name_but_only_right_away() {
        let mut room = Room::with_apps(FakeEars::default());
        room.say(Attention::Name, "hey dex open mail", false).await;
        room.go_on(CONTINUATION * 3 / 4, "and then open maps").await;
        let both = "open mail + and then open maps = open mail and then open maps";
        assert_eq!(room.orders(), ["do open mail", both]);
        room.go_on(Duration::ZERO, "what is that").await;
        assert_eq!(room.orders(), [""; 0], "all that was asked is done, so this is for others");
        room.say(Attention::Name, "and then open maps", false).await;
        assert_eq!(room.orders(), [""; 0], "that is too late");
    }

    #[tokio::test(start_paused = true)]
    async fn what_is_clear_and_harmless_does_not_wait_for_the_end() {
        let mut room = Room::with_apps(FakeEars::default());
        for (text, order) in [("hey dex open mail", "do open mail"), ("dex stop", "stop")] {
            room.say(Attention::Name, text, true).await;
            room.sound(0, SHORT_PAUSE).await;
            assert_eq!(room.orders(), [""; 0]);
            room.listener.pause();
            room.sound(0, SHORT_PAUSE).await;
            assert_eq!(room.orders(), [order]);
            assert!(!room.listener.is_engaged(), "so that Dex does it now");
            room.sound(0, SPEECH_PAUSE - 2 * SHORT_PAUSE).await;
            room.listener.end();
            room.wait(CONTINUATION).await;
            assert_eq!(room.orders(), [""; 0], "once is enough");
        }
        // Whatever cannot be undone, and whatever a model has to work out, can wait.
        for text in ["hey dex close it", "hey dex what is that"] {
            room.say(Attention::Name, text, true).await;
            room.sound(0, SHORT_PAUSE).await;
            room.listener.pause();
            room.sound(0, SPEECH_PAUSE - SHORT_PAUSE).await;
            assert_eq!(room.orders(), [""; 0], "{text}");
            room.listener.end();
            room.wait(Duration::from_millis(1)).await;
            assert_eq!(room.orders().len(), 1, "{text}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn nothing_is_lost_if_the_first_half_was_clear_already() {
        let mut room = Room::with_apps(FakeEars::default());
        room.say(Attention::Name, "hey dex open mail - and maps", false).await;
        assert_eq!(room.orders(), ["do open mail", "open mail + and maps = open mail and maps"]);
        // Names in a list need no "and" between them.
        room.say(Attention::Name, "hey dex open mail - maps", false).await;
        assert_eq!(room.orders(), ["do open mail", "open mail + maps = open mail, maps"]);
        // That is not about Dex after all.
        room.say(Attention::Name, "dex stop - the music", false).await;
        assert_eq!(room.orders(), ["stop", "stop + the music = stop the music"]);
        // In the same breath it is a request of its own.
        room.say(Attention::Name, "dex stop - close it", false).await;
        assert_eq!(room.orders(), ["stop", "do close it"]);
        room.say(Attention::Name, "hey dex cool - close it", false).await;
        assert_eq!(room.orders(), ["enjoy Praised", "do close it"]);
    }

    #[tokio::test(start_paused = true)]
    async fn whoever_stops_in_the_middle_of_a_sentence_is_waited_for() {
        let mut room = Room::with_apps(FakeEars::default());
        room.say(Attention::Name, "hey dex what is the", false).await;
        assert_eq!(room.orders(), [""; 0]);
        assert!(room.listener.is_engaged(), "it still listens");
        room.go_on(PATIENCE * 3 / 4, "music").await;
        assert_eq!(room.orders(), ["do what is the music"]);
        assert!(!room.listener.is_engaged());

        room.say(Attention::Name, "hey dex what is the", false).await;
        room.go_on(PATIENCE / 2, "(music)").await;
        assert_eq!(room.orders(), [""; 0], "a noise is not the rest");
        room.wait(PATIENCE).await;
        assert_eq!(room.orders(), ["do what is the"], "the model may know what is meant");
        // Whoever says the name again starts over.
        room.say(Attention::Name, "hey dex what is the", false).await;
        room.go_on(Duration::ZERO, "hey dex close it").await;
        room.wait(PATIENCE * 2).await;
        assert_eq!(room.orders(), ["do close it"]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_second_half_that_comes_soon_belongs_to_the_first() {
        let mut room = Room::with_apps(FakeEars::default());
        room.say(Attention::Name, "hey dex what is that", false).await;
        room.go_on(AFTERTHOUGHT / 2, "music").await;
        assert_eq!(room.orders(), ["do what is that", "what is that + music = what is that music"]);
        room.go_on(AFTERTHOUGHT / 2, "stop").await;
        assert_eq!(room.orders(), ["stop"], "that is never the rest of something else");
        room.say(Attention::Name, "hey dex what is that", false).await;
        room.go_on(AFTERTHOUGHT, "music").await;
        assert_eq!(room.orders(), ["do what is that"], "that was too long ago");
        // Now others are talking, and it can be one of them.
        room.say(Attention::Name, "hey dex what is that", false).await;
        room.go_on(AFTERTHOUGHT / 2, "music").await;
        assert_eq!(room.orders(), ["do what is that"]);
    }

    #[tokio::test(start_paused = true)]
    async fn whoever_goes_on_and_on_is_not_speaking_to_dex() {
        let song = ["love me tender"; 8].join(" ");
        let mut room = Room::with_apps(FakeEars::default());
        // The music pauses for a moment, and the command is done then.
        room.say(Attention::Name, &format!("hey dex open mail - {song}"), false).await;
        assert_eq!(room.orders(), ["do open mail"], "nobody asks for the rest of the song");

        let mut room = Room::with_apps(FakeEars::default());
        room.say(Attention::Name, "hey dex what is that", false).await;
        room.wait(AFTERTHOUGHT / 2).await;
        room.listener.begin(Generation::default(), Attention::Name);
        room.words(&["love me tender"; 7].join(" ")).await;
        assert!(!room.listener.is_engaged(), "Dex goes on with its work");
        room.fall_silent().await;
        assert_eq!(room.orders(), ["do what is that"]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_cough_does_not_end_a_request() {
        let mut room = Room::with_apps(FakeEars::default());
        room.say(Attention::Name, "hey dex open mail", false).await;
        room.go_on(AFTERTHOUGHT, "(music)").await;
        room.go_on(Duration::ZERO, "and maps").await;
        assert_eq!(room.orders(), ["do open mail", "open mail + and maps = open mail and maps"]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_server_that_is_sure_is_not_asked_again() {
        let mut room = Room::with_apps(FakeEars { tells: true, ..FakeEars::default() });
        room.say(Attention::Name, "hey dex stop", false).await;
        assert_eq!(room.orders(), ["stop"]);
        let sure = room.listener.ears.looks.swap(0, Ordering::Relaxed);
        room.listener.ears.tells = false;
        room.say(Attention::Name, "hey dex stop", false).await;
        assert_eq!(room.orders(), ["stop"]);
        assert!(room.listener.ears.looks.load(Ordering::Relaxed) > sure);
        // It is not sure of what it makes up, and has to say it twice.
        room.listener.ears.tells = true;
        room.say(Attention::Name, "(music) (music) (music)", false).await;
        assert_eq!(room.orders(), [""; 0]);
    }

    #[tokio::test(start_paused = true)]
    async fn talk_is_no_request_because_the_server_imagines_the_name() {
        for tells in [true, false] {
            let ears = FakeEars { tells, imagines: "Dex, ", ..FakeEars::default() };
            let mut room = Room::with_apps(ears);
            for talk in ["open the mail", "what is that", "close it and then stop"] {
                room.say(Attention::Name, talk, false).await;
                room.wait(COMPANY).await;
                assert_eq!(room.orders(), [""; 0], "{talk}");
            }
            assert!(!room.listener.is_engaged());
            // Whoever does say it is still heard, with a greeting and without one.
            room.say(Attention::Name, "dex stop", false).await;
            room.say(Attention::Name, "hey dex open mail", false).await;
            assert_eq!(room.orders(), ["stop", "do open mail"]);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_name_that_was_heard_need_not_be_heard_again() {
        // The first look finds the name, and in the second one it sounds like something else.
        for name in ["text,", "then"] {
            let ears = FakeEars { mishears: Some(name), ..FakeEars::default() };
            let samples: Vec<i16> = [2, 5].iter().flat_map(|word| vec![*word; WORD]).collect();
            let hint = hint(&COMMON);
            let look = |call| look(&ears, &hint, &samples, call, true, Meanwhile::default());
            let after = look(Call::Named).await.unwrap();
            assert_eq!((after.said.as_deref(), after.named), (Some("stop"), true), "{name}");
            let first = look(Call::No).await.unwrap();
            assert_eq!(first.named, name == "text,", "nobody has said it before");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_word_that_needs_no_name_survives_an_imagined_one() {
        let ears = FakeEars { tells: true, imagines: "Dex, ", ..FakeEars::default() };
        let mut room = Room::with_apps(ears);
        room.listener.follow(Some(Motion::Page { speed: 30 }));
        for (word, order) in [("faster", "do faster"), ("stop", "stop")] {
            room.say(Attention::Name, word, false).await;
            assert_eq!(room.orders(), [order]);
        }
        room.say(Attention::Name, "open the mail", false).await;
        assert_eq!(room.orders(), [""; 0], "that needs one");
    }

    #[tokio::test(start_paused = true)]
    async fn a_look_that_misses_the_last_word_keeps_nobody_waiting() {
        let takes = Duration::from_millis(300);
        let mut room = Room::with_apps(FakeEars { tells: true, takes, ..FakeEars::default() });
        room.say(Attention::Name, "hey dex open mail and then maps", true).await;
        room.sound(0, SHORT_PAUSE).await;
        room.listener.pause();
        let paused = Instant::now();
        while room.orders().is_empty() {
            room.sound(0, 512).await;
        }
        let waited = paused.elapsed();
        assert!(waited < takes + Duration::from_millis(50), "{waited:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn dexter_is_somebody_else() {
        let mut room = Room::new(FakeEars::default());
        room.say(Attention::Name, "hey dexter open mail", false).await;
        assert_eq!(room.orders(), [""; 0]);
        // The first half of it sounds like the name.
        let ears = FakeEars::default();
        let samples = |words: [usize; 2]| {
            let words = words.map(|word| vec![i16::try_from(word).unwrap(); WORD]);
            [words[0].clone(), vec![0; 200], words[1].clone()].concat()
        };
        let half =
            look(&ears, &Hint::default(), &samples([1, 2]), Call::No, true, Meanwhile::default())
                .await
                .unwrap();
        assert!(half.named);
        let whole = look(
            &ears,
            &Hint::default(),
            &samples([1, 22]),
            Call::Named,
            true,
            Meanwhile::default(),
        )
        .await
        .unwrap();
        assert_eq!((whole.said, whole.named), (None, false));
    }

    #[test]
    fn only_a_server_on_this_computer_learns_what_is_installed() {
        let known = |is_remote| {
            let mut listener = Listener::new(FakeEars { is_remote, ..FakeEars::default() });
            let installed = ["Mail", "Secret Project"].map(str::to_owned);
            listener.know(&["Slack".to_owned()], &installed.into());
            listener.hint
        };
        let hint_here = known(false);
        assert_eq!(
            *hint_here.text,
            *"Hey Dex, open Mail, Slack and Secret Project. Dex, mute. Dex, stop."
        );
        assert_eq!(hint_here.names[..3], CALLS);
        assert_eq!(hint_here.names[3..], ["Mail", "Slack", "Secret Project"]);
        assert_eq!(known(true), hint(&COMMON));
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
        room.wait(Duration::from_millis(1)).await;
        assert_eq!(room.orders(), [""; 0]);
        assert!(!room.listener.is_engaged());
    }
}
