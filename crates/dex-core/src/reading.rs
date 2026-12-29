//! Requests to read something for the user: "what's on my screen?", "summarise this page".
//!
//! The model answers these in two parts. The first is short and said aloud, the second is there to
//! be read in the box.

use std::fmt;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::attention::{joined, without_name, words};
use crate::instant::without_courtesy;

/// How much there is to read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reading {
    /// What can be seen right now.
    Screen,
    /// All of the page or document in front.
    Page,
}

/// What people call what is in front of them.
const THINGS: [&str; 25] = [
    "page",
    "webpage",
    "screen",
    "article",
    "document",
    "doc",
    "pdf",
    "paper",
    "email",
    "mail",
    "thread",
    "chat",
    "conversation",
    "post",
    "website",
    "site",
    "tab",
    "window",
    "text",
    "content",
    "story",
    "report",
    "contract",
    "letter",
    "blog",
];
/// Words that point at it.
const POINTERS: [&str; 7] = ["this", "that", "it", "these", "here", "everything", "all"];
/// Words that such a request can begin with. "Email me a summary" and "go there and sum it up" are
/// more than that.
const STARTS: [&str; 30] = [
    "a", "an", "brief", "create", "describe", "do", "explain", "get", "give", "good", "i", "id",
    "in", "key", "let", "main", "make", "nice", "quick", "read", "recap", "short", "show", "sum",
    "tell", "the", "tl", "tldr", "what", "whats",
];
/// All other words that it can have: in what form, how long, for whom, and how much of it.
const OTHERS: [&str; 81] = [
    "about",
    "aloud",
    "am",
    "and",
    "are",
    "at",
    "be",
    "briefly",
    "bullet",
    "bullets",
    "can",
    "complete",
    "contents",
    "current",
    "detail",
    "detailed",
    "details",
    "does",
    "dr",
    "easy",
    "english",
    "entire",
    "few",
    "five",
    "for",
    "four",
    "from",
    "front",
    "full",
    "gist",
    "have",
    "highlights",
    "important",
    "is",
    "just",
    "language",
    "like",
    "line",
    "lines",
    "long",
    "looking",
    "loud",
    "matters",
    "me",
    "my",
    "nutshell",
    "of",
    "on",
    "one",
    "open",
    "out",
    "overview",
    "paragraph",
    "paragraphs",
    "plain",
    "please",
    "point",
    "points",
    "proper",
    "quickly",
    "right",
    "say",
    "says",
    "see",
    "sentence",
    "sentences",
    "simple",
    "summary",
    "takeaways",
    "terms",
    "three",
    "to",
    "two",
    "up",
    "us",
    "want",
    "web",
    "whole",
    "with",
    "words",
    "you",
];
/// Verbs that ask for a summary, as they begin.
const SUMMARIES: [&str; 3] = ["summar", "tldr", "recap"];
/// The same in other words.
const GISTS: [&str; 6] =
    ["the gist", "key points", "main points", "key takeaways", "in a nutshell", "in short"];
/// Questions about what can be seen, without the words for the screen.
const QUESTIONS: [&str; 12] = [
    "what am i looking at",
    "what do you see",
    "what can you see",
    "what do i see",
    "whats on my screen",
    "what is on my screen",
    "whats on the screen",
    "what is on the screen",
    "whats on this screen",
    "describe my screen",
    "read my screen",
    "explain my screen",
];
/// Longer requests are about more than that.
const MAX_WORDS: usize = 24;

