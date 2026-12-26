//! Addresses of websites.

use std::fmt;

use serde::{Deserialize, Serialize};
use ts_rs::TS;
use url::Url;

/// Longest address. It has to fit into a question to the user.
const MAX_CHARS: usize = 1_000;

/// An address that opens a website and nothing else.
///
/// Other schemes open files, run scripts or start applications with a command of their own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(try_from = "String", into = "String")]
#[ts(type = "string")]
pub struct WebAddress(Url);

/// The text is not the address of a website.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error(
    "this is not the address of a website. It has to look like https://example.com/page, have \
     no password in it, and be shorter than {MAX_CHARS} characters"
)]
pub struct NotAWebsite;

impl WebAddress {
    /// Returns whether it asks the website for something, such as the results of a search.
    #[must_use]
    pub fn has_query(&self) -> bool {
        self.0.query().is_some()
    }

    /// Reads an address. Without a scheme it gets `https`.
    ///
    /// # Errors
    ///
    /// Returns [`NotAWebsite`] for every other scheme, and for an address with a user name.
    pub fn parse(text: &str) -> Result<Self, NotAWebsite> {
        let text = text.trim();
        let url = if text.contains("://") {
            Url::parse(text)
        } else {
            Url::parse(&format!("https://{text}"))
        };
        let url = url.map_err(|_| NotAWebsite)?;
        let is_website = matches!(url.scheme(), "http" | "https") && url.has_host();
        // "https://bank.com@evil.example" is not the bank.
        let is_plain = url.username().is_empty() && url.password().is_none();
        (is_website && is_plain && url.as_str().len() <= MAX_CHARS)
            .then_some(Self(url))
            .ok_or(NotAWebsite)
    }

    /// Returns the address of a search. `page` is everything before the words to look for.
    ///
    /// # Errors
    ///
    /// Returns [`NotAWebsite`] if the result is too long.
    pub fn search(page: &str, words: &str) -> Result<Self, NotAWebsite> {
        let words: String = url::form_urlencoded::byte_serialize(words.as_bytes()).collect();
        Self::parse(&format!("{page}{words}"))
    }

    /// Returns the whole address.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    /// Returns the name of the website, which unlike the rest never holds what someone typed.
    #[must_use]
    pub fn site(&self) -> &str {
        let host = self.0.host_str().unwrap_or_default();
        host.strip_prefix("www.").unwrap_or(host)
    }
}

impl TryFrom<String> for WebAddress {
    type Error = NotAWebsite;
    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::parse(&text)
    }
}

impl From<WebAddress> for String {
    fn from(address: WebAddress) -> Self {
        address.0.into()
    }
}

impl fmt::Display for WebAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn websites_are_understood_with_and_without_a_scheme() {
        for (text, address, site) in [
            ("youtube.com", "https://youtube.com/", "youtube.com"),
            (" http://www.example.com/a b ", "http://www.example.com/a%20b", "example.com"),
            (
                "google.com/search?q=lofi beats",
                "https://google.com/search?q=lofi%20beats",
                "google.com",
            ),
            // Letters that only look like others are spelled out.
            ("https://\u{440}aypal.com", "https://xn--aypal-uye.com/", "xn--aypal-uye.com"),
        ] {
            let parsed = WebAddress::parse(text).unwrap();
            assert_eq!((parsed.as_str(), parsed.site()), (address, site));
        }
    }

    #[test]
    fn nothing_else_is_a_website() {
        for text in [
            "",
            "   ",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "javascript://example.com/%0aalert(1)",
            "data:text/html,hi",
            "mailto:someone@example.com",
            "x-apple.systempreferences://com.apple.preference.security",
            "ssh://example.com",
            "https://bank.com@evil.example",
            "https://user:secret@example.com",
            "-a Terminal",
            &format!("https://example.com/{}", "a".repeat(MAX_CHARS)),
        ] {
            assert_eq!(WebAddress::parse(text), Err(NotAWebsite), "{text}");
        }
        assert!(serde_json::from_str::<WebAddress>(r#""file:///etc/passwd""#).is_err());
    }

    proptest! {
        #[test]
        fn whatever_comes_out_is_a_website(text in "\\PC{0,60}") {
            if let Ok(address) = WebAddress::parse(&text) {
                let shown = address.as_str();
                prop_assert!(shown.starts_with("https://") || shown.starts_with("http://"));
                prop_assert_eq!(WebAddress::parse(shown), Ok(address));
            }
        }
    }
}
