//! Which application somebody means.
//!
//! People and models rarely use the full name: "Chrome" is Google Chrome, and "settings" is
//! System Settings.

use crate::instant::is_command;

/// What people and models call some applications.
const NICKNAMES: [(&str, &str); 6] = [
    ("preferences", "systemsettings"),
    ("settings", "systemsettings"),
    ("systempreferences", "systemsettings"),
    ("vscode", "visualstudiocode"),
    ("zoom", "zoomus"),
    ("iterm", "iterm2"),
];

/// Words that say what it is, not which.
const FILLERS: [&str; 5] = ["app", "application", "browser", "my", "the"];

/// Names of companies that people leave out.
const MAKERS: [&str; 4] = ["adobe", "apple", "google", "microsoft"];

/// What many people open, and what they call it.
const POPULAR: [(&str, &str); 26] = [
    ("Safari", "Safari"),
    ("Google Chrome", "Chrome"),
    ("Notes", "Notes"),
    ("Mail", "Mail"),
    ("Calendar", "Calendar"),
    ("Music", "Music"),
    ("Messages", "Messages"),
    ("WhatsApp", "WhatsApp"),
    ("Slack", "Slack"),
    ("Spotify", "Spotify"),
    ("Visual Studio Code", "VS Code"),
    ("Finder", "Finder"),
    ("Photos", "Photos"),
    ("Maps", "Maps"),
    ("Reminders", "Reminders"),
    ("Terminal", "Terminal"),
    ("System Settings", "Settings"),
    ("FaceTime", "FaceTime"),
    ("Discord", "Discord"),
    ("Telegram", "Telegram"),
    ("zoom.us", "Zoom"),
    ("Notion", "Notion"),
    ("Figma", "Figma"),
    ("Cursor", "Cursor"),
    ("Firefox", "Firefox"),
    ("Arc", "Arc"),
];

/// Applications suggested if there is none by the name.
const SUGGESTIONS: usize = 5;

/// Shortest word that can hint at an application.
const SHORTEST_HINT: usize = 4;

/// No application goes by a name, or more than one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoneSuch {
    /// Names that come close.
    pub similar: Vec<String>,
}

fn words(name: &str) -> Vec<String> {
    let parts = name.split(|c: char| !c.is_alphanumeric()).filter(|part| !part.is_empty());
    parts.map(str::to_lowercase).collect()
}

/// Returns whether any browser is meant, and not a certain one.
#[must_use]
pub fn is_any_browser(request: &str) -> bool {
    let asked = words(request);
    asked.iter().any(|word| word == "browser")
        && asked.iter().all(|word| FILLERS.contains(&word.as_str()))
}

/// Returns the position of the application that `request` most likely names.
///
/// For a model, which can look at what has opened and learn from an error.
///
/// # Errors
///
/// Returns [`NoneSuch`] if nothing fits, or several do.
pub fn likely(request: &str, names: &[&str]) -> Result<usize, NoneSuch> {
    if let Some(index) = exact(request, names) {
        return Ok(index);
    }
    // "Chrome" is Google Chrome, and not Google Chrome Dev.
    let asked = words(request);
    let telling: Vec<_> = asked.iter().filter(|word| !FILLERS.contains(&word.as_str())).collect();
    let mut fitting: Vec<(usize, usize)> = names
        .iter()
        .map(|name| words(name))
        .enumerate()
        .filter(|(_, own)| !telling.is_empty() && telling.iter().all(|word| own.contains(word)))
        .map(|(index, own)| (own.len(), index))
        .collect();
    fitting.sort_unstable();
    match fitting[..] {
        [(_, index)] => return Ok(index),
        [(shortest, index), (next, _), ..] if shortest < next => return Ok(index),
        _ => {}
    }
    let is_similar = |name: &&&str| {
        let own = words(name);
        telling.iter().any(|word| own.iter().any(|own| own.starts_with(word.as_str())))
    };
    let similar = names.iter().filter(is_similar).take(SUGGESTIONS);
    Err(NoneSuch { similar: similar.map(|name| (*name).to_owned()).collect() })
}

/// Returns the position of the application that `request` can only mean.
///
/// For acting without a second look. A word from the middle of a name is not enough: "open the
/// image" is not about Image Capture.
#[must_use]
pub fn clear(request: &str, names: &[&str]) -> Option<usize> {
    exact(request, names).or_else(|| {
        let asked = words(request);
        let telling = telling(&asked);
        let mut fitting = names.iter().enumerate().filter(|(_, name)| {
            let own = words(name);
            !telling.is_empty() && self::telling(&own) == telling
        });
        let (index, _) = fitting.next()?;
        fitting.next().is_none().then_some(index)
    })
}

