//! Requests to listen to what the Mac plays: "listen to this video and sum it up".
//!
//! Dex never does that by itself. A video that plays while somebody speaks is only in the way.

use crate::attention::{joined, without_name, words};
use crate::instant::without_courtesy;

/// How long to listen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Span {
    /// For a moment, because the question is about what plays right now.
    Moment,
    /// Until it is over or the user has heard enough.
    Whole,
    /// The same for people who talk to each other. When they are silent, that does not mean much.
    Live,
}

/// What can be heard and has an end.
const THINGS: [&str; 26] = [
    "video",
    "videos",
    "clip",
    "reel",
    "audio",
    "sound",
    "song",
    "music",
    "podcast",
    "episode",
    "movie",
    "film",
    "show",
    "talk",
    "lecture",
    "lesson",
    "class",
    "speech",
    "interview",
    "webinar",
    "stream",
    "meeting",
    "call",
    "conversation",
    "recording",
    "radio",
];
/// Those that can as well be something to read, so that "summarise" alone does not say it.
const READ: [&str; 7] = ["show", "talk", "class", "speech", "interview", "conversation", "sound"];
/// Those that happen right now.
const LIVE: [&str; 6] = ["meeting", "call", "conversation", "webinar", "class", "lecture"];
/// Words that point at what plays.
const POINTERS: [&str; 4] = ["this", "that", "it", "these"];
/// What asks for what was said.
const SUMMARIES: [&str; 14] = [
    "summarise",
    "summarize",
    "summary of",
    "a summary of",
    "give me a summary of",
    "recap",
    "transcribe",
    "sum up",
    "take notes of",
    "take notes on",
    "take notes for",
    "take notes in",
    "take notes during",
    "take notes from",
];
/// What people are in the middle of saying.
const SAYING: [&str; 7] = [
    "what is being said",
    "whats being said",
    "what they say",
    "what they are saying",
    "what theyre saying",
    "what he is saying",
    "what she is saying",
];
/// Longer requests are about more than that.
const MAX_WORDS: usize = 24;

/// Returns how long Dex is to listen for the request `text`, or `None` if it is about something
/// else.
///
/// "Listen to some music" and "play this song" want to hear it themselves. "Listen, what's the
/// weather like?" only wants to be heard.
#[must_use]
pub fn wanted(text: &str) -> Option<Span> {
    let said = joined(&words(without_name(text)));
    let said = without_courtesy(&said);
    let all: Vec<&str> = said.split(' ').collect();
    let has = |list: &[&str]| all.iter().any(|word| list.contains(word));
    // Somebody else is to hear it, something else is to be done with it, or it is over already.
    if said.is_empty()
        || all.len() > MAX_WORDS
        || has(&["play", "open", "send", "stop", "pause", "find", "search", "skip"])
        || has(&["last", "previous", "yesterday", "yesterdays"])
    {
        return None;
    }
    if is_about_this_moment(said) {
        return Some(Span::Moment);
    }

    let whole = if has(&LIVE) { Span::Live } else { Span::Whole };
    let after = |start: &str| rest_after(said, start);
    // "Start listening to this", "keep listening to what they say".
    let listens = ["listen", "start listening", "keep listening", "listen in", "listen along"];
    if let Some(rest) = listens.into_iter().filter_map(after).min_by_key(|rest| rest.len()) {
        let rest: Vec<&str> = rest.split_whitespace().collect();
        let is_clear = match rest[..] {
            // "Listen and take notes", "listen to what they say".
            [] | ["and", ..] | ["to" | "on", "what" | "whats", ..] => true,
            ["to" | "on", ref thing @ ..] => is_heard(thing, &THINGS),
            _ => false,
        };
        return is_clear.then_some(whole);
    }
    let rest = SUMMARIES.into_iter().filter_map(after).min_by_key(|rest| rest.len())?;
    if SAYING.iter().any(|saying| rest.starts_with(saying)) {
        return Some(whole);
    }
    let rest: Vec<&str> = rest.split_whitespace().collect();
    let things: Vec<&str> = THINGS.into_iter().filter(|thing| !READ.contains(thing)).collect();
    // "Summarise the history of film" is a question, and "it" can be anything.
    let points = matches!(rest[..], ["this" | "that" | "these" | "my", ref next @ ..]
        if next.iter().take(3).any(|word| things.contains(word)));
    (points && is_heard(&rest, &things)).then_some(whole)
}

