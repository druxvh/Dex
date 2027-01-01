//! Whether something was said to Dex, and what it asks for.
//!
//! Everything here works on transcripts, which are untrusted and often a little wrong: speech
//! recognition writes down lyrics, invents words in silence and misspells names.

use std::ops::Range;

use crate::event::Feeling;

/// What Dex is told to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Order {
    /// Drop everything, and then do something else if there is more.
    Stop {
        /// What to do instead.
        then: Option<String>,
    },
    /// Do this, after what was asked before.
    Task(String),
    /// Nothing to do: the user was kind.
    Enjoy(Feeling),
}

/// Words that, right before the name, make it a call wherever they are.
/// A quiet "Hey" becomes "K".
const GREETINGS: [&str; 18] = [
    "hey", "hay", "hi", "hello", "ok", "okay", "yo", "ay", "k", "ehi", "ciao", "hola", "oye", "oi",
    "olá", "salut", "hallo", "hei",
];
/// How speech recognition spells the name.
const NAME: &str = "dex";
/// What it makes of the name before some words: "Dext stop". It is no word, so it is the name as well.
const SLURRED: &str = "dext";
/// What else it makes of the name. Real words, so they only count after a greeting.
const MISHEARD: [&str; 12] = [
    "dax", "decks", "deck", "dix", "dexx", "dexs", "desk", "dicks", "digs", "diggs", "dags", "vex",
];
/// The same without a greeting. They are no words that somebody says for anything else, and only count if
/// they are called out: "Vex, stop".
const CALLED_OUT: [&str; 7] = ["vex", "vax", "bex", "dax", "dix", "diggs", "dags"];
/// The greeting and the name in one.
const JOINED: [&str; 5] = ["heydex", "haydex", "hidex", "heydax", "okdex"];
/// After the bare name, these talk about Dex and not to it.
const ABOUT: [&str; 6] = ["is", "was", "were", "has", "had", "are"];

/// Words that stop Dex if nothing else is said.
const STOPS: [&str; 12] = [
    "stop",
    "cancel",
    "wait",
    "no",
    "halt",
    "quiet",
    "abort",
    "nevermind",
    "never mind",
    "forget it",
    "be quiet",
    "shut up",
];
/// Words that can come with those without changing what they mean.
const FILLERS: [&str; 10] =
    ["please", "now", "it", "that", "everything", "all", "talking", "right", "dex", "ok"];

/// Words that link a sentence to the one before.
const LINKS: [&str; 5] = ["and", "then", "also", "plus", "or"];

/// Words after which something has to follow.
const OPEN_ENDS: [&str; 24] = [
    "and", "or", "but", "plus", "the", "a", "an", "my", "your", "our", "their", "because", "if",
    "than", "with", "into", "called", "named", "saying", "um", "uh", "uhm", "erm", "hmm",
];
/// Commands that nobody leaves at the verb. They are not over after "for" and "to" either, as in
/// "search the web for". A question can be: "what is it for".
const VERBS: [&str; 20] = [
    "open", "launch", "start", "quit", "close", "search", "google", "look", "find", "show",
    "write", "type", "send", "click", "go", "turn", "switch", "set", "add", "move",
];
/// The same for what somebody wants to have said, which comes after "that".
const SAYING: [&str; 8] = ["reply", "write", "tell", "say", "answer", "message", "text", "remind"];

/// What speech recognition makes of silence, and politeness that needs no answer.
const IDLE_TALK: [&str; 2] = ["you", "bye"];

