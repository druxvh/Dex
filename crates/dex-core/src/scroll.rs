//! Scrolling that goes on by itself, so that the user can lean back.
//!
//! A page glides along, at a pace that the user can change with a word. A feed of short videos goes on
//! whenever one of them is over.

use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use url::Url;

use crate::attention::{Word, words};

/// What the user wants to happen with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema, TS)]
#[serde(rename_all = "snake_case")]
pub enum Scrolling {
    /// Begin. In a feed, the next video comes at once, and from then on each after the one before.
    Go,
    /// The same, but in a feed the current video first plays to its end.
    Keep,
    /// Go on at a slow pace.
    Slow,
    /// Go on at a fast pace.
    Fast,
    /// Go on much faster, so that nobody has to ask twice to see it.
    Faster,
    /// Go on at half the pace.
    Slower,
    /// Turn back. In a feed, the video before comes again.
    Back,
    /// Go forward again.
    Forward,
    /// The next video of a feed, now.
    Next,
    /// The one before it. Means nothing for a page.
    Previous,
    /// Stay here.
    Stop,
}

impl fmt::Display for Scrolling {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Go | Self::Keep | Self::Forward => "Keep scrolling",
            Self::Slow => "Scroll slowly",
            Self::Fast => "Scroll fast",
            Self::Faster => "Scroll faster",
            Self::Slower => "Scroll slower",
            Self::Back => "Scroll back",
            Self::Next => "Go to the next video",
            Self::Previous => "Go to the previous video",
            Self::Stop => "Stop scrolling",
        })
    }
}

/// What goes on by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Motion {
    /// A page glides.
    Page {
        /// Points per second. Less than 0 goes back.
        speed: i16,
    },
    /// The next video of a feed comes whenever one is over.
    Feed,
}

/// Paces, in points per second. A screen has 60 or 120 pictures a second, and with these every one or
/// every few of them moves by the same, so nothing stutters. Each is twice the one before: less than
/// that is hard to see.
const PACES: [i16; 7] = [15, 30, 60, 120, 240, 480, 960];
/// Where to begin with something to read: a line of text in about a second.
const CALM: usize = 1;
/// Where to begin with posts, which are looked at more than read: one of them in about five seconds.
/// "Faster" leads here at least, because everything below is for reading.
const BRISK: usize = 3;
const FAST: usize = 4;

/// How a page glides. The pace that somebody likes is remembered while Dex runs, one for what they read
/// and one for posts: who rushes through those does not want to read like that.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Glide {
    reading: usize,
    browsing: usize,
    browses: bool,
    is_back: bool,
    is_on: bool,
}

impl Default for Glide {
    fn default() -> Self {
        Self { reading: CALM, browsing: BRISK, browses: false, is_back: false, is_on: false }
    }
}

impl Glide {
    /// Takes the pace for posts from now on, or the one for something to read.
    pub const fn browse(&mut self, browses: bool) {
        self.browses = browses;
    }

    const fn pace(&self) -> usize {
        if self.browses { self.browsing } else { self.reading }
    }

    const fn set_pace(&mut self, pace: usize) {
        *(if self.browses { &mut self.browsing } else { &mut self.reading }) = pace;
    }

    /// Changes it. Returns `false` if that means nothing for a page.
    pub fn change(&mut self, to: Scrolling) -> bool {
        let was_on = std::mem::replace(&mut self.is_on, true);
        // Whoever begins again wants to go on from there.
        self.is_back &= was_on;
        let pace = self.pace();
        match to {
            Scrolling::Go | Scrolling::Keep => {}
            Scrolling::Slow => self.set_pace(if self.browses { BRISK - 1 } else { CALM - 1 }),
            Scrolling::Fast => self.set_pace(FAST.max(pace)),
            Scrolling::Faster => self.set_pace((pace + 1).clamp(BRISK, PACES.len() - 1)),
            Scrolling::Slower => self.set_pace(pace.saturating_sub(1)),
            Scrolling::Back => self.is_back = true,
            Scrolling::Forward => self.is_back = false,
            Scrolling::Stop => self.is_on = false,
            Scrolling::Next | Scrolling::Previous => {
                self.is_on = was_on;
                return false;
            }
        }
        true
    }

