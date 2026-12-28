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
/// Those that happen right now.
const LIVE: [&str; 6] = ["meeting", "call", "conversation", "webinar", "class", "lecture"];
/// Words that point at what plays.
const POINTERS: [&str; 8] = ["this", "that", "it", "the", "my", "these", "what", "whats"];
/// Verbs that ask for what was said, as they begin.
const SUMMARIES: [&str; 6] =
    ["summar", "recap", "transcribe", "sum up", "sum it up", "take notes of"];
/// Longer requests are about more than that.
const MAX_WORDS: usize = 24;

/// Returns how long Dex is to listen for the request `text`, or `None` if it is about something
/// else.
///
/// "Listen to some music" and "play this song" want to hear it themselves.
#[must_use]
pub fn wanted(text: &str) -> Option<Span> {
    let said = joined(&words(without_name(text)));
    let said = without_courtesy(&said);
    let all: Vec<&str> = said.split(' ').collect();
    if said.is_empty() || all.len() > MAX_WORDS {
        return None;
    }
    let has = |list: &[&str]| all.iter().any(|word| list.contains(word));
    let begins = |start: &str| {
        said.strip_prefix(start).filter(|rest| rest.is_empty() || rest.starts_with(' '))
    };
    // Somebody else is to hear it, or something else is to be done with it.
    if has(&["play", "open", "send", "stop", "pause", "find", "search", "skip"]) {
        return None;
    }

    let now = [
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
    if now.into_iter().any(|question| begins(question).is_some()) {
        return Some(Span::Moment);
    }

    let whole = if has(&LIVE) { Span::Live } else { Span::Whole };
    // "Start listening to this", "keep listening to what they say".
    let listens = ["listen", "start listening", "keep listening", "listen in", "listen along"];
    let rest = listens.into_iter().filter_map(begins).min_by_key(|rest| rest.len());
    if let Some(rest) = rest.map(str::trim) {
        let rest = rest.strip_prefix("to ").or_else(|| rest.strip_prefix("on ")).unwrap_or(rest);
        let first = rest.split(' ').next().unwrap_or_default();
        let is_for_dex = !["me", "up", "closely", "carefully"].contains(&first);
        // "Listen and take notes", "listen to the podcast", "listen to what they say".
        let is_clear = rest.is_empty() || first == "and" || POINTERS.contains(&first);
        return (is_for_dex && is_clear).then_some(whole);
    }

    let is_summary = SUMMARIES
        .iter()
        .any(|start| said.starts_with(start) && (start.contains(' ') || all[0].starts_with(start)));
    let is_about_sound = has(&THINGS) || said.contains("being said") || said.contains("they say");
    // "Summarise the history of film" is a question.
    let points = has(&["this", "that", "these", "my"]) || said.contains("being said");
    (is_summary && is_about_sound && points).then_some(whole)
}

/// Returns whether the user wants Dex to listen in so many words, and not only to know what is in a
/// video.
#[must_use]
pub fn says_listen(text: &str) -> bool {
    words(text).iter().any(|word| word.text == "listen" || word.text == "listening")
}

/// Returns whether `text` means that Dex has listened for long enough.
#[must_use]
pub fn is_enough(text: &str) -> bool {
    let said = joined(&words(without_name(text)));
    let said = without_courtesy(&said);
    let ends = [
        "enough",
        "thats enough",
        "that is enough",
        "that will do",
        "thatll do",
        "stop thats enough",
        "stop listening",
        "stop listening to it",
        "stop listening to this",
        "stop recording",
        "you can stop listening",
        "you can stop now",
        "summarise it now",
        "summarize it now",
        "summarise now",
        "summarize now",
        "sum it up",
        "sum it up now",
        "give me the summary",
        "tell me the summary",
        "whats the summary",
        "its over",
        "it is over",
        "its done",
        "im done",
    ];
    ends.contains(&said)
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
        ] {
            assert_eq!(wanted(text), Some(Span::Whole), "{text}");
        }
        for text in [
            "Start listening to my meeting",
            "listen in on this call and take notes",
            "Transcribe this call, please",
            "take notes of this lecture",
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
        ] {
            assert_eq!(wanted(text), None, "{text}");
        }
    }

    #[test]
    fn knows_when_it_is_enough() {
        for text in
            ["That's enough", "Hey Dex, enough", "okay, stop listening", "Sum it up now, please"]
        {
            assert!(is_enough(text), "{text}");
        }
        for text in ["", "stop", "that's enough salt", "stop listening to music", "summarise this"]
        {
            assert!(!is_enough(text), "{text}");
        }
    }

    proptest! {
        #[test]
        fn any_request_can_be_read(text in "\\PC{0,60}") {
            let _ = (wanted(&text), is_enough(&text));
        }
    }
}
