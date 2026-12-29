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
const THINGS: [&str; 41] = [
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
    "livestream",
    "broadcast",
    "meeting",
    "call",
    "conversation",
    "discussion",
    "debate",
    "presentation",
    "keynote",
    "sermon",
    "commentary",
    "recording",
    "voicemail",
    "audiobook",
    "track",
    "speaker",
    "lecturer",
    "teacher",
    "professor",
    "radio",
];
/// Those that can as well be something to read, so that "summarise" alone does not say it.
const READ: [&str; 14] = [
    "show",
    "talk",
    "class",
    "speech",
    "interview",
    "conversation",
    "sound",
    "discussion",
    "debate",
    "presentation",
    "keynote",
    "commentary",
    "track",
    "speaker",
];
/// Those that happen right now.
const LIVE: [&str; 9] = [
    "meeting",
    "call",
    "conversation",
    "webinar",
    "class",
    "lecture",
    "discussion",
    "debate",
    "presentation",
];
/// Those that people want to hear themselves if they are their own: "listen to my music".
const OWN: [&str; 6] = ["music", "podcast", "radio", "audiobook", "song", "track"];
/// Words that point at what plays.
const POINTERS: [&str; 4] = ["this", "that", "it", "these"];
/// And at those who speak in it.
const PEOPLE: [&str; 3] = ["him", "her", "them"];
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
/// What can come after something to hear without making it something else, like "this video script".
/// "This meeting from yesterday" is not what plays, so nothing that leads to such words is here.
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
/// More of these for whoever says "listen", which leaves no doubt.
const AFTER_LISTEN: [&str; 14] = [
    "about", "because", "by", "from", "here", "if", "of", "on", "or", "playing", "that", "thats",
    "till", "together",
];
/// What to do with what was heard. It can follow without a word in between: "Listen to this. Sum it
/// up."
const TELLS: [&str; 11] = [
    "tell",
    "summarise",
    "summarize",
    "sum",
    "give",
    "explain",
    "take",
    "write",
    "transcribe",
    "translate",
    "recap",
];
/// What else can be in such a wish. With any other word it can be about something else: "listen to
/// this, tell me the capital of France".
const WISHES: [&str; 48] = [
    "a",
    "an",
    "and",
    "are",
    "be",
    "briefly",
    "bullet",
    "down",
    "few",
    "five",
    "for",
    "gist",
    "he",
    "her",
    "his",
    "how",
    "i",
    "important",
    "in",
    "is",
    "it",
    "its",
    "key",
    "main",
    "me",
    "notes",
    "of",
    "one",
    "point",
    "points",
    "please",
    "sentence",
    "sentences",
    "she",
    "short",
    "summary",
    "that",
    "the",
    "their",
    "they",
    "theyre",
    "this",
    "three",
    "to",
    "two",
    "up",
    "us",
    "words",
];
/// What a question after that is about, if it is about what is heard.
const HEARD: [&str; 14] = [
    "about",
    "discussing",
    "language",
    "mean",
    "means",
    "said",
    "say",
    "saying",
    "says",
    "singer",
    "singing",
    "sings",
    "speaking",
    "talking",
];
/// Work of another kind, which leaves the request to the model.
const WORK: [&str; 8] = ["play", "open", "send", "stop", "pause", "find", "search", "skip"];
/// What is over already, or not there yet.
const ELSEWHERE: [&str; 4] = ["last", "previous", "yesterday", "yesterdays"];
/// Longer requests are about more than that.
const MAX_WORDS: usize = 24;

/// Returns the words of a request, without Dex's name and everything polite.
fn plain(text: &str) -> String {
    let said = joined(&words(without_name(text)));
    let mut said = without_courtesy(&said);
    // "That's enough, Dex."
    while let Some(rest) = said.strip_suffix(" dex") {
        said = without_courtesy(rest);
    }
    said.to_owned()
}

/// Returns how long Dex is to listen for the request `text`, or `None` if it is about something
/// else.
///
/// "Listen to some music" and "play this song" want to hear it themselves. "Listen, what's the
/// weather like?" only wants to be heard.
#[must_use]
pub fn wanted(text: &str) -> Option<Span> {
    let said = plain(text);
    let said = said.as_str();
    let all: Vec<&str> = said.split(' ').collect();
    let has = |list: &[&str]| all.iter().any(|word| list.contains(word));
    if said.is_empty() || all.len() > MAX_WORDS {
        return None;
    }
    let whole = if has(&LIVE) { Span::Live } else { Span::Whole };
    let after = |start: &str| rest_after(said, start);
    // "Start listening to this", "keep listening to what they say".
    let listens = ["listen", "start listening", "keep listening", "listen in", "listen along"];
    if let Some(rest) = listens.into_iter().filter_map(after).min_by_key(|rest| rest.len()) {
        return plays(rest).then_some(whole);
    }
    // Somebody else is to hear it, or something else is to be done with it.
    if has(&WORK) || has(&ELSEWHERE) {
        return None;
    }
    if is_about_this_moment(said) {
        return Some(Span::Moment);
    }
    let rest = SUMMARIES.into_iter().filter_map(after).min_by_key(|rest| rest.len())?;
    let is_clear = SAYING.iter().any(|saying| rest.starts_with(saying)) || is_heard(rest);
    is_clear.then_some(whole)
}

