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
/// What Dex would have to listen to. Pictures of it say nothing.
const HEARD: [&str; 14] = [
    "video", "audio", "song", "music", "podcast", "sound", "movie", "film", "talk", "lecture",
    "meeting", "call", "episode", "playing",
];
/// Verbs that ask for a summary, as they begin.
const SUMMARIES: [&str; 5] = ["summar", "tldr", "recap", "sum up", "sum it up"];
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
/// "Summarise the history of Rome" is a question for the model, and "write a summary into Notes" is
/// work. A video has to be heard.
#[must_use]
pub fn wanted(text: &str) -> Option<Reading> {
    let said = joined(&words(without_name(text)));
    let said = without_courtesy(&said);
    let all: Vec<&str> = said.split(' ').collect();
    if said.is_empty() || all.len() > MAX_WORDS || all.iter().any(|word| HEARD.contains(word)) {
        return None;
    }
    let has = |list: &[&str]| all.iter().any(|word| list.contains(word));
    // Something else is to be done with it.
    if has(&[
        "write",
        "send",
        "reply",
        "email me",
        "paste",
        "type",
        "save",
        "open",
        "into",
        "translate",
    ]) {
        return None;
    }
    let is_whole = has(&["whole", "entire", "all", "everything", "full", "complete"]);
    if QUESTIONS.iter().any(|question| said.starts_with(question)) {
        return Some(if is_whole { Reading::Page } else { Reading::Screen });
    }
    let is_about_this = has(&THINGS) || has(&POINTERS);
    let is_summary = SUMMARIES.iter().any(|start| {
        said.split(' ').any(|word| word.starts_with(start)) || said.starts_with(start)
    }) || GISTS.iter().any(|gist| said.contains(gist))
        || said == "tl dr";
    if is_summary {
        // "Summarise" alone can only mean this.
        let is_bare = all.len() <= 4 && !all.contains(&"of");
        let is_screen = has(&["screen"]) && !is_whole;
        return (is_about_this || is_bare).then_some(if is_screen {
            Reading::Screen
        } else {
            Reading::Page
        });
    }
    let asks_about = |start: &str| {
        said.strip_prefix(start).is_some_and(|rest| {
            let mut rest = rest.split_whitespace();
            let first = rest.next();
            matches!(first, Some("this" | "that" | "the" | "my"))
                && rest.next().is_some_and(|thing| THINGS.contains(&thing))
        })
    };
    // "What is this page about?", "explain this article", "read this email to me".
    let explains = ["explain ", "read ", "what is ", "whats ", "what does "];
    let is_open = !said.contains("called") && !said.contains("title");
    (is_open && explains.into_iter().any(asks_about)).then_some(Reading::Page)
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
        ] {
            assert_eq!(wanted(text), None, "{text}");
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
            let _ = wanted(&text);
        }
    }
}