/// Returns whether words name something to hear, and nothing else: "this video", "the podcast and
/// tell me what it is about", but not "this email about the meeting".
fn is_heard(words: &[&str], things: &[&str]) -> bool {
    /// What can come after it without making it something else, like "this video script".
    const NEXT: [&str; 17] = [
        "and",
        "for",
        "in",
        "with",
        "until",
        "while",
        "when",
        "then",
        "so",
        "please",
        "now",
        "briefly",
        "quickly",
        "closely",
        "carefully",
        "too",
        "again",
    ];
    let Some((first, rest)) = words.split_first() else { return false };
    let points = POINTERS.contains(first);
    if !points && !["the", "my", "our"].contains(first) {
        return false;
    }
    let ends = |word: Option<&&str>| word.is_none_or(|word| NEXT.contains(word));
    // "Listen to this and take notes".
    if points && ends(rest.first()) {
        return true;
    }
    // "This great new podcast", "this video call".
    let Some(at) = rest.iter().take(3).position(|word| things.contains(word)) else {
        return false;
    };
    let begun = &rest[at..];
    ends(begun.iter().find(|word| !THINGS.contains(word)))
}

/// Returns whether a question is about what plays right now.
fn is_about_this_moment(said: &str) -> bool {
    const QUESTIONS: [&str; 20] = [
        "what are they saying",
        "what is he saying",
        "whats he saying",
        "what is she saying",
        "whats she saying",
        "what are they talking about",
        "what is he talking about",
        "whats he talking about",
        "what is she talking about",
        "whats she talking about",
        "what language are they speaking",
        "what song is this",
        "what song is that",
        "whats this song",
        "what is this song",
        "which song is this",
        "name this song",
        "name that song",
        "who sings this",
        "who is singing",
    ];
    let mut rests = QUESTIONS.into_iter().filter_map(|question| rest_after(said, question));
    rests.any(|rest| {
        let mut rest = rest.split_whitespace();
        rest.all(|word| {
            ["right", "now", "here", "there", "in", "this", "the", "called", "song", "currently"]
                .contains(&word)
                || THINGS.contains(&word)
        })
    })
}

/// Returns what comes after `start`, which has to end with a word.
fn rest_after<'a>(said: &'a str, start: &str) -> Option<&'a str> {
    said.strip_prefix(start).filter(|rest| rest.is_empty() || rest.starts_with(' ')).map(str::trim)
}

/// Returns whether the user wants Dex to listen in so many words, and not only to know what is in a
/// video.
#[must_use]
pub fn says_listen(text: &str) -> bool {
    words(text).iter().any(|word| word.text == "listen" || word.text == "listening")
}

/// Returns whether `text` ends the listening in so many words. While Dex listens, that needs no name.
#[must_use]
pub fn says_enough(text: &str) -> bool {
    is_one_of(
        text,
        &[
            "enough",
            "thats enough",
            "that is enough",
            "that will do",
            "thatll do",
            "stop thats enough",
            "stop listening",
            "stop listening to it",
            "stop listening to this",
            "stop listening to that",
            "stop recording",
            "you can stop listening",
        ],
    )
}

/// Returns whether `text` means that Dex has listened for long enough. Some of it means something
/// else if Dex does not listen, such as "sum it up".
#[must_use]
pub fn is_enough(text: &str) -> bool {
    says_enough(text)
        || is_one_of(
            text,
            &[
                "you can stop",
                "summarise",
                "summarize",
                "summarise it",
                "summarize it",
                "summarise that",
                "summarize that",
                "sum it up",
                "sum up",
                "give me the summary",
                "give me a summary",
                "tell me the summary",
                "whats the summary",
                "what is the summary",
                "its over",
                "it is over",
                "its done",
                "im done",
            ],
        )
}