/// Returns whether what follows "listen" is something that plays right now. Nobody else can listen, so
/// a request that is not taken for one is made in vain.
fn plays(rest: &str) -> bool {
    let words: Vec<&str> = rest.split_whitespace().collect();
    // "Listen to this and open Notes" is more than that. "Until I say stop" is not.
    let is_work = |pair: &[&str]| ["and", "then"].contains(&pair[0]) && WORK.contains(&pair[1]);
    if words.windows(2).any(is_work) || words.iter().any(|word| ELSEWHERE.contains(word)) {
        return false;
    }
    let thing = match words[..] {
        // "Listen and take notes", "listen to what they say".
        [] | ["and", ..] | ["to" | "on", "what" | "whats", ..] => return true,
        ["to" | "on", ref thing @ ..] => thing,
        _ => return false,
    };
    let Some((first, rest)) = thing.split_first() else { return false };
    // "This great new podcast", "the video that's playing".
    let names = |things: &[&str]| rest.iter().take(3).any(|word| things.contains(word));
    if POINTERS.contains(first) || PEOPLE.contains(first) {
        // "Listen to this: my wifi is broken" only wants to be heard.
        return names(&THINGS)
            || match rest.first() {
                None => true,
                Some(&("what" | "whats" | "who" | "which")) => {
                    rest.iter().any(|word| HEARD.contains(word) || THINGS.contains(word))
                }
                Some(next) if TELLS.contains(next) => rest.iter().all(|word| {
                    let lists = [&TELLS[..], &WISHES, &HEARD, &THINGS];
                    lists.iter().any(|list| list.contains(word))
                        || ["what", "whats", "who"].contains(word)
                }),
                Some(next) => NEXT.contains(next) || AFTER_LISTEN.contains(next),
            };
    }
    let is_own = ["my", "our"].contains(first);
    (is_own || ["the", "their", "his"].contains(first))
        && names(&THINGS)
        && !(is_own && names(&OWN))
}

