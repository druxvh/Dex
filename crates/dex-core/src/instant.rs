//! Requests that need no model: "open Safari and Notes", "google cheap flights", "new tab".
//!
//! [`read`] either understands every word of a request or none of it. Whatever it returns goes
//! through the safety gate like the actions of a model.

use std::collections::HashSet;

use crate::action::{Action, Key, Loudness, Modifier, Playback};
use crate::apps;
use crate::attention::{Word, joined, without_name, words};
use crate::web::WebAddress;

/// Longest request, in words. Whoever says more wants something else.
const MAX_WORDS: usize = 40;

/// Lines that "scroll down" moves, and with "a bit" or "a lot" after it.
const LINES: i32 = 15;
const FEW_LINES: i32 = 5;
const MANY_LINES: i32 = 45;

/// Words that connect two commands. Not "or", which leaves the choice to someone.
const LINKS: [&str; 4] = ["and", "then", "also", "plus"];
/// What people say before a command without meaning anything by it.
const BEFORE: [&str; 12] = [
    "please",
    "now",
    "just",
    "ok",
    "okay",
    "alright",
    "can you",
    "could you",
    "would you",
    "will you",
    "go ahead",
    "go ahead and",
];
/// The same after a command.
const AFTER: [&str; 8] =
    ["please", "now", "right now", "for me", "too", "as well", "thanks", "thank you"];
