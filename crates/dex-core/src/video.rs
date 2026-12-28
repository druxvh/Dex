//! Finds the video that somebody wants to see or hear among the results of a search.
//!
//! Everything on that page is untrusted: advertisers write there as well, and pay to be first. So
//! nothing on it is opened as it is found. What counts is the name of the site, the path, and the
//! identifier of a video, which cannot lead anywhere else.

use url::Url;

use crate::web::{NotAWebsite, WebAddress};

/// Where a search begins. The last part is YouTube's own filter for videos, which leaves out
/// channels, playlists and short clips.
const RESULTS: &str = "https://www.youtube.com/results?search_query=";
const ONLY_VIDEOS: &str = "&sp=EgIQAQ%253D%253D";
/// Letters and digits in the identifier of a video.
const ID_LENGTH: usize = 11;
/// What the title of a result is called in the page. Buttons and advertisements are not.
const TITLE: &str = "video-title";

/// A link as the browser describes it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Link {
    /// Where it leads.
    pub address: String,
    /// What it says.
    pub name: String,
    /// What it is called in the page.
    pub id: String,
}

/// A video on YouTube.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Video(String);

impl Video {
    /// Returns the video that an address leads to, or `None` if it is anything else.
    #[must_use]
    pub fn at(address: &str) -> Option<Self> {
        let url = on_youtube(address)?;
        let (_, id) = url.query_pairs().find(|(name, _)| name == "v")?;
        let is_id = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_');
        (url.path() == "/watch" && id.len() == ID_LENGTH && id.bytes().all(is_id))
            .then(|| Self(id.into_owned()))
    }

    /// Returns the address of the video and of nothing else, such as the list it was found in.
    ///
    /// # Errors
    ///
    /// Never, as long as identifiers are short.
    pub fn address(&self) -> Result<WebAddress, NotAWebsite> {
        WebAddress::parse(&format!("https://www.youtube.com/watch?v={}", self.0))
    }
}

fn on_youtube(address: &str) -> Option<Url> {
    let url = Url::parse(address).ok()?;
    let is_there = url.scheme() == "https"
        && matches!(url.host_str(), Some("www.youtube.com" | "youtube.com" | "m.youtube.com"));
    is_there.then_some(url)
}

/// Returns whether a window with this title shows a website of YouTube.
#[must_use]
pub fn is_on_youtube(title: &str) -> bool {
    title.split(" - ").any(|part| part.trim() == "YouTube")
}

/// Returns whether the page at an address begins to play by itself, going by how such pages are
/// called. If it does not after all, somebody waits a few seconds in vain.
#[must_use]
pub fn starts_by_itself(address: &str) -> bool {
    const PLAYERS: [&str; 7] = ["watch", "shorts", "reel", "reels", "live", "video", "videos"];
    let Ok(url) = Url::parse(address) else { return false };
    let site = url.host_str().unwrap_or_default();
    // These have nothing but a number, or begin with the first video.
    let is_player = ["vimeo.com", "www.tiktok.com"].contains(&site);
    is_player || url.path().split('/').any(|part| PLAYERS.contains(&part))
}

/// Returns the address of a search for videos.
///
/// # Errors
///
/// Returns [`NotAWebsite`] if there are too many words.
pub fn search(words: &str) -> Result<WebAddress, NotAWebsite> {
    let page = WebAddress::search(RESULTS, words)?;
    WebAddress::parse(&format!("{}{ONLY_VIDEOS}", page.as_str()))
}

/// Returns whether an address is the page with the results for `words`.
#[must_use]
pub fn is_search(address: &str, words: &str) -> bool {
    on_youtube(address).filter(is_results).is_some_and(|url| {
        url.query_pairs().any(|(name, value)| name == "search_query" && value == words)
    })
}

/// Returns whether an address is a page with the results of any search.
#[must_use]
pub fn has_results(address: &str) -> bool {
    on_youtube(address).as_ref().is_some_and(is_results)
}

fn is_results(url: &Url) -> bool {
    url.path() == "/results"
}