/// Returns whether `text` asks what Dex has heard until now, while it goes on listening.
#[must_use]
pub fn asks_so_far(text: &str) -> bool {
    let said = joined(&words(without_name(text)));
    let said = without_courtesy(&said);
    is_about_this_moment(said)
        || (said.split(' ').count() <= MAX_WORDS && said.ends_with("so far"))
        || is_one_of(
            text,
            &[
                "what did i miss",
                "what have i missed",
                "what did they say",
                "what did he say",
                "what did she say",
                "what did they just say",
                "what did he just say",
                "what did she just say",
                "what are they on about",
            ],
        )
}

fn is_one_of(text: &str, all: &[&str]) -> bool {
    let said = joined(&words(without_name(text)));
    all.contains(&without_courtesy(&said))
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn knows_who_wants_dex_to_listen_and_for_how_long() {
        for text in [
            "Listen to this and summarise it",
            "Hey Dex, listen to this video and tell me what it is about",
            "listen to the podcast and give me the key points",
            "Can you please listen to what they're saying?",
            "listen and take notes",
            "Listen.",
            "Summarise this video",
            "summarize that podcast for me",
            "sum up what is being said",
            "listen to it",
            "listen to this great new podcast and take notes",
            "keep listening to what they say",
            "transcribe this video, please",
        ] {
            assert_eq!(wanted(text), Some(Span::Whole), "{text}");
        }
        for text in [
            "Start listening to my meeting",
            "listen in on this call and take notes",
            "Transcribe this call, please",
            "take notes of this lecture",
            "listen to this conversation",
            "summarise this video call",
            "take notes during this meeting",
        ] {
            assert_eq!(wanted(text), Some(Span::Live), "{text}");
        }
        for text in [
            "What song is this?",
            "Dex, what's he saying?",
            "what are they talking about right now",
            "Who sings this?",
        ] {
            assert_eq!(wanted(text), Some(Span::Moment), "{text}");
        }
        for text in [
            "",
            "Dex",
            "listen to some music",
            "listen to Taylor Swift",
            "I want to listen to a podcast",
            "listen to me",
            "Listen up",
            "play this song",
            "play this video and listen to it",
            "stop listening",
            "summarise this page",
            "summarise the history of film",
            "Open my music",
            "what's on my screen",
            "transcribe the letter into Notes",
            "turn this song up",
            "pause this video",
            "Listen, what's the capital of France?",
            "Hey Dex, listen, my wifi is broken, how do I fix it",
            "Listen, the text here is too small",
            "Listen, this is important, remind me to call Anna",
            "listen to the rain",
            "summarise this email about the meeting",
            "summarise this article about the film",
            "summarise this conversation",
            "summarise this meeting invite",
            "summarise this video script for me",
            "summarise my last meeting",
            "Summarise this in one sentence",
            "summarise that for me and send it",
            "what are they talking about in this email",
            "summarise it",
        ] {
            assert_eq!(wanted(text), None, "{text}");
        }
    }

    #[test]
    fn knows_when_it_is_enough() {
        for text in ["That's enough", "Hey Dex, enough", "okay, stop listening"] {
            assert!(says_enough(text) && is_enough(text), "{text}");
        }
        for text in [
            "Sum it up now, please",
            "Dex, summarise it now",
            "you can stop now",
            "what's the summary?",
        ] {
            assert!(!says_enough(text) && is_enough(text), "{text}");
        }
        for text in ["", "stop", "that's enough salt", "stop listening to music", "summarise this"]
        {
            assert!(!is_enough(text), "{text}");
        }
    }

    #[test]
    fn knows_who_asks_in_between() {
        for text in [
            "What did I miss?",
            "Hey Dex, what are they talking about right now?",
            "what have they said so far",
            "summary so far, please",
        ] {
            assert!(asks_so_far(text), "{text}");
        }
        for text in ["", "that's enough", "what did they say about me in the email", "so"] {
            assert!(!asks_so_far(text), "{text}");
        }
    }

    proptest! {
        #[test]
        fn any_request_can_be_read(text in "\\PC{0,60}") {
            let _ = (wanted(&text), is_enough(&text), asks_so_far(&text));
        }
    }
}