/// Kind words, and other small talk. Whoever says nothing else wants nothing.
const KIND: &[(&[&str], Feeling)] = &[
    (&["thanks", "thank you", "thank u", "thx", "many thanks", "appreciate it"], Feeling::Thanked),
    (
        &[
            "cool",
            "good",
            "nice",
            "great",
            "excellent",
            "fantastic",
            "impressive",
            "bravo",
            "awesome",
            "amazing",
            "perfect",
            "brilliant",
            "wonderful",
            "well done",
            "good job",
            "great job",
            "nice job",
            "good work",
            "great work",
            "nice work",
            "nice one",
            "the best",
        ],
        Feeling::Praised,
    ),
    (
        &["love you", "i love you", "we love you", "love ya", "love it", "i love it", "love this"],
        Feeling::Loved,
    ),
    (
        &[
            "hello",
            "hi",
            "hey",
            "hi there",
            "hey there",
            "hello there",
            "good morning",
            "good afternoon",
            "good evening",
            "whats up",
            "nice to meet",
        ],
        Feeling::Greeted,
    ),
    (
        &["cute", "adorable", "sweet", "lovely", "pretty", "beautiful", "gorgeous", "handsome"],
        Feeling::Flattered,
    ),
    (
        &["good boy", "good girl", "good bot", "good robot", "pat pat", "sorry", "im sorry"],
        Feeling::Petted,
    ),
    (
        &["ha", "haha", "hahaha", "hehe", "lol", "lmao", "funny", "hilarious", "good one"],
        Feeling::Amused,
    ),
    (
        &[
            "yay",
            "hooray",
            "hurray",
            "woohoo",
            "woo hoo",
            "yippee",
            "cheers",
            "congrats",
            "congratulations",
            "high five",
            "we did it",
            "happy birthday",
            "happy new year",
            "merry christmas",
        ],
        Feeling::Cheered,
    ),
    (
        &[
            "bad",
            "bad boy",
            "bad girl",
            "bad bot",
            "stupid",
            "dumb",
            "useless",
            "terrible",
            "suck",
            "hate you",
            "i hate you",
            "shame on",
        ],
        Feeling::Scolded,
    ),
    (
        &[
            "good night",
            "goodnight",
            "bye",
            "bye bye",
            "goodbye",
            "good bye",
            "see you",
            "see ya",
            "see you later",
            "see you tomorrow",
            "sleep well",
            "sweet dreams",
        ],
        Feeling::Dismissed,
    ),
    (&["boo"], Feeling::Spooked),
    (&["dance", "lets dance", "dance for me", "dance with me", "do a dance"], Feeling::Danced),
];
/// Words around those that change nothing.
const WARMTH: [&str; 27] = [
    "oh", "wow", "ok", "okay", "yeah", "yes", "aw", "aww", "that", "thats", "was", "im", "you",
    "youre", "are", "so", "very", "really", "much", "a", "lot", "too", "and", "man", "buddy",
    "please", "dex",
];

/// Returns what follows Dex's name, if `text` calls it. That can be nothing.
///
/// `from_start` tells whether `text` begins where somebody began to speak. Otherwise it was cut
/// out of a longer speech, and its first word is not the first word of a sentence.
#[must_use]
pub fn addressed(text: &str, from_start: bool) -> Option<&str> {
    let words = words(text);
    let is = |index: usize, list: &[&str]| {
        words.get(index).is_some_and(|word| list.contains(&word.text.as_str()))
    };
    let after = |index: usize| {
        let rest = &text[words[index].at.end..];
        rest.trim_start_matches(|character: char| !character.is_alphanumeric()).trim_end()
    };
    words.iter().enumerate().find_map(|(index, word)| {
        let greeted = index > 0 && is(index - 1, &GREETINGS);
        let named = is_spelled(&word.text) || (greeted && is(index, &MISHEARD));
        let begins = if index == 0 { from_start } else { word.begins };
        let called = named && (greeted || (begins && !is(index + 1, &ABOUT)));
        let called_out = begins && word.ends && is(index, &CALLED_OUT);
        (called || called_out || is(index, &JOINED)).then(|| after(index))
    })
}

/// Returns `text` without Dex's name at its beginning.
///
/// For what is meant for Dex anyway, such as everything that is typed. Anywhere else the name is
/// part of what is said.
#[must_use]
pub fn without_name(text: &str) -> &str {
    let words = words(text);
    let is_greeted = words.first().is_some_and(|word| GREETINGS.contains(&word.text.as_str()));
    let end = words.get(usize::from(is_greeted)).map_or(0, |word| word.at.end);
    match addressed(&text[..end], true) {
        Some("") => addressed(text, true).unwrap_or(text),
        _ => text,
    }
}