    /// Goes on in the direction of a speed that it had a moment ago.
    pub const fn resume(&mut self, speed: i16) {
        (self.is_on, self.is_back) = (true, speed < 0);
    }

    /// Returns the points per second. Less than 0 goes back, and 0 stands still.
    #[must_use]
    pub const fn speed(&self) -> i16 {
        match (self.is_on, self.is_back) {
            (false, _) => 0,
            (true, false) => PACES[self.pace()],
            (true, true) => -PACES[self.pace()],
        }
    }
}

/// Words that change nothing here: "scroll this page for me a bit faster, please".
const EMPTY: [&str; 30] = [
    "a", "an", "the", "my", "this", "that", "it", "bit", "little", "much", "even", "very",
    "really", "some", "just", "for", "me", "please", "now", "screen", "page", "article", "feed",
    "can", "you", "could", "would", "okay", "ok", "still",
];
/// Longer requests are about something else.
const MAX_WORDS: usize = 14;
/// What a feed consists of.
const VIDEOS: [&str; 7] = ["reel", "reels", "short", "shorts", "video", "clip", "one"];

/// What can be said at any time.
const ALWAYS: &[(Scrolling, &[&str])] = &[
    (
        Scrolling::Go,
        &["scroll", "start scrolling", "begin scrolling", "scroll through", "scroll on"],
    ),
    (
        Scrolling::Keep,
        &[
            "endless scroll",
            "endless scrolling",
            "scroll endlessly",
            "endlessly scroll",
            "start endless scroll",
            "start endless scrolling",
            // This is how speech recognition may write it down.
            "and less scroll",
            "and less scrolling",
            "end less scroll",
            "in less scroll",
            "auto scroll",
            "auto scrolling",
            "autoscroll",
            "autoscrolling",
            "start auto scroll",
            "start auto scrolling",
            "start autoscroll",
            "turn on auto scroll",
            "automatic scroll",
            "automatic scrolling",
            "scroll automatically",
            "automatically scroll",
            "infinite scroll",
            "infinite scrolling",
            "scroll infinitely",
            "scroll forever",
            "scroll nonstop",
            "scroll continuously",
            "continuous scroll",
            "continuous scrolling",
            "scroll by yourself",
            "scroll by itself",
            "keep scrolling",
            "keep on scrolling",
            "keep scrolling by yourself",
            "continue scrolling",
            "go on scrolling",
            "resume scrolling",
        ],
    ),
    (
        Scrolling::Slow,
        &[
            "scroll slowly",
            "scroll slow",
            "slow scroll",
            "slowly scroll",
            "scroll slowly and slowly",
            "scroll down slowly",
            "start scrolling slowly",
            "keep scrolling slowly",
        ],
    ),
    (
        Scrolling::Fast,
        &[
            "scroll fast",
            "scroll quickly",
            "fast scroll",
            "scroll down fast",
            "scroll down quickly",
            "start scrolling fast",
            "keep scrolling fast",
        ],
    ),
    (
        Scrolling::Faster,
        &[
            "scroll faster",
            "scroll quicker",
            "scroll more quickly",
            "scroll more faster",
            "scroll way faster",
            "scroll lot faster",
            "faster scroll",
            "faster scrolling",
            "speed up scrolling",
            "speed scrolling up",
            "make scroll faster",
            "increase scroll speed",
            "increase scrolling speed",
        ],
    ),
    (
        Scrolling::Slower,
        &[
            "scroll slower",
            "scroll more slowly",
            "slower scroll",
            "slower scrolling",
            "slow down scrolling",
            "slow scrolling down",
            "make scroll slower",
            "decrease scroll speed",
            "reduce scroll speed",
            "reduce scrolling speed",
        ],
    ),
    (
        Scrolling::Back,
        &[
            "scroll back",
            "scroll back up",
            "scroll backward",
            "scroll backwards",
            "scroll upwards",
            "scroll other way",
            "scroll in other direction",
        ],
    ),
    (Scrolling::Forward, &["scroll forward", "scroll forwards", "scroll downwards"]),
    (
        Scrolling::Stop,
        &[
            "stop scrolling",
            "stop scroll",
            "stop auto scroll",
            "stop auto scrolling",
            "stop autoscroll",
            "stop endless scroll",
            "stop endless scrolling",
            "turn off auto scroll",
            "pause scrolling",
            "end scrolling",
            "dont scroll",
            "no more scrolling",
        ],
    ),
];
/// What is enough while something scrolls.
const MEANWHILE: &[(Scrolling, &[&str])] = &[
    (
        Scrolling::Keep,
        &["go on", "continue", "resume", "keep going", "go ahead", "carry on", "scroll again"],
    ),
    (Scrolling::Slow, &["slow", "slowly", "go slow", "go slowly", "slowly and slowly"]),
    (Scrolling::Fast, &["fast", "go fast", "quickly"]),
    (
        Scrolling::Faster,
        &[
            "faster",
            "go faster",
            "more faster",
            "way faster",
            "lot faster",
            "make faster",
            "faster faster",
            "faster faster faster",
            "quicker",
            "speed up",
            "more speed",
            "increase speed",
            "increase pace",
            "too slow",
            "thats too slow",
            "its too slow",
            "its slow",
            "hurry up",
            // What speech recognition makes of it now and then.
            "fasten",
        ],
    ),
    (
        Scrolling::Slower,
        &[
            "slower",
            "go slower",
            "more slowly",
            "slow down",
            "reduce speed",
            "decrease speed",
            "too fast",
            "thats too fast",
            "its too fast",
            "not so fast",
        ],
    ),
    (
        Scrolling::Back,
        &[
            "back",
            "go back",
            "back up",
            "go back up",
            "up",
            "go up",
            "scroll up",
            "backwards",
            "other way",
            "other direction",
        ],
    ),
    (Scrolling::Forward, &["down", "go down", "scroll down", "forward", "forwards"]),
    (
        Scrolling::Stop,
        &["stop", "stop here", "stop there", "wait", "hold on", "enough", "thats enough", "halt"],
    ),
];

