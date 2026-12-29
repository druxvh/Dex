//! Keeps Dex from pausing what has only just begun.
//!
//! macOS has one key for play and pause, and so has the player on a web page. Such a page starts its
//! video by itself, a moment after it was opened. Whoever presses play in that moment pauses it, or
//! wakes up some other player, because the video is not one yet that the key could reach.

use std::time::Duration;

use dex_core::action::{Action, Key, MouseButton, Playback};
use dex_core::safety::Target;

/// How long a page may take until its video plays.
pub(crate) const LOADING: Duration = Duration::from_secs(7);
/// How long after Dex has opened something a pause is most likely a mistake.
pub(crate) const JUST_BEGUN: Duration = Duration::from_secs(20);
/// How often to listen whether something plays.
pub(crate) const POLL: Duration = Duration::from_millis(150);

/// What the agent is told if it wants to press play on something that has just begun.
pub(crate) const PLAYS_ALREADY: &str =
    "it has started by itself and is playing, so this would pause it. Leave it alone";

/// How the user calls the keys that do both.
pub(crate) const KEYS: &[&str] = &["space", "spacebar", "k"];

/// What an action does to a song or a film.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Effect {
    /// It is to play.
    Starts,
    /// It is to be quiet.
    Stops,
    /// It starts what stands still and pauses what plays, whatever was meant.
    Toggles,
}

impl Effect {
    /// Returns `None` for what has nothing to do with playing. `target` is what a click would hit,
    /// or what has the focus.
    pub(crate) fn of(action: &Action, target: Option<&Target>) -> Option<Self> {
        match action {
            Action::Playback { to: Playback::Play } => Some(Self::Starts),
            Action::Playback { to: Playback::Pause } => Some(Self::Stops),
            // In a text field they are letters.
            Action::Hotkey { modifiers, key: Key::Space | Key::Char('k' | 'K') }
                if modifiers.is_empty() && !target.is_some_and(|target| target.editable) =>
            {
                Some(Self::Toggles)
            }
            Action::Click { button: MouseButton::Left, .. } => target
                .is_some_and(|target| target.names.iter().any(|name| is_play_button(name)))
                .then_some(Self::Toggles),
            // Whoever says "play or pause" means exactly that.
            _ => None,
        }
    }
}

/// Returns whether a button is called "Play (k)", "Play keyboard shortcut k" or the like. "Play all"
/// and "Play next" do more than that, and whoever presses "Pause" means it.
fn is_play_button(name: &str) -> bool {
    let name = name.to_lowercase();
    let is_word = |word: &&str| !word.is_empty();
    let mut words = name.split(|c: char| !c.is_alphanumeric()).filter(is_word);
    words.next() == Some("play")
        && words.all(|word| ["k", "video", "keyboard", "shortcut", "space"].contains(&word))
}

/// Returns whether an action can lead to a page that begins to play by itself.
pub(crate) const fn opens(action: &Action) -> bool {
    matches!(
        action,
        Action::OpenWebsite { .. }
            | Action::PlayVideo { .. }
            | Action::Click { .. }
            | Action::Hotkey { key: Key::Enter, .. }
    )
}

#[cfg(test)]
mod tests {
    use dex_core::action::Modifier;
    use dex_core::geometry::Point;

    use super::*;

    fn named(name: &str) -> Target {
        Target { names: vec![name.into()], ..Target::default() }
    }

    #[test]
    fn everything_that_can_pause_a_video_is_recognised() {
        let press =
            |modifiers: &[Modifier], key| Action::Hotkey { modifiers: modifiers.into(), key };
        let click = Action::Click {
            at: Point::CENTER,
            button: MouseButton::Left,
            double: false,
            name: None,
            into: false,
        };
        for (action, target, expected) in [
            (Action::Playback { to: Playback::Play }, None, Some(Effect::Starts)),
            (Action::Playback { to: Playback::Pause }, None, Some(Effect::Stops)),
            (Action::Playback { to: Playback::Toggle }, None, None),
            (press(&[], Key::Space), None, Some(Effect::Toggles)),
            (press(&[], Key::Char('k')), Some(named("Video")), Some(Effect::Toggles)),
            (press(&[Modifier::Primary], Key::Char('k')), None, None),
            (press(&[], Key::Char('j')), None, None),
            (press(&[], Key::Space), Some(Target { editable: true, ..named("Search") }), None),
            (click.clone(), Some(named("Play (k)")), Some(Effect::Toggles)),
            (click.clone(), Some(named("Play keyboard shortcut k")), Some(Effect::Toggles)),
            (click.clone(), Some(named("Pause (k)")), None),
            (click.clone(), Some(named("Play")), Some(Effect::Toggles)),
            (click.clone(), Some(named("Play all")), None),
            (click.clone(), Some(named("Player settings")), None),
            (click, None, None),
        ] {
            assert_eq!(Effect::of(&action, target.as_ref()), expected, "{action} on {target:?}");
        }
    }
}