/// Returns the positions of the applications that somebody may be looking for who has typed `text`
/// so far, the best first: "saf" is Safari, "code" Visual Studio Code, and so is "vsc".
///
/// Only a suggestion, which the user picks from. What opens is up to [`clear`] and [`likely`].
/// Somebody who types "play" wants to hear music and not to open `QuickTime Player`.
#[must_use]
pub fn typed(text: &str, names: &[&str], most: usize) -> Vec<usize> {
    let asked = words(text);
    if asked.is_empty() {
        return Vec::new();
    }
    let called = exact(text, names);
    if called.is_none() && is_command(text) {
        return Vec::new();
    }
    let mut fitting: Vec<_> = names
        .iter()
        .enumerate()
        .filter_map(|(index, name)| {
            let rank = if called == Some(index) { 0 } else { rank(&asked, &words(name))? };
            Some((rank, name.chars().count(), *name, index))
        })
        .collect();
    // The shorter of two names is more of what was typed.
    fitting.sort_unstable();
    // One application can be in two places.
    fitting.dedup_by_key(|(_, _, name, _)| *name);
    fitting.into_iter().take(most).map(|(.., index)| index).collect()
}

/// Returns how well what somebody typed begins a name. Less is better.
fn rank(asked: &[String], own: &[String]) -> Option<u8> {
    let typed = asked.concat();
    let begins = |words: &[String]| words.concat().starts_with(&typed);
    if begins(own) || begins(telling(own)) {
        return Some(1);
    }
    // Each word begins one of the name, in the same order: "vis co".
    let mut rest = own.iter();
    if asked.iter().all(|word| rest.any(|own| own.starts_with(word.as_str()))) {
        return Some(2);
    }
    let initials: String = own.iter().filter_map(|word| word.chars().next()).collect();
    (typed.chars().count() > 1 && initials.starts_with(&typed)).then_some(3)
}

/// Returns the applications that `text` may be about, because it has a word of their name in it.
///
/// This is what a model needs to know about what is installed. The rest is private.
pub fn mentioned<'names>(
    text: &str,
    names: impl IntoIterator<Item = &'names str>,
) -> impl Iterator<Item = &'names str> {
    let text = words(text);
    let is_hint = move |word: &String| {
        word.chars().count() >= SHORTEST_HINT
            && !FILLERS.contains(&word.as_str())
            && !MAKERS.contains(&word.as_str())
            && text.contains(word)
    };
    names.into_iter().filter(move |name| words(name).iter().any(&is_hint))
}

/// Returns up to `most` names that somebody is likely to say, the likeliest first, as they are
/// said: "VS Code" and not Visual Studio Code.
///
/// Speech recognition writes "open nodes" unless it knows that there is an application called
/// Notes.
#[must_use]
pub fn spoken<'names>(
    names: impl IntoIterator<Item = &'names str>,
    most: usize,
) -> Vec<&'names str> {
    let mut known: Vec<(usize, &str)> = Vec::new();
    for name in names {
        let popular = POPULAR.iter().position(|(full, _)| *full == name);
        let said = popular.map_or(name, |index| POPULAR[index].1);
        let is_new = !known.iter().any(|(_, other)| *other == said);
        // What has a sign in it is not said the way it is written.
        if is_new && said.chars().all(|c| c.is_alphanumeric() || c == ' ') {
            known.push((popular.unwrap_or(POPULAR.len()), said));
        }
    }
    known.sort_by_key(|(rank, _)| *rank);
    known.into_iter().take(most).map(|(_, said)| said).collect()
}

/// Finds the full name, however it is spelled, or a nickname.
fn exact(request: &str, names: &[&str]) -> Option<usize> {
    let joined = words(request).concat();
    let is_called = |full: &str| names.iter().position(|name| words(name).concat() == full);
    is_called(&joined).or_else(|| {
        let (_, full) = NICKNAMES.iter().find(|(nickname, _)| *nickname == joined)?;
        is_called(full)
    })
}