/// Returns the position of the best result among the links of a page, and the video behind it.
///
/// That is the first with all the words in its name. Speech recognition spells names its own way,
/// so otherwise it is the first with half of them, and then the first at all.
#[must_use]
pub fn best(links: &[Link], words: &str) -> Option<(usize, Video)> {
    let words: Vec<String> = words.to_lowercase().split_whitespace().map(str::to_owned).collect();
    let found: Vec<(usize, Video, usize)> = links
        .iter()
        .enumerate()
        // An advertisement can have a button that leads to a video.
        .filter(|(_, link)| link.id == TITLE)
        .filter_map(|(index, link)| {
            let name = link.name.to_lowercase();
            let hits = words.iter().filter(|word| name.contains(word.as_str())).count();
            Some((index, Video::at(&link.address)?, hits))
        })
        .collect();
    [words.len(), words.len().div_ceil(2), 0]
        .into_iter()
        .find_map(|least| found.iter().find(|(.., hits)| *hits >= least))
        .map(|(index, video, _)| (*index, video.clone()))
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn link(address: &str, name: &str) -> Link {
        Link { address: address.into(), name: name.into(), id: TITLE.into() }
    }

    const FIRST: &str = "https://www.youtube.com/watch?v=JGwWNGJdvx8&list=RDJGwWNGJdvx8&index=1";
    const SECOND: &str = "https://www.youtube.com/watch?v=_dK2tDK9grQ";

    #[test]
    fn the_title_of_a_window_tells_where_it_is() {
        assert!(is_on_youtube("Cats - YouTube - Brave") && is_on_youtube("(3) Cats - YouTube"));
        assert!(!is_on_youtube("How YouTube works - Wikipedia") && !is_on_youtube(""));
    }

    #[test]
    fn a_search_leads_to_a_page_that_is_recognised() {
        for words in ["shape of you", "rock & roll", "caf\u{e9} 100%"] {
            let page = search(words).unwrap();
            assert!(page.as_str().ends_with(ONLY_VIDEOS), "{page}");
            assert!(is_search(page.as_str(), words), "{page}");
            assert!(!is_search(page.as_str(), "something else"));
            assert!(has_results(page.as_str()));
        }
        assert!(!is_search("https://evil.example/results?search_query=a", "a"));
        assert!(!has_results("https://evil.example/results?search_query=a") && !has_results(FIRST));
        assert!(!is_search(FIRST, "a"));
    }

    #[test]
    fn only_a_video_is_a_video() {
        let video = Video::at(FIRST).unwrap();
        assert_eq!(
            video.address().unwrap().as_str(),
            "https://www.youtube.com/watch?v=JGwWNGJdvx8"
        );
        for other in [
            "https://www.googleadservices.com/pagead/aclk?v=JGwWNGJdvx8",
            "https://www.youtube.com.evil.example/watch?v=JGwWNGJdvx8",
            "http://www.youtube.com/watch?v=JGwWNGJdvx8",
            "https://www.youtube.com/shorts/JGwWNGJdvx8",
            "https://www.youtube.com/watch?v=JGwWNGJdvx8%26",
            "https://www.youtube.com/watch?v=short",
            "https://www.youtube.com/watch",
            "javascript:alert(1)",
            "",
        ] {
            assert_eq!(Video::at(other), None, "{other}");
        }
    }

    #[test]
    fn pages_with_a_player_are_known_by_their_address() {
        for address in [
            FIRST,
            "https://www.youtube.com/shorts/JGwWNGJdvx8",
            "https://music.youtube.com/watch?v=JGwWNGJdvx8",
            "https://www.instagram.com/reels/abc/",
            "https://www.netflix.com/watch/80100172",
            "https://vimeo.com/76979871",
        ] {
            assert!(starts_by_itself(address), "{address}");
        }
        for address in [
            "https://www.youtube.com/",
            "https://www.youtube.com/results?search_query=watch",
            "https://en.wikipedia.org/wiki/Watch",
            "nothing",
        ] {
            assert!(!starts_by_itself(address), "{address}");
        }
    }

    #[test]
    fn the_first_result_that_fits_is_the_one() {
        let links = [
            Link { id: "watch".into(), ..link(SECOND, "Watch") },
            link("https://www.googleadservices.com/pagead/aclk", "Shape of You, the ringtone"),
            link(SECOND, "Shape of water"),
            link(FIRST, "Ed Sheeran - Shape of You (Official Music Video) 4 minutes"),
            link(SECOND, "Shape of You, live"),
        ];
        let first = |words| best(&links, words).map(|(index, _)| index);
        assert_eq!(first("shape of you"), Some(3));
        assert_eq!(first("ed sheeran shape of you"), Some(3));
        // This is how it was heard.
        assert_eq!(first("ed sharon shape"), Some(3));
        assert_eq!(first("something else entirely"), Some(2), "YouTube knows better");
        assert_eq!(best(&links[..2], "shape of you"), None, "nobody asked for advertisements");
    }

    proptest! {
        #[test]
        fn nothing_leads_anywhere_else(address in "\\PC{0,60}|https://www\\.youtube\\.com/\\PC{0,40}") {
            if let Some(video) = Video::at(&address) {
                let shown = video.address()?;
                prop_assert_eq!(shown.site(), "youtube.com");
                prop_assert_eq!(Video::at(shown.as_str()), Some(video));
            }
        }
    }
}