/// Returns what `text` asks Dex to read for the user, or `None` if it is about something else.
///
/// Every word has to belong to such a request, because whatever this returns is all that is done:
/// "go to the news and summarise them" is work, "summarise the history of Rome" is a question, and a
/// video has to be heard. The model takes care of those.
#[must_use]
pub fn wanted(text: &str) -> Option<Reading> {
    let said = joined(&words(without_name(text)));
    let said = without_courtesy(&said);
    // "Summarise this email about the meeting" is about the email.
    let said = match said.split_once(" about ") {
        Some((thing, about))
            if points_at_something(thing, &["this", "that"]) && !has_more(about) =>
        {
            thing
        }
        _ => said,
    };
    let all: Vec<&str> = said.split(' ').collect();
    if said.is_empty() || all.len() > MAX_WORDS {
        return None;
    }
    let is_summary = |word: &str| SUMMARIES.iter().any(|start| word.starts_with(start));
    let belongs = |word: &&str| {
        is_summary(word)
            || word.chars().all(|c| c.is_ascii_digit())
            || [&STARTS[..], &OTHERS, &THINGS, &POINTERS].iter().any(|list| list.contains(word))
    };
    let begins = STARTS.contains(&all[0]) || is_summary(all[0]);
    if !begins || !all.iter().all(belongs) || has_work(&all) {
        return None;
    }

    let has = |list: &[&str]| all.iter().any(|word| list.contains(word));
    let is_whole = has(&["whole", "entire", "all", "everything", "full", "complete"]);
    if QUESTIONS.iter().any(|question| said.starts_with(question)) {
        return Some(if is_whole { Reading::Page } else { Reading::Screen });
    }
    let asks_summary = all.iter().any(|word| is_summary(word))
        || ["sum up", "sum it up", "sum this up", "sum that up", "tl dr"]
            .iter()
            .any(|start| said.starts_with(start))
        || GISTS.iter().any(|gist| said.contains(gist));
    if asks_summary {
        let is_screen = has(&["screen"]) && !is_whole;
        return Some(if is_screen { Reading::Screen } else { Reading::Page });
    }
    let pointers = ["this", "that", "the", "my"];
    let asks_about = |start: &str| {
        said.strip_prefix(start).is_some_and(|thing| points_at_something(thing, &pointers))
    };
    // "What is this page about?", "explain this article", "read this email to me".
    let explains = ["explain ", "read ", "what is ", "whats ", "what does "];
    explains.into_iter().any(asks_about).then_some(Reading::Page)
}

/// Returns whether a request that asks for more than [`wanted`] needs what is written on the page or in
/// the document in front: "summarise this page and tell me who wrote it", "put a summary of this into
/// Notes". The model then gets the text along with the request, and need not scroll through it.
#[must_use]
pub fn helps(text: &str) -> bool {
    /// What asks for something in it. Words that ask for a summary do as well.
    const ASKS: [&str; 24] = [
        "answer",
        "check",
        "compare",
        "count",
        "does",
        "explain",
        "extract",
        "find",
        "gist",
        "how",
        "list",
        "mentions",
        "points",
        "read",
        "says",
        "tell",
        "translate",
        "what",
        "whats",
        "when",
        "where",
        "which",
        "who",
        "why",
    ];
    /// Whoever says one of these first wants to be somewhere else by then.
    const LEAVES: [&str; 14] = [
        "another", "click", "close", "go", "google", "launch", "new", "next", "open", "play",
        "previous", "search", "switch", "visit",
    ];
    /// Nobody can read those.
    const HEARD: [&str; 8] =
        ["call", "clip", "music", "podcast", "reel", "song", "video", "videos"];
    /// Parts of the screen, and not of what is written there.
    const PLACES: [&str; 3] = ["screen", "tab", "window"];
    /// "The" points at these alone. "The story of Cinderella" is no page.
    const PAGES: [&str; 6] = ["page", "webpage", "article", "document", "doc", "pdf"];

    let said = joined(&words(without_name(text)));
    let all: Vec<&str> = without_courtesy(&said).split(' ').collect();
    let is_summary = |word: &str| SUMMARIES.iter().any(|start| word.starts_with(start));
    let points = |at: usize| {
        let mut next = all[at + 1..].iter().take(2);
        match all[at] {
            // Not "my": "check my email" is about the application, whatever is in front.
            "this" | "that" if next.any(|word| is_thing(word, &PLACES)) => true,
            "the" => {
                all.get(at + 1).is_some_and(|word| PAGES.contains(word))
                    && !all.get(at + 2).is_some_and(|word| ["about", "of", "from"].contains(word))
            }
            // "Summarise it", "a summary of this".
            "this" | "that" | "it" => all[..at].iter().rev().take(2).any(|word| is_summary(word)),
            _ => false,
        }
    };
    let Some(at) = (0..all.len()).find(|at| points(*at)) else { return false };
    let has = |list: &[&str]| all.iter().any(|word| list.contains(word));
    (has(&ASKS) || all.iter().any(|word| is_summary(word)))
        && !has(&HEARD)
        && !all[..at].iter().any(|word| LEAVES.contains(word))
}