/// Returns whether what follows "summarise" is something to hear, and nothing else: "this video", but
/// not "this email about the meeting", and not "it", which can be anything.
fn is_heard(rest: &str) -> bool {
    let words: Vec<&str> = rest.split_whitespace().collect();
    // "Summarise the history of film" is a question.
    let ["this" | "that" | "these" | "my", ref rest @ ..] = words[..] else { return false };
    let is_thing = |word: &&&str| THINGS.contains(*word) && !READ.contains(*word);
    let Some(at) = rest.iter().take(3).position(|word| is_thing(&word)) else { return false };
    let next = rest[at..].iter().find(|word| !THINGS.contains(word));
    rest[..at].iter().all(|word| !NEXT.contains(word) && !AFTER_LISTEN.contains(word))
        && next.is_none_or(|word| NEXT.contains(word))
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
    /// What else can be said with it: "what song is this and who sings it".
    const REST: [&str; 27] = [
        "and",
        "artist",
        "band",
        "by",
        "called",
        "currently",
        "here",
        "in",
        "is",
        "it",
        "its",
        "name",
        "now",
        "or",
        "playing",
        "right",
        "singer",
        "singing",
        "sings",
        "that",
        "the",
        "there",
        "this",
        "title",
        "what",
        "whats",
        "who",
    ];
    let mut rests = QUESTIONS.into_iter().filter_map(|question| rest_after(said, question));
    rests.any(|rest| {
        rest.split_whitespace().all(|word| REST.contains(&word) || THINGS.contains(&word))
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

/// Returns whether `text` tells Dex that it was enough, whatever it does.
#[must_use]
pub fn says_stop(text: &str) -> bool {
    const STOPS: [&str; 10] = [
        "enough",
        "thats enough",
        "that is enough",
        "that will do",
        "thatll do",
        "ive heard enough",
        "stop thats enough",
        "stop listening",
        "stop listening to it",
        "you can stop listening",
    ];
    STOPS.contains(&plain(text).as_str())
}

/// Returns whether `text` ends the listening in so many words. While Dex listens, that needs no name,
/// so it must not be what people say about something else.
#[must_use]
pub fn says_enough(text: &str) -> bool {
    /// What can come after it.
    const REST: [&str; 26] = [
        "a",
        "again",
        "and",
        "any",
        "anymore",
        "at",
        "for",
        "give",
        "in",
        "it",
        "more",
        "my",
        "now",
        "on",
        "our",
        "please",
        "sum",
        "summarise",
        "summarize",
        "summary",
        "that",
        "the",
        "these",
        "this",
        "to",
        "up",
    ];
    if says_stop(text) {
        return true;
    }
    // "Don't listen to him" and "stop listening to music" are things that people say to each other.
    let ends = ["stop", "quit", "end", "finish", "cancel", "you can stop"];
    let said = plain(text);
    let Some(rest) = after_ending(&said, &ends) else { return false };
    let rest: Vec<&str> = rest.split_whitespace().collect();
    let points = ["the", "this", "that", "these", "my", "our"];
    rest.iter().enumerate().all(|(at, word)| {
        let before = at.checked_sub(1).map_or("", |before| rest[before]);
        REST.contains(word)
            || (THINGS.contains(word) && (points.contains(&before) || THINGS.contains(&before)))
    })
}

/// Returns what comes after words that end the listening, such as "stop recording", if `said` begins
/// with one of `ends` and those.
fn after_ending<'a>(said: &'a str, ends: &[&str]) -> Option<&'a str> {
    const LISTENING: [&str; 13] = [
        "listening in",
        "listening along",
        "listening",
        "listen",
        "recording",
        "record",
        "transcribing",
        "transcription",
        "taking notes",
        "note taking",
        "the recording",
        "this recording",
        "the transcription",
    ];
    let mut rests = ends.iter().filter_map(|end| rest_after(said, end));
    rests.find_map(|rest| LISTENING.into_iter().find_map(|what| rest_after(rest, what)))
}

/// Returns whether `text` means that Dex has listened for long enough. Some of it means something
/// else if Dex does not listen, such as "sum it up".
///
/// While something is recorded, ending that is the safe side, so any way to say it counts.
#[must_use]
pub fn is_enough(text: &str) -> bool {
    const ENDS: [&str; 11] = [
        "stop",
        "quit",
        "end",
        "finish",
        "cancel",
        "you can stop",
        "dont",
        "do not",
        "you dont have to",
        "you dont need to",
        "no more",
    ];
    let said = plain(text);
    let is_over = || {
        let words: Vec<&str> = said.split(' ').collect();
        let ends = [&["is", "over"][..], &["has", "ended"], &["is", "done"], &["is", "finished"]];
        matches!(words[..], ["the" | "this" | "that" | "my" | "our", thing, a, b]
            if THINGS.contains(&thing) && ends.contains(&&[a, b][..]))
    };
    says_enough(text)
        || after_ending(&said, &ENDS).is_some()
        || wants_summary(&said)
        || is_over()
        // "That's enough, sum it up."
        || ["thats enough", "that is enough", "enough", "ok", "stop"].iter().any(|start| {
            rest_after(&said, start).is_some_and(|rest| {
                let rest = rest.strip_prefix("and ").unwrap_or(rest);
                wants_summary(rest) || rest == "summarise this" || rest == "summarize this"
            })
        })
}

/// Returns whether words want to hear what it was about, and nothing else.
fn wants_summary(said: &str) -> bool {
    const WANTS: [&str; 24] = [
        "you can stop",
        "summarise",
        "summarize",
        "summarise it",
        "summarize it",
        "summarise that",
        "summarize that",
        "summarise it for me",
        "summarize it for me",
        "sum it up",
        "sum it up for me",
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
        "were done",
        "we are done",
        "youre done",
    ];
    WANTS.contains(&said)
}

/// Returns whether `text` asks what Dex has heard until now, while it goes on listening.
#[must_use]
pub fn asks_so_far(text: &str) -> bool {
    /// Questions about what somebody has said, as they begin.
    const ASKS: [&str; 16] = [
        "what did they",
        "what did he",
        "what did she",
        "what did we",
        "what have they",
        "what has he",
        "what has she",
        "what have we",
        "what was",
        "what is",
        "did they",
        "did he",
        "did she",
        "did anybody",
        "did anyone",
        "who",
    ];
    const SPOKE: [&str; 14] = [
        "agree",
        "agreed",
        "decide",
        "decided",
        "discuss",
        "discussed",
        "mention",
        "mentioned",
        "said",
        "say",
        "talk",
        "talked",
        "talking",
        "saying",
    ];
    /// Where something else is written.
    const WRITTEN: [&str; 19] = [
        "article", "book", "chat", "comment", "comments", "doc", "document", "email", "emails",
        "letter", "mail", "message", "messages", "page", "post", "site", "text", "thread",
        "website",
    ];
    let said = plain(text);
    let words: Vec<&str> = said.split(' ').collect();
    if words.len() > MAX_WORDS {
        return false;
    }
    let has = |list: &[&str]| words.iter().any(|word| list.contains(word));
    is_about_this_moment(&said)
        || said.ends_with("so far")
        || [
            "what did i miss",
            "what did i just miss",
            "what have i missed",
            "what are they on about",
        ]
        .contains(&said.as_str())
        || (ASKS.iter().any(|start| rest_after(&said, start).is_some())
            && has(&SPOKE)
            && !has(&WRITTEN))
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
            "Listen to this video. Summarise it for me.",
            "listen to the video that's playing",
            "listen to this video on YouTube and summarise it",
            "listen to the podcast on Spotify",
            "listen to this, tell me what it's about",
            "listen to this. What are they saying?",
            "listen to this until I say stop",
            "listen to him and take notes",
            "listen to this. Sum it up in three points.",
            "listen to this, write down the key points",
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
            "listen to the presentation and take notes",
            "listen to our meeting till it's over",
        ] {
            assert_eq!(wanted(text), Some(Span::Live), "{text}");
        }
        for text in [
            "What song is this?",
            "Dex, what's he saying?",
            "what are they talking about right now",
            "Who sings this?",
            "what song is this and who sings it",
        ] {
            assert_eq!(wanted(text), Some(Span::Moment), "{text}");
        }
    }

    #[test]
    fn nobody_is_recorded_for_anything_else() {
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
            "summarise this and tell me what's important",
            "recap this for my team",
            "give me a summary of this in three points",
            "summarise that in German",
            "summarise this report about film",
            "summarise my meeting from this morning",
            "recap my call from this morning",
            "take notes for my meeting on Monday",
            "summarise this lecture from the PDF",
            "transcribe that voicemail from Anna",
            "summarise that movie that won the Oscar",
            "listen to this, tell me the capital of France",
            "listen to this, write an email to Anna",
            "listen to this, translate this page",
            "listen to my music",
            "listen to our podcast",
            "listen to this, my wifi is broken",
            "listen to this and open Notes",
            "listen to this, what's the capital of France?",
            "listen to the last episode",
            "what are they talking about in this email",
            "summarise it",
        ] {
            assert_eq!(wanted(text), None, "{text}");
        }
    }

    #[test]
    fn knows_when_it_is_enough() {
        for text in [
            "That's enough",
            "Hey Dex, enough",
            "okay, stop listening",
            "That's enough, Dex.",
            "Stop listening, Dex",
            "stop listening to the meeting",
            "stop listening to this video",
            "stop listening to my call now",
            "stop the recording",
            "stop recording the meeting",
            "stop taking notes",
            "stop listening and summarise it",
            "end the recording, please",
        ] {
            assert!(says_enough(text) && is_enough(text), "{text}");
        }
        for text in [
            "Sum it up now, please",
            "Dex, summarise it now",
            "you can stop now",
            "what's the summary?",
            "that's enough, sum it up",
            "enough and summarise this",
            "the meeting is over",
            "this call has ended",
            "stop listening to music",
            "stop listening to the new podcast",
            "stop listening to them",
            "don't listen any more",
            "you don't have to listen to this",
        ] {
            assert!(is_enough(text), "{text}");
        }
        // Without the name, these can be about something else.
        for text in [
            "sum it up",
            "stop listening to music",
            "stop listening to your sister",
            "Don't listen to him.",
            "Don't listen to me.",
            "You don't have to listen to this.",
            "You don't have to record this.",
            "No more recording.",
            "stop listening to her",
        ] {
            assert!(!says_enough(text), "{text}");
        }
        for text in
            ["", "stop", "that's enough salt", "summarise this", "stop the music", "end the call"]
        {
            assert!(!is_enough(text), "{text}");
        }
        // Somebody may record the screen with something else.
        assert!(says_stop("that's enough") && !says_stop("stop the recording"));
    }

    #[test]
    fn knows_who_asks_in_between() {
        for text in [
            "What did I miss?",
            "Hey Dex, what are they talking about right now?",
            "what have they said so far",
            "summary so far, please",
            "What did he just say?",
            "what did they say about the deadline",
            "did anyone mention my name",
            "who said that",
            "what was just said",
            "what have we decided",
        ] {
            assert!(asks_so_far(text), "{text}");
        }
        for text in [
            "",
            "that's enough",
            "what did they say about me in the email",
            "what does this page say",
            "who is the president of France",
            "what is on my screen",
            "so",
        ] {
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