/// Words without which a command says the same.
const ARTICLES: [&str; 2] = ["the", "my"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Verb {
    /// Opens applications and websites.
    Open,
    /// Goes to a website, or to the application that belongs to it. "Go to messages" is more
    /// likely about something on the screen.
    GoTo,
    /// Brings an application to the front.
    Switch,
    Quit,
}

const VERBS: [(&str, Verb); 12] = [
    ("open", Verb::Open),
    ("open up", Verb::Open),
    ("launch", Verb::Open),
    ("go to", Verb::GoTo),
    ("switch to", Verb::Switch),
    ("switch over to", Verb::Switch),
    ("bring up", Verb::Switch),
    ("go back to", Verb::Switch),
    ("switch back to", Verb::Switch),
    ("quit", Verb::Quit),
    ("close", Verb::Quit),
    ("exit", Verb::Quit),
];

/// Well-known websites, by the names people use. Everything else could be a mistake of the speech
/// recognition, or a trap.
const SITES: &[(&str, &str)] = &[
    ("amazon", "amazon.com"),
    ("bing", "bing.com"),
    ("canva", "canva.com"),
    ("chatgpt", "chatgpt.com"),
    ("claude", "claude.ai"),
    ("discord", "discord.com"),
    ("dropbox", "dropbox.com"),
    ("duckduckgo", "duckduckgo.com"),
    ("ebay", "ebay.com"),
    ("facebook", "facebook.com"),
    ("figma", "figma.com"),
    ("gemini", "gemini.google.com"),
    ("github", "github.com"),
    ("gmail", "mail.google.com"),
    ("google", "google.com"),
    ("google calendar", "calendar.google.com"),
    ("google docs", "docs.google.com"),
    ("google drive", "drive.google.com"),
    ("google maps", "maps.google.com"),
    ("google sheets", "sheets.google.com"),
    ("google translate", "translate.google.com"),
    ("hacker news", "news.ycombinator.com"),
    ("imdb", "imdb.com"),
    ("instagram", "instagram.com"),
    ("linkedin", "linkedin.com"),
    ("netflix", "netflix.com"),
    ("notion", "notion.so"),
    ("pinterest", "pinterest.com"),
    ("reddit", "reddit.com"),
    ("slack", "slack.com"),
    ("spotify", "open.spotify.com"),
    ("stack overflow", "stackoverflow.com"),
    ("tiktok", "tiktok.com"),
    ("trello", "trello.com"),
    ("twitch", "twitch.tv"),
    ("twitter", "x.com"),
    ("whatsapp", "web.whatsapp.com"),
    ("wikipedia", "wikipedia.org"),
    ("yahoo", "yahoo.com"),
    ("youtube", "youtube.com"),
    ("youtube music", "music.youtube.com"),
];

/// Where people search, and the address up to the words they look for.
const SEARCHES: &[(&str, &str)] = &[
    ("amazon", "https://www.amazon.com/s?k="),
    ("github", "https://github.com/search?q="),
    ("google", "https://www.google.com/search?q="),
    ("google maps", "https://www.google.com/maps/search/?api=1&query="),
    ("internet", "https://www.google.com/search?q="),
    ("reddit", "https://www.reddit.com/search/?q="),
    ("web", "https://www.google.com/search?q="),
    ("wikipedia", "https://en.wikipedia.org/w/index.php?search="),
    ("youtube", "https://www.youtube.com/results?search_query="),
];
/// Words that a search has only if they point at something else, or if more is to be done.
const NOT_SEARCHED: [&str; 20] = [
    "this", "that", "these", "those", "it", "them", "here", "there", "my", "play", "click", "open",
    "first", "second", "tell", "copy", "paste", "send", "read", "show",
];
/// Longest search, in words.
const MAX_SEARCHED: usize = 12;
/// Verbs that begin something else to do, after "and".
const SPOKEN_VERBS: [&str; 26] = [
    "turn", "set", "write", "type", "send", "click", "press", "search", "google", "find", "look",
    "show", "tell", "make", "create", "add", "move", "scroll", "read", "pause", "stop", "mute",
    "play", "start", "skip", "put",
];

/// Shortcuts that people say. They mean the same in every application that knows them.
const SHORTCUTS: &[(&[&str], &[Modifier], Key)] = &[
    (&["new tab", "open new tab", "open a new tab"], &[Modifier::Primary], Key::Char('t')),
    (&["close tab", "close this tab"], &[Modifier::Primary], Key::Char('w')),
    (&["reload", "refresh", "reload page", "refresh page"], &[Modifier::Primary], Key::Char('r')),
    (&["copy", "copy that", "copy this"], &[Modifier::Primary], Key::Char('c')),
    (&["paste", "paste it"], &[Modifier::Primary], Key::Char('v')),
    (&["undo", "undo that"], &[Modifier::Primary], Key::Char('z')),
    (&["select all", "select everything"], &[Modifier::Primary], Key::Char('a')),
    (&["press enter", "hit enter", "press return"], &[], Key::Enter),
    (&["press escape", "hit escape"], &[], Key::Escape),
    (&["press space", "press space bar"], &[], Key::Space),
    (&["press tab"], &[], Key::Tab),
];

/// Commands that are always the same words, apart from [`ARTICLES`].
const LOUDER: &[&str] = &[
    "volume up",
    "turn up volume",
    "turn volume up",
    "increase volume",
    "raise volume",
    "turn up sound",
    "turn sound up",
    "louder",
    "make it louder",
];
const QUIETER: &[&str] = &[
    "volume down",
    "turn down volume",
    "turn volume down",
    "decrease volume",
    "lower volume",
    "reduce volume",
    "turn down sound",
    "turn sound down",
    "quieter",
    "make it quieter",
];
const MUTE: &[&str] = &[
    "mute",
    "mute sound",
    "mute volume",
    "mute audio",
    "mute computer",
    "mute mac",
    "turn off sound",
    "turn sound off",
];
const UNMUTE: &[&str] = &[
    "unmute",
    "unmute sound",
    "unmute volume",
    "unmute audio",
    "unmute computer",
    "unmute mac",
    "turn on sound",
    "turn sound on",
];
const PAUSE: &[&str] = &[
    "pause",
    "pause music",
    "pause song",
    "pause video",
    "pause playback",
    "stop music",
    "stop song",
    "stop playback",
];
const PLAY: &[&str] = &[
    "play",
    "resume",
    "unpause",
    "resume music",
    "resume song",
    "resume video",
    "resume playback",
    "continue playing",
];
const TOGGLE: &[&str] = &["play pause", "play or pause"];

/// What is in front, or was a moment ago, if somebody wants it to play. "Play music" is for any.
const PAUSED: [&str; 9] =
    ["song", "track", "video", "movie", "film", "podcast", "episode", "audio", "clip"];
/// Words that begin the rest of a request, and no title: "play the video from the beginning".
const NO_TITLE: [&str; 9] = ["from", "at", "on", "in", "with", "until", "for", "to", "of"];

/// Words that say nothing about which one is meant.
const VAGUE: [&str; 11] = [
    "the",
    "a",
    "an",
    "trailer",
    "playlist",
    "recording",
    "show",
    "series",
    "album",
    "mix",
    "radio",
];

/// What people say if any song will do, and what Dex looks for then.
const ANYTHING: [&str; 16] = [
    "music",
    "some music",
    "a song",
    "some song",
    "some songs",
    "any song",
    "any songs",
    "any music",
    "songs",
    "something",
    "anything",
    "something nice",
    "a video",
    "some video",
    "some videos",
    "a random song",
];
const POPULAR: &str = "popular songs";
/// Words before a title that say nothing about it.
const TITLED: [&str; 12] = [
    "me",
    "us",
    "some",
    "the song",
    "a song called",
    "a song named",
    "a song by",
    "songs by",
    "song",
    "the video",
    "a video of",
    "music by",
];
/// Words that a title has only if they mean something on the screen, or a game.
const NOT_PLAYED: [&str; 31] = [
    "this",
    "that",
    "these",
    "those",
    "it",
    "them",
    "here",
    "there",
    "my",
    "first",
    "second",
    "third",
    "last",
    "next",
    "previous",
    "another",
    "again",
    "selected",
    "current",
    "result",
    "results",
    "game",
    "games",
    "chess",
    "sudoku",
    "wordle",
    "solitaire",
    "click",
    "tell",
    "screen",
    "tab",
];
/// Where a song is. Dex can start one on the first two by itself.
const PLAYERS: [(&str, bool); 9] = [
    ("youtube", true),
    ("youtube music", true),
    ("spotify", false),
    ("apple music", false),
    ("music app", false),
    ("soundcloud", false),
    ("netflix", false),
    ("prime video", false),
    ("vlc", false),
];

/// What can stand before the number of a volume, and after it.
const VOLUME_TO: [&str; 6] = [
    "volume",
    "volume to",
    "set volume to",
    "turn volume to",
    "turn volume up to",
    "turn volume down to",
];
const PERCENT: [&str; 2] = ["percent", "per cent"];

const FAR: [&str; 2] = ["a lot", "far"];
const NEAR: [&str; 4] = ["a bit", "a little", "a little bit", "slightly"];
const MORE: [&str; 6] = ["more", "further", "again", "a page", "one page", "the page"];

/// Returns what `text` asks for, in order, or `None` unless every word of it is clear.
///
/// `installed` are the names of the applications on the computer. The text can be a transcript,
/// so it is untrusted and often a little wrong.
#[must_use]
pub fn read(text: &str, installed: &[String]) -> Option<Vec<Action>> {
    if !has_only_words(text, installed) {
        return None;
    }
    let words = words(without_name(text));
    // "And then open Notes" goes on with something that has been said before.
    let links = ["also", "and", "then"];
    let start = words.iter().position(|word| !links.contains(&word.text.as_str()))?;
    if words.len() > MAX_WORDS {
        return None;
    }
    let mut names: Vec<&str> = installed.iter().map(String::as_str).collect();
    // One application can be in two places.
    names.sort_unstable();
    names.dedup();
    let mut reader = Reader { names, dead_ends: HashSet::new() };
    let actions = reader.commands(&words, start, None)?;
    (!actions.is_empty()).then_some(actions)
}

/// Returns whether `text` is a command that names nothing, such as "play", "volume up" or "undo".
#[must_use]
pub fn is_command(text: &str) -> bool {
    let is_plain = |action: &Action| {
        matches!(
            action,
            Action::Volume { .. }
                | Action::Playback { .. }
                | Action::Hotkey { .. }
                | Action::Scroll { .. }
        )
    };
    read(text, &[]).is_some_and(|actions| actions.iter().all(is_plain))
}

/// Returns whether `actions` may be done before it is certain that the user has said everything.
///
/// Nobody minds an application that opens although more was to follow. A closed window is another
/// matter, and a search would look for the first half only.
#[must_use]
pub fn is_harmless(actions: &[Action]) -> bool {
    actions.iter().all(|action| match action {
        Action::OpenWebsite { address } => !address.has_query(),
        Action::OpenApp { .. }
        | Action::Volume { .. }
        | Action::Playback { .. }
        | Action::Scroll { .. } => true,
        _ => false,
    })
}

/// Returns whether `text` consists of words and ordinary punctuation. Any other sign can mean
/// something, and [`words`] would leave it out: "volume +10", "open ~/Music".
fn has_only_words(text: &str, installed: &[String]) -> bool {
    const PUNCTUATION: &str = ".,;:!?&%'\"-\u{2019}\u{201c}\u{201d}\u{2026}";
    let is_known = |c: char| c.is_alphanumeric() || c.is_whitespace() || PUNCTUATION.contains(c);
    let text = text.to_lowercase().replace("play/pause", "play pause");
    text.chars().all(is_known)
        && text.split_whitespace().all(|part| {
            let part = part.trim_matches(|c: char| ",;:!?\"\u{201c}\u{201d}\u{2026}".contains(c));
            let part = part.trim_end_matches('.');
            // A dot in the middle belongs to an address or the name of a file.
            let is_whole = !part.contains('.')
                || part.strip_suffix(".app").is_some()
                || known_site(&joined(&words(part))).is_some()
                || installed.iter().any(|name| name.to_lowercase() == part);
            is_whole && !part.starts_with('-')
        })
}

struct Reader<'a> {
    names: Vec<&'a str>,
    /// Where nothing fits, so that no text takes long to read.
    dead_ends: HashSet<(usize, Option<Verb>)>,
}