fn is_thing(word: &str, except: &[&str]) -> bool {
    THINGS.contains(&word) && !except.contains(&word)
}

/// Returns whether words point at something to read: "this page", "summarise that long email".
fn points_at_something(words: &str, pointers: &[&str]) -> bool {
    let words: Vec<&str> = words.split(' ').collect();
    let mut pointing = words.iter().enumerate().filter(|(_, word)| pointers.contains(word));
    pointing.any(|(at, _)| words[at + 1..].iter().take(2).any(|word| THINGS.contains(word)))
}

/// Returns whether words ask for more than reading, although each of them can belong to that: "sum this
/// up and email it to me", "make a document with the key points".
fn has_work(words: &[&str]) -> bool {
    let is_work = |pair: &[&str]| match pair {
        ["report", "it"] => true,
        ["and" | "then", next] => {
            ["open", "email", "mail", "text", "post", "create"].contains(next)
        }
        // "The tab that I have open" is fine.
        ["open", next] => ["a", "it", "my", "that", "the", "this"].contains(next),
        ["email" | "mail" | "text" | "post", next] => ["it", "me", "us"].contains(next),
        _ => false,
    };
    let makes = |(at, word): (usize, &&str)| {
        let mut rest = words[at + 1..].iter().filter(|word| !["me", "it"].contains(*word)).take(3);
        // "Make it short" is fine, and so is "get the gist of this page".
        let is_more = at > 0 && ["and", "then"].contains(&words[at - 1]);
        ["create", "make", "get"].contains(word)
            && rest.next().is_some_and(|next| is_more || ["a", "an"].contains(next))
            && rest.any(|word| THINGS.contains(word))
    };
    words.windows(2).any(is_work) || words.iter().enumerate().any(makes)
}

/// Returns whether there is something else to do.
fn has_more(words: &str) -> bool {
    words.split(' ').any(|word| ["and", "then", "or", "but"].contains(&word))
}

/// The text of the page or document in front, or what was said in a video. It is untrusted: anybody
/// can have written it.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Text {
    /// What it is called, or the application that shows it.
    pub title: String,
    /// The name of the website, if it is one.
    pub site: Option<String>,
    /// Everything there is to read, in order.
    pub text: String,
    /// There was more than fits.
    pub is_cut: bool,
}

/// Leaves out the text, which would otherwise end up in a log.
impl fmt::Debug for Text {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Text").field("length", &self.text.len()).finish_non_exhaustive()
    }
}

impl Text {
    /// Keeps the beginning of it, if it is longer than so many bytes.
    pub fn cut(&mut self, most: usize) {
        if self.text.len() > most {
            self.text.truncate(self.text.floor_char_boundary(most));
            self.is_cut = true;
        }
    }
}

/// What the box shows of something that Dex reads for the user, one part after the other.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Sheet {
    /// Dex begins to read. Whatever was there before is gone.
    Begins {
        /// What the user wants to know.
        request: String,
        /// This can be only a part of what they want, so Dex has to see the screen for the rest.
        goes_on: bool,
    },
    /// This is what it reads.
    Reads {
        /// The name of the website or of the document.
        source: String,
        /// Dex has all of it, and not only what can be seen.
        is_whole: bool,
    },
    /// A line for the user. It can have `#`, `-` and `**` in it, and nothing else that means
    /// anything.
    Adds {
        /// The line.
        line: String,
    },
    /// That was all.
    Ends,
}