/// Returns what `text` asks for, if it is about nothing but scrolling.
///
/// While something scrolls already, `meanwhile` tells what, and a word is enough: "faster", "back".
#[must_use]
pub fn read(text: &str, meanwhile: Option<Motion>) -> Option<Scrolling> {
    let all = words(crate::attention::without_name(text));
    if all.is_empty() || all.len() > MAX_WORDS {
        return None;
    }
    let all: Vec<&str> = all.iter().map(|word: &Word| word.text.as_str()).collect();
    // "Can you scroll, please?"
    let said: Vec<&str> = all.iter().copied().filter(|word| !EMPTY.contains(word)).collect();
    let find = |list: &[(Scrolling, &[&str])]| {
        let said = said.join(" ");
        list.iter().find(|(_, phrases)| phrases.contains(&said.as_str())).map(|(to, _)| *to)
    };
    find(ALWAYS).or_else(|| in_a_feed(&said, meanwhile)).or_else(|| {
        meanwhile?;
        find(MEANWHILE)
    })
}

/// The same a moment after it was over. A word is still enough for more of it: "go on", "faster".
/// "Go back" is about the page again.
#[must_use]
pub fn read_again(text: &str, last: Motion) -> Option<Scrolling> {
    let asks_for_more = |to: &Scrolling| {
        matches!(
            to,
            Scrolling::Go
                | Scrolling::Keep
                | Scrolling::Slow
                | Scrolling::Fast
                | Scrolling::Faster
                | Scrolling::Slower
        )
    };
    read(text, None).or_else(|| read(text, Some(last)).filter(asks_for_more))
}

/// Reads what is only about videos that follow each other: "next reel", "skip this one".
fn in_a_feed(said: &[&str], meanwhile: Option<Motion>) -> Option<Scrolling> {
    let is_feed = meanwhile == Some(Motion::Feed);
    let (which, rest) = match said {
        ["go" | "back" | "scroll" | "skip", "to", rest @ ..]
        | ["go" | "scroll", "back", "to", rest @ ..]
        | ["show", rest @ ..] => (rest.first()?, &rest[1..]),
        // "Scroll reels", "scroll through shorts".
        ["scroll", "through", video] | ["scroll", video] if VIDEOS[..4].contains(video) => {
            return Some(Scrolling::Go);
        }
        ["skip", rest @ ..] => {
            let is_video = matches!(rest, [video] if VIDEOS.contains(video));
            return (is_video || (is_feed && rest.is_empty())).then_some(Scrolling::Next);
        }
        [which, rest @ ..] => (which, rest),
        [] => return None,
    };
    let to = match *which {
        "next" => Scrolling::Next,
        "previous" | "last" => Scrolling::Previous,
        _ => return None,
    };
    let is_clear = match rest {
        [] => is_feed,
        // "Next one" can be about anything, unless there is a feed.
        ["one"] => is_feed || said[0] == "scroll",
        [video] => VIDEOS.contains(video),
        _ => false,
    };
    is_clear.then_some(to)
}