/// Returns what `text` asks for, or `None` if it asks for nothing.
#[must_use]
pub fn order(text: &str) -> Option<Order> {
    let said = words(text);
    if said.is_empty() || is_idle_talk(&said) {
        return None;
    }
    if is_stop(&said) {
        return Some(Order::Stop { then: None });
    }
    if let Some(feeling) = feeling(&said) {
        return Some(Order::Enjoy(feeling));
    }
    // "Stop, open the other one" is about Dex. "Stop the music" is not.
    let first = said.iter().position(|word| word.ends).map_or(0, |last| last + 1);
    let then = said.get(first).map(|word| text[word.at.start..].trim());
    if first > 0 && is_stop(&said[..first]) {
        return Some(Order::Stop { then: then.map(str::to_owned) });
    }
    Some(Order::Task(text.trim().to_owned()))
}

/// Returns whether `text` is nothing but small talk.
#[must_use]
pub fn is_kind(text: &str) -> bool {
    feeling(&words(text)).is_some()
}

/// Returns what small talk does to Dex, or `None` if anything else is said with it. The last of
/// several counts: "cool, thanks".
fn feeling(words: &[Word]) -> Option<Feeling> {
    let mut rest = words;
    let mut found = None;
    while !rest.is_empty() {
        let kind = (1..=rest.len().min(3)).rev().find_map(|length| {
            let said = joined(&rest[..length]);
            let (_, feeling) = KIND.iter().find(|(own, _)| own.contains(&said.as_str()))?;
            Some((length, *feeling))
        });
        let length = match kind {
            Some((length, feeling)) => {
                found = Some(feeling);
                length
            }
            None if WARMTH.contains(&rest[0].text.as_str()) => 1,
            None => return None,
        };
        rest = &rest[length..];
    }
    found
}

/// Returns whether `text` goes on with the request before it, such as "and then close it".
#[must_use]
pub fn continues(text: &str) -> bool {
    words(text).first().is_some_and(|word| LINKS.contains(&word.text.as_str()))
}

/// Returns whether something has to follow, as after "reply to Anna and". Whoever speaks that way
/// is thinking, and not done.
#[must_use]
pub fn is_unfinished(text: &str) -> bool {
    let text = text.trim_end();
    // This is how speech recognition writes down that somebody trails off.
    if text.ends_with(['\u{2026}', ',', '-']) || text.ends_with("...") {
        return true;
    }
    let words = words(without_name(text));
    let is = |word: &Word, list: &[&str]| list.contains(&word.text.as_str());
    match &words[..] {
        [] => false,
        _ if text.ends_with('?') => false,
        [only] => is(only, &VERBS) || is(only, &SAYING) || is(only, &OPEN_ENDS),
        [first, .., last] if is(last, &["for", "to"]) => is(first, &VERBS) || is(first, &SAYING),
        [first, .., last] if last.text == "that" => is(first, &SAYING),
        [.., last] => is(last, &OPEN_ENDS),
    }
}

/// Returns whether `text` can end in the middle of a call, such as "Hey" or "Hey De".
///
/// `from_start` tells whether it begins where somebody began to speak, and just did so. One word
/// can be half a call then.
#[must_use]
pub fn may_become_call(text: &str, from_start: bool) -> bool {
    let words = words(text);
    let is_greeting = |word: &Word| GREETINGS.contains(&word.text.as_str());
    words.last().is_some_and(is_greeting)
        || (from_start && (words.len() < 2 || is_greeting(&words[0])))
}

/// Returns whether `text` has a longer word in it that begins like the name, such as "Dexter".
/// The first half of that sounds like a call.
#[must_use]
pub fn has_longer_name(text: &str) -> bool {
    let is_longer = |word: &str| word.starts_with(NAME) && !is_spelled(word);
    words(text).iter().any(|word| is_longer(&word.text))
}

fn is_spelled(word: &str) -> bool {
    [NAME, SLURRED].contains(&word)
}

/// Returns whether `word` makes a call of the name after it, as in "Hey Dex".
#[must_use]
pub fn is_greeting(word: &str) -> bool {
    matches!(&words(word)[..], [only] if GREETINGS.contains(&only.text.as_str()))
}