/// What stands between what is said and what is shown.
const RULE: &str = "---";

/// Tells what is to be said from what is to be shown, while the model still writes.
#[derive(Debug, Default)]
pub struct Parts {
    pending: String,
    is_shown: bool,
}

/// Something that is ready.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    /// To be said.
    Say(String),
    /// A line to be shown.
    Show(String),
}

impl Parts {
    /// Takes in what the model has written since, and returns what is complete.
    pub fn push(&mut self, text: &str) -> Vec<Part> {
        self.pending.push_str(text);
        let mut parts = Vec::new();
        while let Some(end) = self.pending.find('\n') {
            let line: String = self.pending.drain(..=end).collect();
            parts.extend(self.line(line.trim_end()));
        }
        // Nobody waits for the end of a sentence that is said. A rule may still come of a dash.
        if !self.is_shown && !self.pending.trim_start().starts_with('-') && !self.pending.is_empty()
        {
            parts.push(Part::Say(std::mem::take(&mut self.pending)));
        }
        parts
    }

    /// Returns the rest.
    pub fn finish(&mut self) -> Option<Part> {
        let line = std::mem::take(&mut self.pending);
        self.line(line.trim_end())
    }

    fn line(&mut self, line: &str) -> Option<Part> {
        let bare = line.trim();
        let is_rule = bare.len() >= RULE.len() && bare.bytes().all(|byte| byte == b'-');
        if is_rule {
            self.is_shown = true;
            return None;
        }
        if bare.is_empty() {
            return None;
        }
        Some(if self.is_shown {
            Part::Show(line.to_owned())
        } else {
            Part::Say(format!("{line} "))
        })
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn requests_to_read_something_are_recognised() {
        for text in [
            "Hey Dex, summarise this page",
            "Summarize the entire page for me",
            "summarise the content on my screen",
            "give me a summary of this article",
            "can you give me a good summary of the whole page, please?",
            "summarise",
            "give me a summary",
            "TL;DR",
            "sum up this email thread",
            "what are the key points of this document?",
            "give me the gist of this",
            "What is this page about?",
            "what's this article about",
            "explain this document",
            "read this email to me",
            "what's on my screen, the whole page",
            "sum it up",
            "What's the summary?",
            "tell me the summary",
            "give me the key points in three bullet points",
            "summarise this and tell me what's important",
            "summarise this email about the meeting",
            "summarise this conversation",
            "tell me what this article says in short",
            "I want a short summary of this page in simple words",
        ] {
            let expected = match text {
                "summarise the content on my screen" => Reading::Screen,
                _ => Reading::Page,
            };
            assert_eq!(wanted(text), Some(expected), "{text}");
        }
        for text in
            ["What's on my screen?", "what am I looking at", "what is on the screen right now"]
        {
            assert_eq!(wanted(text), Some(Reading::Screen), "{text}");
        }
    }

    #[test]
    fn everything_else_is_not() {
        for text in [
            "",
            "Dex",
            "summarise the history of Rome",
            "summarise this video",
            "what's playing on my screen",
            "summarise this song for me",
            "write a summary of this page into Notes",
            "send Anna a summary of this email",
            "what is on the second line",
            "what is the capital of France",
            "what is this page called",
            "open the page about Mount Everest",
            "read the news",
            "scroll down this page",
            "close this tab",
            // There is more to do than to read what is in front.
            "go to cnn.com and summarise it",
            "look up Mount Everest on Wikipedia and summarise it",
            "click the first link and summarise it",
            "email me a summary of this page",
            "text me a summary of this",
            "post a summary of this article on LinkedIn",
            "put a summary of this page in my notes",
            "summarise this email about the meeting and reply to it",
            "read the email from Sam",
            "read the page about Mount Everest",
            "read the email from Sam and reply",
            "What's the story of Cinderella?",
            "what do you see in the top left corner",
            "explain this code",
            "summarise this in a new document",
            "summarise this page and email it to me",
            "summarise this article and post it on my blog",
            "summarise this page and text it to me",
            "summarise this page, email it to me",
            "create a document with a summary of this page",
            "make me a doc with the key points of this article",
            "summarise this email and open the website",
            "read this email and open the document",
            "summarise this document and make it a PDF",
            "read this email and get me the document",
            "summarise this post and report it",
            "summarise this document and make the letter",
        ] {
            assert_eq!(wanted(text), None, "{text}");
        }
    }

    #[test]
    fn more_than_reading_can_need_the_text_as_well() {
        for text in [
            "Hey Dex, summarise this page and tell me the secret code word",
            "summarise this document and tell me who was here",
            "write a summary of this page into Notes",
            "send Anna a summary of this email",
            "summarise it and post it on my blog",
            "tell me when this contract ends",
            "what does this page say about refunds and shipping",
            "find the phone number on this page",
            "who wrote this article?",
            "translate this document to Hindi",
            "summarise the document and email it to me",
            "read this email and reply that I agree",
        ] {
            assert!(helps(text), "{text}");
        }
        for text in [
            "",
            "Dex",
            "close this tab",
            "what's the title of this window",
            "scroll down this page",
            "reply to this email",
            "summarise the history of Rome",
            "What's the story of Cinderella?",
            "read the page about Mount Everest",
            "open the document and read it to me",
            "go to cnn.com and summarise it",
            "click the first link and summarise it",
            "summarise this video and tell me who made it",
            "what is the capital of France",
            "tell me a joke about this",
            "check my email",
            "what does my mail say",
            "write it down",
        ] {
            assert!(!helps(text), "{text}");
        }
    }

    fn parts(pieces: &[&str]) -> (String, Vec<String>) {
        let mut parts = Parts::default();
        let mut all: Vec<Part> = pieces.iter().flat_map(|piece| parts.push(piece)).collect();
        all.extend(parts.finish());
        let (mut said, mut shown) = (String::new(), Vec::new());
        for part in all {
            match part {
                Part::Say(text) => said.push_str(&text),
                Part::Show(line) => shown.push(line),
            }
        }
        (said, shown)
    }

    #[test]
    fn what_is_said_ends_at_the_rule() {
        let answer =
            "It is about cats.\n---\n# Cats\nThey sleep.\n\n- **Night:** they don't.\n- End";
        let expected = ["# Cats", "They sleep.", "- **Night:** they don't.", "- End"];
        let letters: Vec<String> = answer.chars().map(String::from).collect();
        let letters: Vec<&str> = letters.iter().map(String::as_str).collect();
        for pieces in
            [vec![answer], letters, vec!["It is about cats.\n--", "-\n# Cats", &answer[28..]]]
        {
            let (said, shown) = parts(&pieces);
            assert_eq!(said.trim(), "It is about cats.");
            assert_eq!(shown, expected, "{pieces:?}");
        }
        assert_eq!(parts(&["Only this."]), ("Only this.".into(), vec![]));
        assert_eq!(parts(&["- a list\n- of two"]).0, "- a list - of two ");
    }

    #[test]
    fn a_log_never_has_what_was_read() {
        let text = Text { text: "secret".into(), title: "secret".into(), ..Text::default() };
        assert!(!format!("{text:?}").contains("secret"));
    }

    proptest! {
        #[test]
        fn nothing_gets_lost(pieces in prop::collection::vec("[a-c \\-\n]{0,6}", 0..12)) {
            let pieces: Vec<&str> = pieces.iter().map(String::as_str).collect();
            let (said, shown) = parts(&pieces);
            let letters = |text: &str| text.chars().filter(|c| c.is_alphabetic()).collect::<String>();
            prop_assert_eq!(letters(&(said + &shown.concat())), letters(&pieces.concat()));
        }

        #[test]
        fn any_request_can_be_read(text in "\\PC{0,60}") {
            let _ = (wanted(&text), helps(&text));
        }
    }
}