impl Reader<'_> {
    /// Reads everything from the word at `start`. `verb` is the last one before it, which also
    /// counts for what follows: "open Safari, Notes and Mail".
    fn commands(
        &mut self,
        words: &[Word],
        start: usize,
        verb: Option<Verb>,
    ) -> Option<Vec<Action>> {
        if start == words.len() {
            return Some(Vec::new());
        }
        if self.dead_ends.contains(&(start, verb)) {
            return None;
        }
        let is_link = |index: usize| LINKS.contains(&words[index].text.as_str());
        // A name can have an "and" or a dot in it, so the longest one goes first.
        for end in (start + 1..=words.len()).rev() {
            if end < words.len() && !words[end - 1].ends && !is_link(end) {
                continue;
            }
            let Some((action, verb)) = self.command(&joined(&words[start..end]), verb) else {
                continue;
            };
            let next = (end..words.len()).find(|index| !is_link(*index)).unwrap_or(words.len());
            // Whoever ends with an "and" has not said everything.
            if next == words.len() && next > end {
                continue;
            }
            if let Some(rest) = self.commands(words, next, verb) {
                let is_youtube = |address: &WebAddress| address.site() == "youtube.com";
                // Looking for a song opens the page by itself, and one is enough.
                let action = action.filter(|action| {
                    !matches!((action, rest.first()),
                        (Action::OpenWebsite { address }, Some(Action::PlayVideo { .. }))
                            if is_youtube(address))
                });
                return Some(action.into_iter().chain(rest).collect());
            }
        }
        self.dead_ends.insert((start, verb));
        None
    }

    /// Reads one command, and returns the verb for what follows. There is no action in "please".
    fn command(&self, text: &str, before: Option<Verb>) -> Option<(Option<Action>, Option<Verb>)> {
        let text = without_courtesy(text);
        if text.is_empty() {
            return Some((None, before));
        }
        let action = fixed(text).or_else(|| scroll(text)).or_else(|| shortcut(text));
        if action.is_some() {
            return Some((action, None));
        }
        if let Some(wanted) = after(text, "play") {
            return Some((Some(self.play(wanted)?), None));
        }
        let begun = VERBS.iter().filter_map(|(words, verb)| Some((after(text, words)?, *verb)));
        begun
            .chain(before.map(|verb| (text, verb)))
            .find_map(|(name, verb)| Some((Some(self.on(verb, name)?), Some(verb))))
            .or_else(|| {
                // "Google Docs" is a name, and "google cheap flights" is not.
                let is_name = self.on(Verb::Open, text).is_some();
                Some((Some(search(text).filter(|_| !is_name)?), None))
            })
    }

    /// Reads what comes after "play": "Shape of You on YouTube", "some jazz".
    fn play(&self, wanted: &str) -> Option<Action> {
        // "Play the music" goes on with it. "Play music" is for some other.
        let own = after(wanted, "the").or_else(|| after(wanted, "my"));
        if own == Some("music") || PAUSED.contains(&own.unwrap_or(wanted)) {
            return Some(Action::Playback { to: Playback::Play });
        }
        let place = ["on ", "in ", "from "].iter().find_map(|link| {
            let (words, place) = wanted.rsplit_once(link)?;
            let place = after(place, "the").unwrap_or(place);
            PLAYERS.iter().find(|(name, _)| *name == place).map(|(_, can)| (words, *can))
        });
        let (words, can_start) = place.unwrap_or((wanted, true));
        let mut words = words.trim_end();
        if !can_start || wanted.is_empty() {
            return None;
        }
        if words.is_empty() || ANYTHING.contains(&words) {
            return Some(Action::PlayVideo { search: POPULAR.to_owned() });
        }
        while let Some(rest) = TITLED.iter().find_map(|before| after(words, before)) {
            words = rest;
        }
        let all: Vec<&str> = words.split(' ').collect();
        let is_title = !words.is_empty()
            && all.len() <= MAX_SEARCHED
            && !NO_TITLE.contains(&all[0])
            && !all.iter().any(|word| NOT_PLAYED.contains(word))
            && !all.iter().all(|word| VAGUE.contains(word))
            // "Rock and roll" is one, and "jazz and open Notes" is a song and something to do.
            && (1..all.len()).filter(|at| LINKS.contains(&all[at - 1])).all(|at| {
                let rest = all[at..].join(" ");
                let begins = VERBS.iter().any(|(verb, _)| after(&rest, verb).is_some());
                let is_short = all.len() - at <= 2;
                is_short && !begins && !SPOKEN_VERBS.contains(&all[at])
                    && self.command(&rest, None).is_none()
            });
        is_title.then(|| Action::PlayVideo { search: words.to_owned() })
    }

    /// Returns what a verb does to what `name` names.
    fn on(&self, verb: Verb, name: &str) -> Option<Action> {
        if apps::is_any_browser(name) {
            let name = "browser".to_owned();
            return Some(match verb {
                Verb::Quit => Action::QuitApp { name },
                Verb::Open | Verb::GoTo | Verb::Switch => Action::OpenApp { name },
            });
        }
        let (name, kind) = match name.rsplit_once(' ') {
            Some((name, "app" | "application" | "browser")) => (name, Some(Kind::App)),
            Some((name, "website" | "site")) => (name, Some(Kind::Site)),
            _ => (name, None),
        };
        let name = match (after(name, "my"), after(name, "the")) {
            (Some(name), _) => name,
            // "Open the messages" can be about something on the screen.
            (None, Some(name)) => kind.map(|_| name)?,
            (None, None) => name,
        };
        let app = || {
            let index = apps::clear(name, &self.names).filter(|_| kind != Some(Kind::Site))?;
            Some(self.names[index].to_owned())
        };
        let site = || known_site(name).filter(|_| kind != Some(Kind::App));
        let open = |name| Action::OpenApp { name };
        let visit = |address| Action::OpenWebsite { address };
        match verb {
            Verb::Open => app().map(open).or_else(|| site().map(visit)),
            Verb::GoTo => {
                let site = site()?;
                Some(app().map_or_else(|| visit(site), open))
            }
            Verb::Switch => app().map(open),
            // It has no quitting. This is more likely about one of its windows.
            Verb::Quit => {
                app().filter(|name| name != "Finder").map(|name| Action::QuitApp { name })
            }
        }
    }
}