/// Returns whether `word` is Dex's name.
#[must_use]
pub fn is_name(word: &str) -> bool {
    matches!(&words(word)[..], [only] if is_spelled(&only.text))
}

/// Returns whether `text` is about a window or what is open in it, so that its title matters.
#[must_use]
pub fn is_about_window(text: &str) -> bool {
    const WINDOWS: [&str; 6] = ["window", "tab", "title", "document", "file", "page"];
    words(text).iter().any(|word| {
        let word = word.text.as_str();
        WINDOWS.contains(&word) || word.strip_suffix('s').is_some_and(|one| WINDOWS.contains(&one))
    })
}

/// Returns whether a request is likely to be about what is on the screen.
///
/// The model can still ask to see it, so a mistake costs one more step or one picture too many.
#[must_use]
pub fn needs_screen(text: &str) -> bool {
    /// Requests that begin somewhere else, whatever is on the screen.
    const ELSEWHERE: [&str; 9] =
        ["open", "launch", "start", "search", "google", "look up", "go to", "play", "find out"];
    const QUESTIONS: [&str; 14] = [
        "what is", "whats", "what are", "what was", "who", "when", "why", "how many", "how much",
        "how old", "how tall", "how far", "how long", "how full",
    ];
    /// Words that point at something, which can only be there.
    const POINTERS: [&str; 34] = [
        "this", "that", "these", "those", "it", "its", "here", "there", "them", "screen", "window",
        "windows", "tab", "tabs", "button", "link", "selected", "first", "second", "third", "last",
        "next", "previous", "top", "bottom", "left", "right", "above", "below", "current", "other",
        "same", "again", "visible",
    ];
    /// These do in a question.
    const ASKED: [&str; 6] = ["i", "show", "shows", "see", "now", "open"];

    let text = joined(&words(without_name(text)));
    let text = crate::instant::without_courtesy(&text);
    let begins = |list: &[&str]| {
        let mut rest = list.iter().filter_map(|words| text.strip_prefix(words));
        rest.any(|rest| rest.is_empty() || rest.starts_with(' '))
    };
    let has = |list: &[&str]| text.split(' ').any(|word| list.contains(&word));
    let is_question = begins(&QUESTIONS);
    !(begins(&ELSEWHERE) || (is_question && !has(&ASKED))) || has(&POINTERS)
}

/// Returns whether both consist of the same words.
#[must_use]
pub fn same_words(one: &str, other: &str) -> bool {
    joined(&words(one)) == joined(&words(other))
}

/// Returns whether the words of `text` are found in `whole`, one after the other.
#[must_use]
pub fn is_part_of(text: &str, whole: &str) -> bool {
    format!(" {} ", joined(&words(whole))).contains(&format!(" {} ", joined(&words(text))))
}

/// Returns whether two transcripts of the same sound agree that Dex was called.
///
/// `rest` is what follows the name in the first, which was made with a hint. Speech recognition
/// likes to repeat its hint, and puts the name in front of what people say to each other. `plain`
/// was made without one. It may spell the name in any way, but something that sounds like it has to
/// be there, with the request behind it. The request alone proves nothing: talk is always the same as
/// itself.
#[must_use]
pub fn confirms(rest: &str, plain: &str) -> bool {
    /// So few words can all be misheard: "Dex, stop" becomes "Vex, stock".
    const FEW: usize = 2;
    let plain = words(plain);
    let rest = words(rest);
    // "Deck" is a real word, and what is written down for the Hindi "dekh".
    let is_name = |at: usize| {
        let is_greeted = at > 0 && GREETINGS.contains(&plain[at - 1].text.as_str());
        let word = plain[at].text.as_str();
        // "Index the table" has that word in both, so the name before it was made up.
        let is_said = rest.iter().any(|other| other.text == word);
        // "Text, mute" is a name called out. "Text me later" is what somebody says.
        let is_called_out = word == "text" && plain[at].ends;
        let is_heard = is_spelled(word) || sounds_like_name(word) || is_called_out;
        !is_said && (is_heard || (is_greeted && MISHEARD.contains(&word)))
    };
    (0..plain.len()).filter(|at| is_name(*at)).any(|at| {
        let after = &plain[at + 1..];
        let found = rest.iter().filter(|word| after.iter().any(|other| other.text == word.text));
        let is_short = rest.len() <= FEW && (1..=FEW + 1).contains(&after.len());
        found.count() * 2 >= rest.len() || is_short
    })
}