/// Returns whether there are posts at an address, one after the other, and not something to read.
#[must_use]
pub fn has_posts(address: &str) -> bool {
    const SITES: [&str; 15] = [
        "linkedin.com",
        "x.com",
        "twitter.com",
        "instagram.com",
        "facebook.com",
        "threads.com",
        "threads.net",
        "reddit.com",
        "pinterest.com",
        "bsky.app",
        "tumblr.com",
        "youtube.com",
        "tiktok.com",
        "snapchat.com",
        "9gag.com",
    ];
    /// Articles and long threads on the same sites.
    const TO_READ: [&str; 3] = ["pulse", "comments", "article"];
    let Some(url) = Url::parse(address).ok().filter(|url| url.scheme() == "https") else {
        return false;
    };
    let host = url.host_str().unwrap_or_default();
    let is_at = |site: &&str| {
        host.strip_suffix(*site).is_some_and(|sub| sub.is_empty() || sub.ends_with('.'))
    };
    SITES.iter().any(is_at) && !url.path().split('/').any(|part| TO_READ.contains(&part))
}

/// A website that shows one short video after the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Feed {
    /// Shorts.
    YouTube,
    /// Reels.
    Instagram,
    /// Reels as well.
    Facebook,
    /// All of it.
    TikTok,
    /// Spotlight.
    Snapchat,
}