/// What the user says something is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    App,
    Site,
}

/// Returns what follows `words` at the beginning of `text`.
fn after<'a>(text: &'a str, words: &str) -> Option<&'a str> {
    let rest = text.strip_prefix(words)?;
    if rest.is_empty() { Some(rest) } else { rest.strip_prefix(' ') }
}

/// Returns what comes before `words` at the end of `text`.
fn ahead_of<'a>(text: &'a str, words: &str) -> Option<&'a str> {
    let rest = text.strip_suffix(words)?;
    if rest.is_empty() { Some(rest) } else { rest.strip_suffix(' ') }
}

/// Returns a text without the polite words around it.
pub(crate) fn without_courtesy(mut text: &str) -> &str {
    while let Some(rest) = BEFORE
        .iter()
        .find_map(|words| after(text, words))
        .or_else(|| AFTER.iter().find_map(|words| ahead_of(text, words)))
    {
        text = rest;
    }
    text
}

/// Reads a command about sound.
fn fixed(text: &str) -> Option<Action> {
    let words: Vec<&str> = text.split(' ').filter(|word| !ARTICLES.contains(word)).collect();
    let text = words.join(" ");
    let phrases = [
        (LOUDER, Action::Volume { to: Loudness::Up }),
        (QUIETER, Action::Volume { to: Loudness::Down }),
        (MUTE, Action::Volume { to: Loudness::Mute }),
        (UNMUTE, Action::Volume { to: Loudness::Unmute }),
        (PLAY, Action::Playback { to: Playback::Play }),
        (PAUSE, Action::Playback { to: Playback::Pause }),
        (TOGGLE, Action::Playback { to: Playback::Toggle }),
    ];
    let action = phrases.into_iter().find(|(phrases, _)| phrases.contains(&text.as_str()));
    action.map(|(_, action)| action).or_else(|| {
        let number = VOLUME_TO.iter().find_map(|words| {
            let rest = after(&text, words)?;
            PERCENT.iter().find_map(|unit| ahead_of(rest, unit)).unwrap_or(rest).parse().ok()
        });
        let percent = number.filter(|percent| *percent <= 100)?;
        Some(Action::Volume { to: Loudness::Percent(percent) })
    })
}