/// Returns whether two transcripts of the same sound agree on what follows Dex's name, once it is
/// certain that somebody has said that. See [`confirms`].
#[must_use]
pub fn agrees(rest: &str, plain: &str) -> bool {
    let plain = words(plain);
    let rest = words(rest);
    let found = rest.iter().filter(|word| plain.iter().any(|other| other.text == word.text));
    !plain.is_empty() && found.count() * 2 >= rest.len()
}

/// Returns whether `word` can be what speech recognition makes of Dex's name if it does not know it.
///
/// It wrote "Dax", "Dix", "Dicks", "Diggs", "Vex", "Bex", "Jicks", "Kdex", "Hedax", "pay tax",
/// "attacks" and "index". What those have in common is how they end.
fn sounds_like_name(word: &str) -> bool {
    const ENDS: [&str; 6] = ["x", "xx", "cks", "ks", "ggs", "gs"];
    let has_sound = |rest: &str| {
        let mut before = rest.chars().rev();
        before.next().is_some_and(|vowel| "aei".contains(vowel))
            && before.next().is_some_and(|start| "dtbvj".contains(start))
    };
    ENDS.iter().filter_map(|end| word.strip_suffix(end)).any(has_sound)
}

#[derive(Debug)]
pub(crate) struct Word {
    /// In lower case, without apostrophes.
    pub(crate) text: String,
    at: Range<usize>,
    /// It is the first of a sentence.
    begins: bool,
    /// Something separates it from the next one.
    pub(crate) ends: bool,
}

/// Splits `text` into words, without descriptions of sounds such as `[Music]` or `(laughs)`.
pub(crate) fn words(text: &str) -> Vec<Word> {
    let mut words: Vec<Word> = Vec::new();
    let mut closing = None;
    let mut begins = true;
    let mut inside = false;
    for (at, character) in text.char_indices() {
        if let Some(end) = closing {
            if character == end {
                closing = None;
            }
            continue;
        }
        let end = at + character.len_utf8();
        if character.is_alphanumeric() {
            if !inside {
                words.push(Word { text: String::new(), at: at..end, begins, ends: false });
                (inside, begins) = (true, false);
            }
            if let Some(word) = words.last_mut() {
                word.text.extend(character.to_lowercase());
                word.at.end = end;
            }
            continue;
        }
        if inside && matches!(character, '\'' | '\u{2019}') {
            continue; // "don't" is one word
        }
        inside = false;
        closing = match character {
            '[' => Some(']'),
            '(' => Some(')'),
            '*' | '\u{266a}' => Some(character),
            _ => None,
        };
        begins |= matches!(character, '.' | '!' | '?' | '\u{2026}' | '\n');
        if let Some(word) = words.last_mut() {
            word.ends |= !character.is_whitespace() && character != '-';
        }
    }
    words
}

pub(crate) fn joined(words: &[Word]) -> String {
    words.iter().map(|word| word.text.as_str()).collect::<Vec<_>>().join(" ")
}

fn is_idle_talk(words: &[Word]) -> bool {
    IDLE_TALK.contains(&joined(words).as_str())
}