impl Feed {
    /// Returns which feed is at an address, if any.
    #[must_use]
    pub fn at(address: &str) -> Option<Self> {
        let url = Url::parse(address).ok().filter(|url| url.scheme() == "https")?;
        let host = url.host_str()?;
        let site = ["www.", "m.", "web."].iter().find_map(|sub| host.strip_prefix(sub));
        let path: Vec<&str> = url.path().split('/').filter(|part| !part.is_empty()).collect();
        match (site.unwrap_or(host), &path[..]) {
            ("youtube.com", ["shorts", ..]) => Some(Self::YouTube),
            ("instagram.com", ["reels", "audio" | "trending" | "create", ..]) => None,
            ("instagram.com", ["reels" | "reel", ..] | [_, "reel", ..]) => Some(Self::Instagram),
            ("facebook.com", ["reel" | "reels", ..]) => Some(Self::Facebook),
            ("tiktok.com", [] | ["foryou" | "following" | "friends"] | [_, "video", _]) => {
                Some(Self::TikTok)
            }
            ("tiktok.com", [_, "foryou" | "following" | "friends"]) => Some(Self::TikTok),
            (
                "snapchat.com",
                ["spotlight", ..] | [_, "spotlight", ..] | [_, _, "spotlight", ..],
            ) => Some(Self::Snapchat),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const PAGE: Option<Motion> = Some(Motion::Page { speed: 30 });
    const FEED: Option<Motion> = Some(Motion::Feed);

    #[test]
    fn knows_what_everybody_would_say() {
        for (text, to) in [
            ("Scroll", Scrolling::Go),
            ("Hey Dex, scroll this page for me, please", Scrolling::Go),
            ("scroll through reels", Scrolling::Go),
            ("Endless scroll!", Scrolling::Keep),
            ("auto-scroll", Scrolling::Keep),
            ("Can you keep scrolling?", Scrolling::Keep),
            ("scroll slowly", Scrolling::Slow),
            ("Scroll the page very slowly", Scrolling::Slow),
            ("scroll fast", Scrolling::Fast),
            ("Scroll a bit faster", Scrolling::Faster),
            ("scroll slower please", Scrolling::Slower),
            ("scroll back", Scrolling::Back),
            ("previous reel", Scrolling::Previous),
            ("Go back to the previous video", Scrolling::Previous),
            ("next reel", Scrolling::Next),
            ("scroll to the next one", Scrolling::Next),
            ("Skip this reel", Scrolling::Next),
            ("Dex, stop scrolling", Scrolling::Stop),
        ] {
            assert_eq!(read(text, None), Some(to), "{text}");
            assert_eq!(read(text, PAGE), Some(to), "{text}");
        }
    }

    #[test]
    fn a_moment_later_only_more_of_it_needs_nothing_else() {
        for last in [Motion::Page { speed: 30 }, Motion::Feed] {
            for (text, to) in [
                ("go on", Some(Scrolling::Keep)),
                ("faster", Some(Scrolling::Faster)),
                ("scroll back", Some(Scrolling::Back)),
                ("go back", None),
                ("up", None),
                ("next", None),
                ("stop", None),
            ] {
                assert_eq!(read_again(text, last), to, "{text}");
            }
        }
    }

    #[test]
    fn another_video_means_nothing_for_a_page() {
        let mut glide = Glide::default();
        for to in [Scrolling::Next, Scrolling::Previous] {
            assert!(!glide.change(to) && glide.speed() == 0, "{to}");
        }
        glide.resume(-60);
        assert!(glide.change(Scrolling::Slower));
        assert!(glide.speed() < 0, "it still goes back");
    }

    #[test]
    fn a_word_is_enough_while_something_scrolls() {
        for (text, to) in [
            ("Faster.", Scrolling::Faster),
            ("a little faster", Scrolling::Faster),
            ("much faster", Scrolling::Faster),
            ("Way faster!", Scrolling::Faster),
            ("a lot faster", Scrolling::Faster),
            ("make it faster", Scrolling::Faster),
            ("it's still too slow", Scrolling::Faster),
            ("Faster, faster!", Scrolling::Faster),
            ("That's too fast!", Scrolling::Slower),
            ("slow down", Scrolling::Slower),
            ("Slowly", Scrolling::Slow),
            ("go back", Scrolling::Back),
            ("scroll up", Scrolling::Back),
            ("scroll down", Scrolling::Forward),
            ("Stop.", Scrolling::Stop),
            ("that's enough", Scrolling::Stop),
            ("go on", Scrolling::Keep),
        ] {
            assert_eq!(read(text, PAGE), Some(to), "{text}");
            assert_eq!(read(text, None), None, "{text}");
        }
        for (text, to) in [
            ("next", Scrolling::Next),
            ("Next one, please", Scrolling::Next),
            ("skip", Scrolling::Next),
            ("previous", Scrolling::Previous),
            ("back", Scrolling::Back),
        ] {
            assert_eq!(read(text, FEED), Some(to), "{text}");
            assert_eq!(read(text, None), None, "{text}");
        }
        assert_eq!(read("next", PAGE), None, "a page has no next one");
    }

    #[test]
    fn leaves_everything_else_alone() {
        for text in [
            "",
            "Dex",
            "scroll down",
            "scroll to the comments",
            "scroll to the top",
            "scroll down until you see the price",
            "faster internet",
            "go back to work",
            "open the next page",
            "next week",
            "next meeting",
            "who is the fastest runner",
            "back up my files",
            "play the next song",
            "stop the music",
            "slow cooker recipes",
            "skip the intro",
            "the last one",
        ] {
            assert_eq!(read(text, None), None, "{text}");
        }
        for text in
            ["back up my files", "go up to the title", "what is that", "next week", "open it"]
        {
            assert_eq!(read(text, PAGE), None, "{text}");
            assert_eq!(read(text, FEED), None, "{text}");
        }
    }

    #[test]
    fn a_page_glides_as_the_user_likes_it() {
        let mut glide = Glide::default();
        let mut after = |to| {
            assert!(glide.change(to));
            glide.speed()
        };
        assert_eq!(after(Scrolling::Go), 30);
        assert_eq!(after(Scrolling::Faster), 120, "nobody has to look twice to see that");
        assert_eq!(after(Scrolling::Back), -120);
        assert_eq!(after(Scrolling::Slower), -60);
        assert_eq!(after(Scrolling::Slower), -30);
        assert_eq!(after(Scrolling::Stop), 0);
        assert_eq!(after(Scrolling::Keep), 30, "forward again, and as slow as they wanted it");
        assert_eq!(after(Scrolling::Fast), 240);
        assert_eq!(after(Scrolling::Forward), 240);
        assert_eq!(after(Scrolling::Faster), 480);
        assert_eq!(after(Scrolling::Fast), 480, "that is no reason to slow down");
        assert_eq!(after(Scrolling::Faster), 960);
        assert_eq!(after(Scrolling::Faster), 960, "nobody sees anything beyond that");
        assert_eq!(after(Scrolling::Slow), 15);
        assert!(!glide.change(Scrolling::Next));
        assert_eq!(glide.speed(), 15, "that means nothing for a page");
    }

    #[test]
    fn faster_is_always_twice_as_fast_at_least() {
        for browses in [false, true] {
            let mut glide = Glide::default();
            glide.browse(browses);
            assert!(glide.change(Scrolling::Slow));
            while glide.speed() < PACES[PACES.len() - 1] {
                let before = glide.speed();
                assert!(glide.change(Scrolling::Faster));
                assert!(glide.speed() >= 2 * before && glide.speed() >= 120, "{before}");
            }
        }
    }

    #[test]
    fn posts_begin_faster_and_have_a_pace_of_their_own() {
        let mut glide = Glide::default();
        let mut after = |browses, to| {
            glide.browse(browses);
            assert!(glide.change(to));
            glide.speed()
        };
        assert_eq!(after(true, Scrolling::Go), 120);
        assert_eq!(after(true, Scrolling::Faster), 240);
        assert_eq!(after(true, Scrolling::Faster), 480);
        assert_eq!(after(false, Scrolling::Go), 30, "nobody can read at the other one");
        assert_eq!(after(true, Scrolling::Go), 480, "it remembers that");
        assert_eq!(after(true, Scrolling::Slow), 60);
    }

    #[test]
    fn knows_where_there_are_posts() {
        for address in [
            "https://www.linkedin.com/feed/",
            "https://x.com/home",
            "https://old.reddit.com/r/rust/",
            "https://www.instagram.com/",
            "https://www.youtube.com/",
        ] {
            assert!(has_posts(address), "{address}");
        }
        for address in [
            "https://www.linkedin.com/pulse/how-to-write",
            "https://www.reddit.com/r/rust/comments/1abc/a_long_story/",
            "https://en.wikipedia.org/wiki/LinkedIn",
            "https://netflix.com/",
            "https://notlinkedin.com/feed",
            "https://linkedin.com.example.org/feed",
            "http://x.com/home",
            "",
        ] {
            assert!(!has_posts(address), "{address}");
        }
    }

    #[test]
    fn every_pace_is_even_on_every_screen() {
        for speed in PACES {
            assert!(60 % speed == 0 || speed % 60 == 0 || 120 % speed == 0, "{speed}");
        }
        assert!(PACES.is_sorted() && CALM < BRISK && BRISK < FAST);
    }

    #[test]
    fn knows_the_feeds() {
        for (address, feed) in [
            ("https://www.youtube.com/shorts/abc", Some(Feed::YouTube)),
            ("https://m.youtube.com/shorts/abc", Some(Feed::YouTube)),
            ("https://www.instagram.com/reels/", Some(Feed::Instagram)),
            ("https://www.instagram.com/reels/C5R/", Some(Feed::Instagram)),
            ("https://www.instagram.com/anna/reel/C5R/", Some(Feed::Instagram)),
            ("https://www.facebook.com/reel/1169743615295284", Some(Feed::Facebook)),
            ("https://www.tiktok.com/", Some(Feed::TikTok)),
            ("https://www.tiktok.com/@anna/video/7", Some(Feed::TikTok)),
            ("https://www.snapchat.com/@anna/spotlight/7", Some(Feed::Snapchat)),
            ("https://www.youtube.com/watch?v=abc", None),
            ("https://www.instagram.com/", None),
            ("https://www.instagram.com/reels/audio/1/", None),
            ("https://www.instagram.com/direct/inbox/", None),
            ("https://evil.example/shorts/abc", None),
            ("https://youtube.com.evil.example/shorts/abc", None),
            ("http://www.youtube.com/shorts/abc", None),
            ("", None),
        ] {
            assert_eq!(Feed::at(address), feed, "{address}");
        }
    }

    proptest! {
        #[test]
        fn anything_can_be_read(text in "\\PC{0,60}") {
            let _ = (read(&text, None), read(&text, PAGE), read(&text, FEED), Feed::at(&text));
        }
    }
}