fn shortcut(text: &str) -> Option<Action> {
    let words: Vec<&str> = text.split(' ').filter(|word| !ARTICLES.contains(word)).collect();
    let text = words.join(" ");
    let (_, modifiers, key) =
        SHORTCUTS.iter().find(|(phrases, ..)| phrases.contains(&text.as_str()))?;
    Some(Action::Hotkey { modifiers: modifiers.to_vec(), key: *key })
}

/// Reads "search Amazon for lamps", "search for lamps on Amazon" and "google lamps".
///
/// "Search for invoices" says nothing about where, so it can be about what is on the screen.
fn search(text: &str) -> Option<Action> {
    let find = |name: &str| {
        let name = after(name, "the").unwrap_or(name);
        SEARCHES.iter().find(|(own, _)| *own == name).map(|(_, page)| *page)
    };
    let begun = ["search for", "search", "look up", "look for", "find"];
    let google = after(text, "google").filter(|words| !words.starts_with("maps"));
    let named = || {
        let rest = begun.iter().find_map(|verb| after(text, verb))?;
        let place_first = after(text, "search")
            .and_then(|rest| rest.split_once(" for "))
            .and_then(|(place, words)| Some((find(place)?, words)));
        place_first.or_else(|| {
            let (words, place) = rest.rsplit_once(" on ").or_else(|| rest.rsplit_once(" in "))?;
            Some((find(place)?, words))
        })
    };
    let (page, words) = match google {
        Some(words) => (find("google")?, after(words, "for").unwrap_or(words)),
        None => named()?,
    };
    let is_clear =
        |word: &str| !word.is_empty() && !NOT_SEARCHED.contains(&word) && !LINKS.contains(&word);
    let count = words.split(' ').count();
    if count > MAX_SEARCHED || !words.split(' ').all(is_clear) {
        return None;
    }
    Some(Action::OpenWebsite { address: WebAddress::search(page, words).ok()? })
}