/// Returns a name without the maker at its beginning, and without the version and the kind of
/// application at its end.
fn telling(mut name: &[String]) -> &[String] {
    if let [maker, rest @ ..] = name
        && MAKERS.contains(&maker.as_str())
    {
        name = rest;
    }
    while let [rest @ .., last] = name
        && (FILLERS.contains(&last.as_str()) || last.bytes().all(|byte| byte.is_ascii_digit()))
    {
        name = rest;
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    const INSTALLED: [&str; 14] = [
        "Google Chrome Dev",
        "Google Chrome",
        "Safari",
        "Visual Studio Code",
        "Microsoft Teams",
        "System Settings",
        "Notes",
        "MongoDB Compass",
        "Brave Browser",
        "Adobe Photoshop 2026",
        "Image Capture",
        "zoom.us",
        "Microsoft Word",
        "Microsoft Excel",
    ];

    #[test]
    fn speech_recognition_expects_what_people_say() {
        assert_eq!(spoken(INSTALLED, 5), ["Safari", "Chrome", "Notes", "VS Code", "Settings"]);
        let all = spoken(INSTALLED, usize::MAX);
        assert_eq!(all.last(), Some(&"Microsoft Excel"), "the others follow as they come");
        let twice = spoken(["C++ Tools", "Notes", "Notes", "Linear"], 9);
        assert_eq!(twice, ["Notes", "Linear"], "nobody says a plus sign the way it is written");
        assert_eq!(spoken([], 9), [""; 0]);
    }

    #[test]
    fn applications_go_by_the_names_people_use() {
        for (request, name) in [
            ("safari", "Safari"),
            ("Safari browser", "Safari"),
            ("Notes app", "Notes"),
            ("chrome", "Google Chrome"),
            ("Google Chrome Dev", "Google Chrome Dev"),
            ("VS Code", "Visual Studio Code"),
            ("vscode", "Visual Studio Code"),
            ("teams", "Microsoft Teams"),
            ("Settings", "System Settings"),
            ("mongo db compass", "MongoDB Compass"),
            ("Brave", "Brave Browser"),
            ("photoshop", "Adobe Photoshop 2026"),
            ("Zoom", "zoom.us"),
        ] {
            assert_eq!(likely(request, &INSTALLED).map(|at| INSTALLED[at]), Ok(name), "{request}");
            assert_eq!(clear(request, &INSTALLED).map(|at| INSTALLED[at]), Some(name), "{request}");
        }
    }

    #[test]
    fn whoever_types_gets_suggestions() {
        let found = |text| {
            let found = typed(text, &INSTALLED, 3);
            found.into_iter().map(|at| INSTALLED[at]).collect::<Vec<_>>()
        };
        assert_eq!(found("saf"), ["Safari"]);
        assert_eq!(found("chr"), ["Google Chrome", "Google Chrome Dev"]);
        assert_eq!(found("google chrome d"), ["Google Chrome Dev"]);
        assert_eq!(found("code"), ["Visual Studio Code"]);
        assert_eq!(found("vsc"), ["Visual Studio Code"]);
        assert_eq!(found("vis co"), ["Visual Studio Code"]);
        assert_eq!(found("preferences"), ["System Settings"], "it was called that once");
        assert_eq!(found("m").len(), 3, "no more than asked for");
        for text in ["", " ", "...", "afari", "chrome google", "write a poem", "c v s"] {
            assert_eq!(found(text), [""; 0], "{text}");
        }
        assert_eq!(typed("notes", &["Notes", "Notes"], 3).len(), 1, "it is in two places");
        let player = ["QuickTime Player", "Paste"];
        assert_eq!(typed("play", &player, 3), [0; 0], "that is about the music");
        assert_eq!(typed("player", &player, 3), [0]);
        assert_eq!(typed("paste", &player, 3), [1], "it is called just that");
    }

    #[test]
    fn a_word_from_a_name_is_a_guess_and_not_clear() {
        for (request, name) in [("image", "Image Capture"), ("mongo compass", "MongoDB Compass")] {
            assert_eq!(clear(request, &INSTALLED), None, "{request}");
            let guess = likely(request, &INSTALLED);
            assert!(guess.is_err() || guess.map(|at| INSTALLED[at]) == Ok(name), "{request}");
        }
        assert_eq!(likely("image", &INSTALLED), Ok(10));
        // Two of them, so neither.
        assert_eq!(clear("Word", &["Microsoft Word", "Apple Word"]), None);
    }

    #[test]
    fn an_unclear_name_is_explained() {
        let similar = |request| likely(request, &INSTALLED).unwrap_err().similar;
        assert_eq!(similar("Microsoft"), ["Microsoft Teams", "Microsoft Word", "Microsoft Excel"]);
        for request in ["", "the app", "Photos", "/Applications/Notes.app/../../evil"] {
            assert!(likely(request, &INSTALLED).is_err(), "{request}");
            assert_eq!(clear(request, &INSTALLED), None, "{request}");
        }
    }

    #[test]
    fn only_what_a_request_mentions_is_relevant() {
        let found = |text| mentioned(text, INSTALLED).collect::<Vec<_>>();
        assert_eq!(
            found("make a new image in Photoshop"),
            ["Adobe Photoshop 2026", "Image Capture"]
        );
        assert_eq!(found("what is new on google?"), [""; 0], "a maker is not an application");
        assert_eq!(found("open the browser app"), [""; 0]);
    }

    #[test]
    fn just_a_browser_is_any_of_them() {
        assert!(is_any_browser("browser") && is_any_browser("my browser app"));
        assert!(!is_any_browser("Brave Browser") && !is_any_browser("my app"));
    }
}