fn is_stop(words: &[Word]) -> bool {
    let is_filler = |word: &Word| FILLERS.contains(&word.text.as_str());
    let is = |words: &[Word]| STOPS.contains(&joined(words).as_str());
    let mut rest = words;
    while let [first, others @ ..] = rest
        && is_filler(first)
    {
        rest = others;
    }
    let mut stops = false;
    while !rest.is_empty() {
        let length = match rest {
            [_, _, ..] if is(&rest[..2]) => 2,
            [_, ..] if is(&rest[..1]) => 1,
            // Only what comes after a stop can be filler.
            [first, ..] if stops && is_filler(first) => 1,
            _ => return false,
        };
        stops = true;
        rest = &rest[length..];
    }
    stops
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn some_requests_are_about_a_window() {
        assert!(is_about_window("What's the title of this?") && is_about_window("Close all tabs"));
        assert!(!is_about_window("Reply to Anna") && !is_about_window(""));
    }

    #[test]
    fn knows_what_can_only_be_done_with_the_screen() {
        for text in [
            "Click on Save",
            "Open the second link",
            "Hey Dex, what's this?",
            "What does the Calculator show now?",
            "What is open right now?",
            "Reply to Anna",
            "How do I export a PDF?",
            "Where is the menu?",
            "Play the next song",
            "Write into it: Dex was here",
            "",
        ] {
            assert!(needs_screen(text), "{text}");
        }
        for text in [
            "Open Wikipedia's page about Mount Everest",
            "Can you please open System Settings and show the Displays page?",
            "Dex, search Amazon for a red lamp",
            "What is the capital of France?",
            "What's the capital of France?",
            "How full is my disk?",
        ] {
            assert!(!needs_screen(text), "{text}");
        }
    }

    #[test]
    fn only_a_name_at_the_beginning_is_left_out_of_a_text() {
        for (text, rest) in [
            ("Hey Dex, open Notes", "open Notes"),
            ("dex stop", "stop"),
            ("Dex", ""),
            ("Open Notes. Dex rocks, write that down", "Open Notes. Dex rocks, write that down"),
            ("Write that it begins with Hey Dex team", "Write that it begins with Hey Dex team"),
            ("Dex is what I want to look up", "Dex is what I want to look up"),
            ("Hey, what is this?", "Hey, what is this?"),
            ("", ""),
        ] {
            assert_eq!(without_name(text), rest);
        }
    }

    #[test]
    fn the_name_wakes_dex_wherever_it_is_a_call() {
        for (text, rest) in [
            (
                "Hey Dex, open my browser and play some music.",
                "open my browser and play some music.",
            ),
            ("Dex, stop.", "stop."),
            ("Hey Dex.", ""),
            ("Heydex, Open YouTube", "Open YouTube"),
            ("Hey Dax! Close this window.", "Close this window."),
            ("K-Digs, stop.", "stop."),
            ("Dext stop.", "stop."),
            ("Ehi dex, apri il calendario.", "apri il calendario."),
            ("Vax, wait.", "wait."),
            ("Hey Dex मौसम दिखाओ.", "मौसम दिखाओ."),
            ("Okay, so Hey Dex, search for the weather", "search for the weather"),
            ("I think so too. Dex, what is on my screen?", "what is on my screen?"),
            ("[Music] Dex, scroll down please.", "scroll down please."),
            ("Dex can you open Mail", "can you open Mail"),
        ] {
            assert_eq!(addressed(text, true), Some(rest), "{text}");
        }
    }

    #[test]
    fn talk_and_lyrics_do_not_wake_dex() {
        for text in [
            "Hey Dexter, are you coming tonight?",
            "I was reading the index of the book and the Dex were",
            "Stop in the name of love, before you break my heart.",
            "Hey Jude, don't make it bad.",
            "All hands on deck.",
            "Dex is a nice name.",
            "The decks are full.",
            "Vex and Dax are in the game.",
            "He works with Diggs, I think.",
            "[Dex]",
            "",
        ] {
            assert_eq!(addressed(text, true), None, "{text}");
        }
        // The rest of "in-dex", or of any sentence.
        assert_eq!(addressed("Dex of the book", false), None);
        assert_eq!(addressed("and so on. Dex, stop", false), Some("stop"));
    }

    #[test]
    fn a_stop_is_told_from_a_task_about_stopping() {
        let stop = |then: Option<&str>| Some(Order::Stop { then: then.map(str::to_owned) });
        for text in
            ["stop.", "Stop it now!", "no no no", "cancel that, please", "Never mind.", "ok stop"]
        {
            assert_eq!(order(text), stop(None), "{text}");
        }
        assert_eq!(order("Stop, open Mail instead."), stop(Some("open Mail instead.")));
        assert_eq!(order("No. The other one"), stop(Some("The other one")));
        for text in ["Stop the music.", "cancel my meeting", "no one", "wait for the page to load"]
        {
            assert_eq!(order(text), Some(Order::Task(text.into())), "{text}");
        }
    }

    #[test]
    fn kind_words_are_enjoyed_and_not_worked_on() {
        for (text, feeling) in [
            ("Thank you.", Feeling::Thanked),
            ("Thanks so much, Dex!", Feeling::Thanked),
            ("Cool, thanks", Feeling::Thanked),
            ("Cool.", Feeling::Praised),
            ("That was great", Feeling::Praised),
            ("You're the best", Feeling::Praised),
            ("love you", Feeling::Loved),
            ("Aw, I love you so much!", Feeling::Loved),
            ("Hello!", Feeling::Greeted),
            ("Good morning, Dex.", Feeling::Greeted),
            ("You're so cute", Feeling::Flattered),
            ("Good boy.", Feeling::Petted),
            ("I'm so sorry", Feeling::Petted),
            ("Ha ha ha!", Feeling::Amused),
            ("That was funny", Feeling::Amused),
            ("Yay, we did it!", Feeling::Cheered),
            ("Bad Dex!", Feeling::Scolded),
            ("Shame on you.", Feeling::Scolded),
            ("Good night.", Feeling::Dismissed),
            ("Bye, Dex.", Feeling::Dismissed),
            ("See you later!", Feeling::Dismissed),
            ("Boo!", Feeling::Spooked),
            ("Dance, please", Feeling::Danced),
            // The landing page says these to it.
            ("Thanks", Feeling::Thanked),
            ("Cool", Feeling::Praised),
            ("You\u{2019}re cute", Feeling::Flattered),
            ("Haha", Feeling::Amused),
            ("Yay!", Feeling::Cheered),
            ("Good boy", Feeling::Petted),
            ("Let\u{2019}s dance", Feeling::Danced),
            ("Bad Dex", Feeling::Scolded),
            ("Good night", Feeling::Dismissed),
        ] {
            assert_eq!(order(text), Some(Order::Enjoy(feeling)), "{text}");
        }
        for text in [
            "thank Anna for the flowers",
            "cool it down",
            "is that cool",
            "thanks, now open Safari",
            "play Love You",
            "no thanks to Bob",
            "write thank you",
            "write hello",
            "good night mode",
            "play dance music",
            "is this a good one or a bad one",
            "find a pretty picture",
        ] {
            assert!(matches!(order(text), Some(Order::Task(_))), "{text}");
        }
        assert_eq!(order("really"), Some(Order::Task("really".into())), "no kind word at all");
    }

    #[test]
    fn silence_asks_for_nothing() {
        for text in ["", " ", "[BLANK_AUDIO]", "(upbeat music)", "*sighs*", "Bye.", "you"] {
            assert_eq!(order(text), None, "{text}");
        }
        assert!(matches!(order("yes"), Some(Order::Task(_))), "it can answer a question");
    }

    #[test]
    fn whoever_is_still_thinking_is_not_done() {
        for text in [
            "reply to Anna and",
            "Hey Dex, open the",
            "write that I am late because",
            "reply to Anna that...",
            "open Notes,",
            "Open.",
            "search for",
            "Search YouTube for.",
            "Go to",
            "tell Anna that",
            "um",
        ] {
            assert!(is_unfinished(text), "{text}");
        }
        for text in [
            "open Notes",
            "turn it on",
            "zoom in",
            "who is it for",
            "What is this for?",
            "close that",
            "what is that",
            "stop",
            "play",
            "yes",
            "scroll up",
            "reply to Anna that I am late.",
            "",
        ] {
            assert!(!is_unfinished(text), "{text}");
        }
    }

    #[test]
    fn half_a_call_is_told_from_talk() {
        for text in ["", "Hey.", "Hey De", "Hey there", "Tax"] {
            assert!(may_become_call(text, true), "{text}");
        }
        assert!(!may_become_call("I was", true) && !may_become_call("(music)", false));
        assert!(may_become_call("Love me tender. Hey", false));
        assert!(has_longer_name("Hey Dexter, are you coming?") && !has_longer_name("Hey Dex."));
        assert!(!has_longer_name("the index"), "it only ends like the name");
        assert!(is_name(" Dex,") && !is_name("Dexter") && !is_name("Hey Dex"));
    }

    #[test]
    fn a_name_that_only_the_hint_put_there_does_not_count() {
        assert!(!confirms("stop.", "(upbeat music)"));
        assert!(!confirms("stop.", "[Music]"));
        assert!(!confirms("are you there?", "Oh, what a beauty."));
        assert!(confirms("stop.", "Dicks. Stop."));
        assert!(confirms("", "Hey Dax!"));
        // What was made of real calls without the hint.
        for (rest, plain) in [
            ("what is on my screen?", "Hey dicks, what is on my screen?"),
            ("what is on my screen?", "Paydex, what is on my screen?"),
            ("open Notes.", "HEDAX, open notes."),
            ("open Notes.", "Kdex, open nodes."),
            ("so just make it louder.", "pay tax, so just make it louder."),
            ("mute.", "attacks, mute."),
            ("stop.", "Vex, stock."),
            ("stop.", "Diggs, stop."),
            ("open Notes.", "Hey deck, open notes."),
            ("scroll down.", "Payback's, scroll down."),
            ("mute.", "text, mute"),
            ("stop.", "K-digs, stop."),
        ] {
            assert!(confirms(rest, plain), "{plain}");
        }
    }

    #[test]
    fn after_the_name_only_the_request_has_to_be_the_same() {
        assert!(agrees("mute.", "text, mute") && agrees("stop.", "Then stop."));
        assert!(!agrees("stop.", "") && !agrees("stop.", "[Music]") && !agrees("stop.", "Back."));
    }

    #[test]
    fn talk_does_not_confirm_a_name_that_nobody_said() {
        // Most of these happened. The first transcript began with "Dex," each time.
        for (rest, plain) in [
            ("it is hot in here.", "It is hot in here."),
            ("a man, a pizza, a concert and dish.", "a man, a pizza, a concert and dish."),
            ("to be bigger on the first page.", "to be bigger on the first page."),
            ("come at 5 and then we go home.", "She will come at 5 and then we go home."),
            (
                "mute. Dex, stop. So, just make it into the server, and then",
                "So, just make it into the server, and then",
            ),
            ("mute.", "[BLANK_AUDIO]"),
            ("mute.", "on the first page."),
            ("open.", "of the meeting."),
            ("index the table first.", "Index the table first."),
            ("the tags are all wrong.", "The tags are all wrong."),
            ("text Anna that I'm late.", "Text Anna that I'm late."),
            ("me when you get home.", "Text me when you get home."),
            // "Main dekh leta hoon."
            ("mute.", "The main deck letter."),
        ] {
            assert!(!confirms(rest, plain), "{plain}");
        }
        for word in ["books", "six", "fix", "weeks", "clicks", "thanks", "next", "box", "dexter"] {
            assert!(!sounds_like_name(word), "{word}");
        }
    }

    #[test]
    fn transcripts_are_compared_by_their_words() {
        assert!(same_words("Open Mail.", "open mail") && !same_words("Open Mail", "Open Maps"));
        assert!(continues("And then close it.") && !continues("Andy closes it."));
        assert!(is_part_of("Stop!", "Hey Dex, open Safari. Dex, stop."));
        assert!(!is_part_of("open Safari and Mail", "Hey Dex, open Safari. Dex, stop."));
        assert!(!is_part_of("top", "Hey Dex, open Safari. Dex, stop."));
    }

    proptest! {
        #[test]
        fn any_text_can_be_read(text in "\\PC{0,40}", start: bool) {
            let _ = addressed(&text, start);
            // Whatever follows a stop is shorter, so reading it again comes to an end.
            if let Some(Order::Stop { then: Some(then) }) = order(&text) {
                prop_assert!(then.len() < text.len());
            }
        }
    }
}