fn scroll(text: &str) -> Option<Action> {
    let down = |text| after(text, "scroll down").or_else(|| after(text, "page down"));
    let up = |text| after(text, "scroll up").or_else(|| after(text, "page up"));
    let (how_far, direction) = match down(text) {
        Some(how_far) => (how_far, 1),
        None => (up(text)?, -1),
    };
    let lines = match how_far {
        "" => LINES,
        more if MORE.contains(&more) => LINES,
        near if NEAR.contains(&near) => FEW_LINES,
        far if FAR.contains(&far) => MANY_LINES,
        _ => return None,
    };
    Some(Action::Scroll { at: None, lines: direction * lines })
}

/// Finds a well-known website by its name or its address, which can have lost its dots.
fn known_site(name: &str) -> Option<WebAddress> {
    let name: String = name.split(' ').collect();
    let name = name.strip_prefix("www").unwrap_or(&name);
    let (_, address) = SITES.iter().find(|(own, address)| {
        let own = own.replace(' ', "");
        name == own || name.strip_suffix("com") == Some(&own) || name == address.replace('.', "")
    })?;
    WebAddress::parse(address).ok()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn installed() -> Vec<String> {
        [
            "Safari",
            "Notes",
            "Spotify",
            "Google Chrome",
            "Finder",
            "Image Capture",
            "Mail",
            "Messages",
            "Music",
            "System Settings",
            "Rock and Roll",
            "Dex",
            "Safari",
        ]
        .map(str::to_owned)
        .to_vec()
    }

    fn open(name: &str) -> Action {
        Action::OpenApp { name: name.into() }
    }

    fn quit(name: &str) -> Action {
        Action::QuitApp { name: name.into() }
    }

    fn visit(address: &str) -> Action {
        Action::OpenWebsite { address: WebAddress::parse(address).unwrap() }
    }

    const fn volume(to: Loudness) -> Action {
        Action::Volume { to }
    }

    const fn playback(to: Playback) -> Action {
        Action::Playback { to }
    }

    const fn scrolled(lines: i32) -> Action {
        Action::Scroll { at: None, lines }
    }

    fn understood(cases: impl IntoIterator<Item = (&'static str, Vec<Action>)>) {
        for (text, actions) in cases {
            assert_eq!(read(text, &installed()), Some(actions), "{text}");
        }
    }

    #[test]
    fn applications_are_opened_switched_to_and_quit() {
        understood([
            ("Open Safari.", vec![open("Safari")]),
            ("Hey Dex, can you open the Notes app for me, please?", vec![open("Notes")]),
            ("open chrome", vec![open("Google Chrome")]),
            ("open my browser", vec![open("browser")]),
            ("launch settings", vec![open("System Settings")]),
            ("switch to Mail", vec![open("Mail")]),
            ("Quit Spotify", vec![quit("Spotify")]),
            ("close the Notes app", vec![quit("Notes")]),
            ("quit dex", vec![quit("Dex")]),
        ]);
    }

    #[test]
    fn several_are_done_in_the_order_they_are_said() {
        let three = || vec![open("Safari"), open("Notes"), open("Spotify")];
        understood([
            ("open Safari, Notes and Spotify", three()),
            ("Open Safari, Notes, and Spotify.", three()),
            ("open Safari and Notes and then Spotify", three()),
            ("And then open Notes.", vec![open("Notes")]),
            ("Please open Safari. Then open Notes, and Spotify too.", three()),
            ("Open Safari & Notes, open Spotify", three()),
            ("open Rock and Roll and Notes", vec![open("Rock and Roll"), open("Notes")]),
            (
                "Pause the music, quit Spotify and Mail, then open YouTube and scroll down a bit",
                vec![
                    playback(Playback::Pause),
                    quit("Spotify"),
                    quit("Mail"),
                    visit("youtube.com"),
                    scrolled(FEW_LINES),
                ],
            ),
        ]);
    }

    #[test]
    fn well_known_websites_open_unless_there_is_an_application() {
        understood([
            ("open YouTube", vec![visit("youtube.com")]),
            ("go to youtube.com", vec![visit("youtube.com")]),
            ("Go to www.github.com please", vec![visit("github.com")]),
            ("open stack overflow", vec![visit("stackoverflow.com")]),
            (
                "open Gmail and Google Maps",
                vec![visit("mail.google.com"), visit("maps.google.com")],
            ),
            ("open spotify", vec![open("Spotify")]),
            ("open the Spotify website", vec![visit("open.spotify.com")]),
        ]);
        for (name, address) in SITES {
            assert_eq!(known_site(name), WebAddress::parse(address).ok(), "{name}");
            assert!(known_site(name).is_some(), "{name}");
        }
    }

    #[test]
    fn searches_open_their_results() {
        let youtube =
            |words: &str| visit(&format!("https://www.youtube.com/results?search_query={words}"));
        let google = |words: &str| visit(&format!("https://www.google.com/search?q={words}"));
        understood([
            ("Search YouTube for lofi music", vec![youtube("lofi+music")]),
            ("Can you search for lofi music on YouTube, please?", vec![youtube("lofi+music")]),
            ("Hey Dex, google cheap flights to Rome", vec![google("cheap+flights+to+rome")]),
            ("search the web for caf\u{e9}s in Rome", vec![google("caf%C3%A9s+in+rome")]),
            (
                "look up Mount Everest on Wikipedia",
                vec![visit("https://en.wikipedia.org/w/index.php?search=mount+everest")],
            ),
            ("open Notes and search YouTube for lofi", vec![open("Notes"), youtube("lofi")]),
            ("search YouTube for lofi and open Notes", vec![youtube("lofi"), open("Notes")]),
            ("open Notes and Google Chrome", vec![open("Notes"), open("Google Chrome")]),
            (
                "open Gmail and Google Docs",
                vec![visit("mail.google.com"), visit("docs.google.com")],
            ),
        ]);
        for text in [
            "search for invoices",
            "search",
            "google",
            "google it",
            "google chrome",
            "google docs",
            "google maps",
            "search YouTube",
            "search YouTube for",
            "search YouTube for this song",
            "search YouTube for lofi and play the first one",
            "search YouTube for drum and bass",
            "search evil.example for lofi",
            "search Mail for the invoice",
        ] {
            let found = read(text, &installed());
            assert!(!matches!(found.as_deref(), Some([Action::OpenWebsite { .. }])), "{text}");
        }
    }

    #[test]
    fn well_known_shortcuts_need_no_model() {
        let key = |modifiers: &[Modifier], key| Action::Hotkey { modifiers: modifiers.into(), key };
        understood([
            ("New tab", vec![key(&[Modifier::Primary], Key::Char('t'))]),
            ("open a new tab please", vec![key(&[Modifier::Primary], Key::Char('t'))]),
            ("undo that", vec![key(&[Modifier::Primary], Key::Char('z'))]),
            ("Press enter.", vec![key(&[], Key::Enter)]),
            ("go back to Mail", vec![open("Mail")]),
        ]);
        for text in ["copy the link", "press the red button", "close all tabs", "save"] {
            assert_eq!(read(text, &installed()), None, "{text}");
        }
    }

    #[test]
    fn only_what_harms_nobody_may_come_early() {
        let is_harmless = |text| is_harmless(&read(text, &installed()).unwrap());
        for text in ["open Notes and Safari", "go to github.com", "mute", "pause", "scroll down"] {
            assert!(is_harmless(text), "{text}");
        }
        for text in ["quit Notes", "close the tab", "undo", "search YouTube for lofi"] {
            assert!(!is_harmless(text), "{text}");
        }
        assert!(!is_harmless("open Notes and quit Mail"), "one is enough");
    }

    #[test]
    fn sound_and_scrolling_need_no_name() {
        understood([
            ("Volume up", vec![volume(Loudness::Up)]),
            ("turn the volume down", vec![volume(Loudness::Down)]),
            ("Set the volume to 40%.", vec![volume(Loudness::Percent(40))]),
            ("volume 100 percent", vec![volume(Loudness::Percent(100))]),
            ("mute", vec![volume(Loudness::Mute)]),
            ("Unmute my Mac", vec![volume(Loudness::Unmute)]),
            ("play", vec![playback(Playback::Play)]),
            ("Play/pause", vec![playback(Playback::Toggle)]),
            ("Stop the music.", vec![playback(Playback::Pause)]),
            ("scroll down", vec![scrolled(LINES)]),
            ("scroll up a lot", vec![scrolled(-MANY_LINES)]),
            ("page down", vec![scrolled(LINES)]),
        ]);
    }

    #[test]
    fn songs_and_videos_are_looked_for_and_started() {
        let play = |search: &str| Action::PlayVideo { search: search.into() };
        understood([
            ("Play Shape of You", vec![play("shape of you")]),
            (
                "Hey Dex, play Shape of You by Ed Sheeran on YouTube.",
                vec![play("shape of you by ed sheeran")],
            ),
            ("open YouTube and play Shape of You", vec![play("shape of you")]),
            ("Open YouTube and play some song.", vec![play(POPULAR)]),
            ("play some music", vec![play(POPULAR)]),
            ("play on YouTube", vec![play(POPULAR)]),
            ("play me some jazz", vec![play("jazz")]),
            ("play a song called Halo please", vec![play("halo")]),
            ("play songs by Arijit Singh on YouTube Music", vec![play("arijit singh")]),
            ("play rock and roll", vec![play("rock and roll")]),
            ("play One Dance", vec![play("one dance")]),
            ("play the Oppenheimer trailer", vec![play("the oppenheimer trailer")]),
            ("play Beauty and the Beast", vec![play("beauty and the beast")]),
            ("play lofi and open Notes", vec![play("lofi"), open("Notes")]),
            (
                "open Notes and play lofi beats and volume 40",
                vec![open("Notes"), play("lofi beats"), volume(Loudness::Percent(40))],
            ),
            ("play the music", vec![playback(Playback::Play)]),
            ("play the video", vec![playback(Playback::Play)]),
            ("play video", vec![playback(Playback::Play)]),
            ("play the movie", vec![playback(Playback::Play)]),
            ("play my podcast", vec![playback(Playback::Play)]),
        ]);
        for text in [
            "play this",
            "play it again",
            "play the first one",
            "play the next song",
            "play my playlist",
            "play the playlist",
            "play the trailer",
            "play the song from the beginning",
            "play the video at double speed",
            "play the top result",
            "play the selected video",
            "play it cool",
            "play a game",
            "play chess with me",
            "play halo on Spotify",
            "play halo in the living room and dim the lights",
            "play lofi and write a poem",
            "play lofi and turn off the lights",
            "search YouTube for lofi and play the first one",
        ] {
            let found = read(text, &installed());
            let plays = |action: &Action| matches!(action, Action::PlayVideo { .. });
            assert!(!found.iter().flatten().any(plays), "{text}: {found:?}");
        }
        assert!(!is_harmless(&[play("shape")]), "the rest of the title may still come");
    }

    #[test]
    fn one_unclear_word_leaves_all_of_it_to_the_model() {
        for text in [
            "",
            "please",
            "open Notes and write a poem",
            "open Safari, Notes and Photoshop",
            "open Safari and",
            "open Safari or Notes",
            "don't open Safari",
            "open Safari in five minutes",
            "how do I open Safari?",
            "open",
            "open it",
            "open the app",
            "open the messages",
            "open the image",
            "go to messages",
            "go to settings",
            "switch to YouTube",
            "open evil.example",
            "open youtube.com.evil.example",
            "open Safari with the page about cats",
            "quit",
            "quit everything",
            "quit YouTube",
            "close the window",
            "close Finder",
            "mute my microphone",
            "volume 400",
            "volume -5",
            "open Notes (and write a poem)",
            "volume +10",
            "volume \u{2212}10",
            "volume < 40",
            "open ~/Music",
            "open @notes",
            "open github.com/notes",
            "open mail.github.com",
            "open notes.txt",
            "open .mail",
            "set the volume to something nice",
            "turn it up",
            "pause for a moment",
            "scroll",
            "scroll down to the comments",
            "stop",
        ] {
            assert_eq!(read(text, &installed()), None, "{text}");
        }
        assert_eq!(read("open Safari", &[]), None, "nobody knows what is installed");
    }

    #[test]
    fn a_long_request_is_read_quickly() {
        let long = ["mail and"; 19].join(" ");
        let start = std::time::Instant::now();
        assert_eq!(read(&format!("open {long} nothing"), &installed()), None);
        assert_eq!(read(&"open mail ".repeat(5_000), &installed()), None);
        assert!(start.elapsed().as_secs() < 2, "{:?}", start.elapsed());
    }

    proptest! {
        #[test]
        fn any_text_can_be_read(text in "\\PC{0,60}") {
            let _ = read(&text, &installed());
        }

        #[test]
        fn nothing_is_left_out(
            words in prop::collection::vec("[a-z]{1,8}|open|and|mail|notes|scroll|up|,", 1..9),
        ) {
            let text = words.join(" ");
            let known = |word: &str| {
                ["open", "and", "mail", "notes", "scroll", "up", "play", "pause", "mute", "quit",
                 "please", "now", "just", "ok", "then", "also", "plus", "too", "undo", "paste",
                 "copy", "reload", "refresh", ","].contains(&word)
            };
            if read(&text, &installed()).is_some() && !words.iter().any(|word| word == "play") {
                for word in words {
                    // A word that means nothing here is never skipped in silence.
                    prop_assert!(known(&word) || installed().iter().any(|name| {
                        name.to_lowercase().split(' ').any(|part| part == word)
                    }) || SITES.iter().any(|(site, _)| site.contains(&word))
                        || ["launch", "exit", "close", "thanks", "louder", "quieter", "resume",
                            "unmute", "unpause", "settings", "browser", "my", "okay", "alright",
                            "page", "down"].contains(&word.as_str()), "{text}: {word}");
                }
            }
        }
    }
}
