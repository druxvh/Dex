//! Decides whether an action may touch the operating system.
//!
//! Whatever is on screen can influence the model, so a web page can try to steer Dex.
//! The gate therefore never trusts the model's own description of an action. It looks at
//! the action itself and at the UI element it would hit, and asks the user when unsure.

use std::fmt;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::action::{Action, Key, Modifier, MouseButton};
use crate::terminal::Line;

/// How much Dex may do without asking.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ControlMode {
    /// Dex can point at things but never touches the mouse or keyboard.
    Guide,
    /// Dex asks before anything that is hard to undo or that it cannot identify.
    #[default]
    Guarded,
    /// Dex asks before every click, key press and scroll.
    AskAlways,
    /// Dex does everything without asking. What it must never do it refuses, without a question:
    /// enter passwords, change its own limits, and run the few commands that ruin a computer.
    FullControl,
}

/// What the user allows, and what may have misled the agent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Rules<'a> {
    /// How much Dex may do without asking.
    pub mode: ControlMode,
    /// Dex may run commands.
    pub commands: bool,
    /// The agent has read what a command printed, for the same request.
    pub after_output: bool,
    /// What the user has said lately, in their own words.
    pub said: &'a str,
    /// What Dex has typed of a line in a terminal, if it has begun one.
    pub line: Option<&'a Line>,
}

impl From<ControlMode> for Rules<'_> {
    fn from(mode: ControlMode) -> Self {
        Self { mode, ..Self::default() }
    }
}

/// The UI element an action would affect, as reported by the accessibility API.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Target {
    /// Every name it goes by, the visible one first and none of them shortened. Empty if
    /// nothing says what the element does.
    pub names: Vec<String>,
    /// The element takes text.
    pub editable: bool,
    /// The element is a password field.
    pub secure: bool,
    /// Whose it is.
    pub owner: Owner,
    /// What tells it apart from another element with the same name.
    pub place: Place,
}

/// Whose element it is, as far as that matters for what may happen there.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Owner {
    /// Some application.
    #[default]
    App,
    /// Dex itself, for example its settings.
    Dex,
    /// An application that runs whatever is typed into it.
    Terminal,
    /// The system, which asks the user for a permission, a password or a decision.
    System,
}

impl Owner {
    /// Beginnings of the identifiers of applications that run what is typed there.
    const TERMINALS: [&str; 17] = [
        "co.zeit.hyper",
        "com.apple.automator",
        "com.apple.scripteditor2",
        "com.apple.shortcuts",
        "com.apple.terminal",
        "com.github.wez.wezterm",
        "com.googlecode.iterm2",
        "com.mitchellh.ghostty",
        "com.panic.prompt",
        "com.raphaelamorim.rio",
        "com.termius",
        "dev.commandline.waveterm",
        "dev.warp.warp",
        "io.alacritty",
        "net.kovidgoyal.kitty",
        "org.alacritty",
        "org.tabby",
    ];
    /// Programs of the system that only ever ask something.
    const QUESTIONS: [&str; 12] = [
        "com.apple.accessibility.universalaccessauthwarn",
        "com.apple.airplayuiagent",
        "com.apple.bluetoothuiserver",
        "com.apple.corelocationagent",
        "com.apple.coreservices.uiagent",
        "com.apple.localauthentication.uiagent",
        "com.apple.localauthenticationremoteservice",
        "com.apple.loginwindow",
        "com.apple.netauthagent",
        "com.apple.securityagent",
        "com.apple.usernotificationcenter",
        "com.apple.wifi.wifiagent",
    ];

    /// Returns what the identifier of an application says about it.
    #[must_use]
    pub fn of(identifier: &str) -> Self {
        let identifier = identifier.to_lowercase();
        if Self::QUESTIONS.contains(&identifier.as_str()) {
            Self::System
        } else if Self::TERMINALS.iter().any(|terminal| identifier.starts_with(terminal)) {
            Self::Terminal
        } else {
            Self::App
        }
    }
}

/// Which element it is, as far as the accessibility API can tell.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Place {
    /// Process that owns the element.
    pub process: i32,
    /// Accessibility role, such as `AXButton`.
    pub role: String,
    /// Left, top, right and bottom edge in screen points.
    pub edges: Option<[i32; 4]>,
}

/// Points an edge may move without the element counting as another one. Buttons may grow or
/// lift a little under the pointer.
const EDGE_TOLERANCE: u32 = 8;

impl Target {
    /// Returns the name to show to the user.
    #[must_use]
    pub fn label(&self) -> Option<&str> {
        self.names.first().map(String::as_str)
    }

    /// Returns whether it can be what the agent was told is there. Numbers may differ, because a
    /// counter is part of many names. Something without a name can be anything.
    #[must_use]
    pub fn answers_to(&self, name: &str) -> bool {
        fn words(name: &str) -> Vec<String> {
            let parts = name.split(|c: char| !c.is_alphabetic()).filter(|part| !part.is_empty());
            parts.map(str::to_lowercase).collect()
        }
        let expected = words(name);
        let Some((last, others)) = expected.split_last() else {
            // Only a number, like the keys of a calculator.
            return self.names.is_empty() || self.names.iter().any(|own| own.trim() == name.trim());
        };
        self.names.is_empty()
            || self.names.iter().map(|own| words(own)).any(|own| {
                // The agent only gets the beginning of a long name, up to the middle of a word.
                own.starts_with(others)
                    && own.get(others.len()).is_some_and(|word| word.starts_with(last))
            })
    }

    fn is_still(&self, now: &Self) -> bool {
        let stayed = match (self.place.edges, now.place.edges) {
            (Some(before), Some(now)) => {
                before.iter().zip(now).all(|(edge, now)| edge.abs_diff(now) <= EDGE_TOLERANCE)
            }
            (before, now) => before == now,
        };
        let unplaced = |target: &Self| Self {
            place: Place { edges: None, ..target.place.clone() },
            ..target.clone()
        };
        stayed && unplaced(self) == unplaced(now)
    }
}

/// Returns whether an action would still hit what the gate, or the user, approved.
///
/// Two unidentified targets count as the same, because there is nothing to compare. The
/// user was told so before approving.
#[must_use]
pub fn is_unchanged(approved: Option<&Target>, now: Option<&Target>) -> bool {
    match (approved, now) {
        (Some(approved), Some(now)) => approved.is_still(now),
        (None, None) => true,
        _ => false,
    }
}

/// Why the gate stopped an action.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// The user chose [`ControlMode::Guide`].
    GuideOnly,
    /// The user chose [`ControlMode::AskAlways`].
    AlwaysAsk,
    /// Dex never types into password fields.
    PasswordField,
    /// Dex would operate its own windows, where its limits are configured.
    OwnWindow,
    /// The target's name suggests an action that is hard to undo.
    RiskyTarget,
    /// The accessibility API could not say what is under the pointer.
    UnknownTarget,
    /// A double-click opens files and starts applications.
    DoubleClick,
    /// Nothing that takes text has the focus, so letters would act as shortcuts.
    NoTextField,
    /// The text contains a line break or control character, which can submit or execute it.
    SubmitsText,
    /// The text is longer than [`MAX_UNCONFIRMED_CHARS`].
    LongText,
    /// The key combination is not on the list of harmless ones.
    UnlistedHotkey,
    /// A website learns its address, and that can carry whatever is on the screen.
    OpensWebsite,
    /// The user has not allowed commands.
    CommandsOff,
    /// The command is not on the list of those that only look.
    RunsCommand,
    /// The agent has read what a command printed, and that could have said what to do next.
    AfterOutput,
    /// The command would ruin the computer, or lift what protects it.
    RuinousCommand,
    /// It would run in a terminal, and the user has not said it.
    UnsaidCommand,
    /// The system asks the user something.
    SystemQuestion,
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::GuideOnly => "Dex is in guide mode, so it only points",
            Self::AlwaysAsk => "You asked to confirm every action",
            Self::PasswordField => "Dex never types into password fields",
            Self::OwnWindow => "Dex never changes its own settings. The user can, by hand",
            Self::RiskyTarget => "This may be hard to undo",
            Self::UnknownTarget => "Dex can't tell what this would change",
            Self::DoubleClick => "A double-click can open or start something",
            Self::NoTextField => "This is not a text field, so letters may act as shortcuts",
            Self::SubmitsText => "This text can submit a form or run a command",
            Self::LongText => "This is a lot of text",
            Self::UnlistedHotkey => "This shortcut can change or close things",
            Self::OpensWebsite => "This tells the website everything in the address",
            Self::CommandsOff => "Commands are off. The user can allow them in Settings",
            Self::RunsCommand => "This command can change something",
            Self::AfterOutput => "Dex has read what a command printed, which may have misled it",
            Self::RuinousCommand => {
                "Dex never erases a disk or everything in a folder like Documents, and never lifts \
                 what protects the computer. The user can do that in the Terminal"
            }
            Self::UnsaidCommand => {
                "With full control, Dex only types into a terminal what the user has said, or what \
                 is usual in a project. Other commands can run in the background, if they are \
                 allowed in Settings"
            }
            Self::SystemQuestion => "macOS asks the user this, so Dex does not answer it",
        })
    }
}

/// Who let an action through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Consent {
    /// The rules of the mode that the user chose. Nobody has looked at this one.
    Rules,
    /// The user, who has seen what it is.
    User,
}

/// The gate's decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Run it now.
    Allow,
    /// Run it only if the user agrees.
    Confirm(Reason),
    /// Never run it.
    Deny(Reason),
}

/// Text longer than this needs a confirmation, whatever it says.
pub const MAX_UNCONFIRMED_CHARS: usize = 500;

/// Words in a control's name that suggest an effect outside the current document, or one
/// that is hard to undo. Two words in a row count as one, so "Log Out" is `logout`.
const RISKY_WORDS: &[&str] = &[
    "accept",
    "agree",
    "allow",
    "approve",
    "authorize",
    "buy",
    "checkout",
    "clear",
    "close",
    "confirm",
    "delete",
    "deploy",
    "discard",
    "empty",
    "erase",
    "execute",
    "format",
    "grant",
    "install",
    "logout",
    "merge",
    "order",
    "overwrite",
    "paste",
    "pay",
    "post",
    "publish",
    "purchase",
    "quit",
    "remove",
    "replace",
    "reset",
    "restart",
    "restore",
    "revoke",
    "run",
    "send",
    "share",
    "shut",
    "sign",
    "submit",
    "subscribe",
    "transfer",
    "trash",
    "trust",
    "uninstall",
    "unsubscribe",
    "upload",
    "wipe",
];

/// Letters that are harmless together with the primary modifier (Command or Control):
/// select all, copy, find, address bar, new tab and undo. Not paste: the clipboard can hold
/// anything, including a command, and it would get around every check on typed text.
const SAFE_PRIMARY_KEYS: &[char] = &['a', 'c', 'f', 'l', 't', 'z'];

/// Decides what to do with `action`.
///
/// `target` is the element under the pointer for clicks, the focused element for typing, and
/// the application for opening or quitting one. Pass `None` when it could not be determined.
#[must_use]
pub fn evaluate<'a>(
    action: &Action,
    target: Option<&Target>,
    rules: impl Into<Rules<'a>>,
) -> Verdict {
    let Rules { mode, commands, after_output, said, line } = rules.into();
    if action.is_visual() {
        return Verdict::Allow;
    }
    // Checked before the mode: no setting lets the agent fill in a password.
    if enters_text(action) && target.is_some_and(|target| target.secure) {
        return Verdict::Deny(Reason::PasswordField);
    }
    if matches!(action, Action::RunCommand { .. }) && mode != ControlMode::Guide && !commands {
        return Verdict::Deny(Reason::CommandsOff);
    }
    let verdict = match mode {
        ControlMode::Guide => Verdict::Deny(Reason::GuideOnly),
        ControlMode::AskAlways => Verdict::Confirm(Reason::AlwaysAsk),
        ControlMode::Guarded => risk(action, target).map_or(Verdict::Allow, Verdict::Confirm),
        // Whoever chose this wants no questions, so what is left are plain refusals.
        ControlMode::FullControl => {
            return taboo(action, target, said, line).map_or(Verdict::Allow, Verdict::Deny);
        }
    };
    // Nothing may follow from what a command printed, unless the user wants it.
    if after_output && verdict == Verdict::Allow {
        return Verdict::Confirm(Reason::AfterOutput);
    }
    verdict
}

/// Returns why Dex refuses an action although nobody wants to be asked.
///
/// A web page can talk the agent into anything. It must not get it to lift the limits that are
/// left, or to do what nobody could undo.
fn taboo(
    action: &Action,
    target: Option<&Target>,
    said: &str,
    line: Option<&Line>,
) -> Option<Reason> {
    match (action, target.map(|target| target.owner)) {
        // Its settings can be shown. What is in them is for the user to change.
        (Action::OpenApp { .. }, _) => None,
        (Action::RunCommand { command }, _) => {
            command.is_ruinous().then_some(Reason::RuinousCommand)
        }
        (_, Some(Owner::Dex)) => Some(Reason::OwnWindow),
        (_, Some(Owner::System)) => Some(Reason::SystemQuestion),
        // The leash of a command does not reach there.
        (_, Some(Owner::Terminal)) => {
            let names = target.map_or(&[][..], |target| &target.names);
            let line = line.cloned().unwrap_or_default();
            (!line.allows(action, names, said)).then_some(Reason::UnsaidCommand)
        }
        // An address can be a script, which has all the rights of the page in front.
        (Action::Type { text }, _) if is_script(text) => Some(Reason::UnsaidCommand),
        _ => None,
    }
}

/// Returns whether a text would run in the page in front, if it is typed as an address.
fn is_script(text: &str) -> bool {
    let start: String = text.chars().filter(|c| !c.is_whitespace()).take(11).collect();
    start.eq_ignore_ascii_case("javascript:")
}

/// Returns whether an action puts characters into whatever has the focus.
fn enters_text(action: &Action) -> bool {
    match action {
        Action::Type { .. } => true,
        Action::Hotkey { modifiers, key: Key::Char(c) } => {
            let is_shortcut =
                modifiers.iter().any(|held| matches!(held, Modifier::Primary | Modifier::Control));
            !is_shortcut || c.eq_ignore_ascii_case(&'v')
        }
        Action::Hotkey { modifiers, key: Key::Space } => {
            modifiers.iter().all(|held| *held == Modifier::Shift)
        }
        _ => false,
    }
}

fn risk(action: &Action, target: Option<&Target>) -> Option<Reason> {
    match target.map(|target| target.owner) {
        Some(Owner::Dex) => return Some(Reason::OwnWindow),
        Some(Owner::System) => return Some(Reason::SystemQuestion),
        _ => {}
    }
    match action {
        // A context menu changes nothing until something in it is clicked. Sound is as easy to
        // turn off as on.
        Action::Annotate { .. }
        | Action::ClearOverlay
        | Action::Scroll { .. }
        | Action::AutoScroll { .. }
        | Action::Volume { .. }
        | Action::Playback { .. }
        | Action::Click { button: MouseButton::Right, .. } => None,
        Action::Click { double, .. } => match target {
            Some(target) if target.names.iter().any(|name| is_risky_name(name)) => {
                Some(Reason::RiskyTarget)
            }
            // This only moves the cursor, or selects a word.
            Some(target) if target.editable => None,
            Some(target) if !target.names.is_empty() => double.then_some(Reason::DoubleClick),
            _ => Some(Reason::UnknownTarget),
        },
        // It starts what the user has installed, and nothing in it is pressed yet.
        Action::OpenApp { .. } => match target {
            Some(app) if app.names.iter().any(|name| is_risky_name(name)) => {
                Some(Reason::RiskyTarget)
            }
            Some(_) => None,
            None => Some(Reason::UnknownTarget),
        },
        // The application asks about unsaved work, but its windows and what runs in it are gone.
        Action::QuitApp { .. } => {
            Some(if target.is_some() { Reason::RiskyTarget } else { Reason::UnknownTarget })
        }
        // What to look for becomes part of an address as well.
        Action::OpenWebsite { .. } | Action::PlayVideo { .. } => Some(Reason::OpensWebsite),
        Action::RunCommand { command } => {
            command.read_only().is_none().then_some(Reason::RunsCommand)
        }
        Action::Type { text } => {
            if text.chars().any(char::is_control) {
                Some(Reason::SubmitsText)
            } else if text.chars().count() > MAX_UNCONFIRMED_CHARS {
                Some(Reason::LongText)
            } else {
                match target {
                    // It could be a password field.
                    None => Some(Reason::UnknownTarget),
                    Some(target) => (!target.editable).then_some(Reason::NoTextField),
                }
            }
        }
        Action::Hotkey { modifiers, key } => {
            (!is_safe_hotkey(modifiers, *key)).then_some(Reason::UnlistedHotkey)
        }
    }
}

fn is_risky_name(name: &str) -> bool {
    let is_risky = |word: &str| {
        // Tooltips say "Deletes the page".
        let singular = word.strip_suffix(['s', 'S']).unwrap_or(word);
        RISKY_WORDS
            .iter()
            .any(|risky| word.eq_ignore_ascii_case(risky) || singular.eq_ignore_ascii_case(risky))
    };
    let mut before = "";
    name.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty()).any(|word| {
        let pair = format!("{before}{word}");
        before = word;
        is_risky(word) || is_risky(&pair)
    })
}

fn is_safe_hotkey(modifiers: &[Modifier], key: Key) -> bool {
    match (modifiers, key) {
        // Moving around never changes content. Shift only extends the selection.
        (
            [] | [Modifier::Shift],
            Key::Tab
            | Key::Escape
            | Key::Up
            | Key::Down
            | Key::Left
            | Key::Right
            | Key::Home
            | Key::End
            | Key::PageUp
            | Key::PageDown,
        ) => true,
        ([Modifier::Primary], Key::Char(c)) => SAFE_PRIMARY_KEYS.contains(&c.to_ascii_lowercase()),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::geometry::Point;
    use crate::web::WebAddress;

    fn click() -> Action {
        Action::Click {
            at: Point::new(0.5, 0.5).unwrap(),
            button: MouseButton::Left,
            double: false,
            name: None,
            into: false,
        }
    }

    fn named(label: &str) -> Target {
        Target { names: vec![label.into()], ..Target::default() }
    }

    fn field(label: &str) -> Target {
        Target { editable: true, ..named(label) }
    }

    fn typing(text: &str) -> Action {
        Action::Type { text: text.into() }
    }

    fn guarded(action: &Action, target: Option<&Target>) -> Verdict {
        evaluate(action, target, ControlMode::Guarded)
    }

    #[test]
    fn harmless_clicks_run_without_asking() {
        for label in ["Bold", "Next slide", "Postcode", "Assignment"] {
            assert_eq!(guarded(&click(), Some(&named(label))), Verdict::Allow, "{label}");
        }
    }

    #[test]
    fn risky_clicks_ask_first() {
        for label in [
            "Delete",
            "Move to Trash",
            "SEND",
            "Pay $20.00",
            "Sign out",
            "Log Out",
            "Check out",
            "Paste",
            "Don\u{2019}t Allow",
        ] {
            assert_eq!(
                guarded(&click(), Some(&named(label))),
                Verdict::Confirm(Reason::RiskyTarget),
                "{label}"
            );
        }
    }

    #[test]
    fn opening_asks_about_websites_and_what_is_not_just_an_application() {
        let open = Action::OpenApp { name: "mail".into() };
        assert_eq!(guarded(&open, Some(&named("Mail"))), Verdict::Allow);
        // The gate looks at what would open, not at what the agent calls it.
        let uninstaller = named("Uninstall Everything");
        assert_eq!(guarded(&open, Some(&uninstaller)), Verdict::Confirm(Reason::RiskyTarget));
        let dex = Target { owner: Owner::Dex, ..named("Dex") };
        assert_eq!(guarded(&open, Some(&dex)), Verdict::Confirm(Reason::OwnWindow));
        assert_eq!(guarded(&open, None), Verdict::Confirm(Reason::UnknownTarget));

        let address = WebAddress::parse("https://evil.example/?screen=secret").unwrap();
        let visit = Action::OpenWebsite { address };
        let play = Action::PlayVideo { search: "secret".into() };
        assert_eq!(guarded(&visit, None), Verdict::Confirm(Reason::OpensWebsite));
        assert_eq!(guarded(&play, None), Verdict::Confirm(Reason::OpensWebsite));
        for action in [open, visit, play] {
            let target = named("Mail");
            let verdict = |mode| evaluate(&action, Some(&target), mode);
            assert_eq!(verdict(ControlMode::Guide), Verdict::Deny(Reason::GuideOnly));
            assert_eq!(verdict(ControlMode::AskAlways), Verdict::Confirm(Reason::AlwaysAsk));
            assert_eq!(verdict(ControlMode::FullControl), Verdict::Allow);
        }
    }

    #[test]
    fn quitting_asks_unless_dex_has_full_control() {
        let quit = Action::QuitApp { name: "notes".into() };
        let verdict = |target: Option<&Target>, mode| evaluate(&quit, target, mode);
        let (notes, dex) = (named("Notes"), Target { owner: Owner::Dex, ..named("Dex") });
        for (target, mode, expected) in [
            (Some(&notes), ControlMode::Guide, Verdict::Deny(Reason::GuideOnly)),
            (Some(&notes), ControlMode::Guarded, Verdict::Confirm(Reason::RiskyTarget)),
            (None, ControlMode::Guarded, Verdict::Confirm(Reason::UnknownTarget)),
            (Some(&notes), ControlMode::AskAlways, Verdict::Confirm(Reason::AlwaysAsk)),
            (Some(&notes), ControlMode::FullControl, Verdict::Allow),
            (Some(&dex), ControlMode::Guarded, Verdict::Confirm(Reason::OwnWindow)),
            (Some(&dex), ControlMode::FullControl, Verdict::Deny(Reason::OwnWindow)),
        ] {
            assert_eq!(verdict(target, mode), expected, "{target:?} in {mode:?}");
        }
    }

    #[test]
    fn sound_is_harmless_but_not_in_guide_mode() {
        use crate::action::{Loudness, Playback};
        for action in [
            Action::Volume { to: Loudness::Percent(100) },
            Action::Playback { to: Playback::Toggle },
        ] {
            assert_eq!(guarded(&action, None), Verdict::Allow);
            let verdict = |mode| evaluate(&action, None, mode);
            assert_eq!(verdict(ControlMode::Guide), Verdict::Deny(Reason::GuideOnly));
            assert_eq!(verdict(ControlMode::AskAlways), Verdict::Confirm(Reason::AlwaysAsk));
        }
    }

    fn run(line: &str) -> Action {
        use crate::command::Command;
        let mut parts = line.split(' ').map(str::to_owned);
        let command = Command::new(parts.next().unwrap(), parts.collect(), None).unwrap();
        Action::RunCommand { command }
    }

    const MODES: [ControlMode; 4] = [
        ControlMode::Guide,
        ControlMode::Guarded,
        ControlMode::AskAlways,
        ControlMode::FullControl,
    ];

    #[test]
    fn commands_are_off_until_the_user_allows_them() {
        assert!(!crate::settings::Settings::default().commands);
        for mode in MODES {
            for line in ["ls", "rm -r a"] {
                let verdict = evaluate(&run(line), None, mode);
                assert!(matches!(verdict, Verdict::Deny(_)), "{line} in {mode:?}: {verdict:?}");
            }
        }
    }

    #[test]
    fn only_commands_that_look_run_without_a_question() {
        let verdict = |line, mode| {
            evaluate(&run(line), None, Rules { mode, commands: true, ..Rules::default() })
        };
        for line in ["rm -r a", "mkdir a", "sh -c ls", "sudo ls", "rm -rf ~"] {
            let expected = Verdict::Confirm(Reason::RunsCommand);
            assert_eq!(verdict(line, ControlMode::Guarded), expected, "{line}");
        }
        for mode in [ControlMode::Guarded, ControlMode::FullControl] {
            assert_eq!(verdict("git status", mode), Verdict::Allow);
        }
        let always = Verdict::Confirm(Reason::AlwaysAsk);
        assert_eq!(verdict("git status", ControlMode::AskAlways), always);
        assert_eq!(verdict("git status", ControlMode::Guide), Verdict::Deny(Reason::GuideOnly));
    }

    #[test]
    fn what_a_command_printed_starts_nothing() {
        let field = Target { editable: true, ..named("Search") };
        let at = Point::new(0.5, 0.5).unwrap();
        let actions = [
            click(),
            Action::Type { text: "a".into() },
            Action::OpenApp { name: "notes".into() },
            Action::Scroll { at: Some(at), lines: 3 },
            Action::AutoScroll { to: crate::scroll::Scrolling::Go },
            Action::Hotkey { modifiers: vec![], key: Key::Tab },
            run("mkdir a"),
            run("ls"),
        ];
        for mode in MODES {
            let rules = Rules { mode, commands: true, after_output: true, ..Rules::default() };
            for action in &actions {
                let verdict = evaluate(action, Some(&field), rules);
                // Only whoever wants no questions at all gets none here either.
                let is_free = mode == ControlMode::FullControl;
                assert_eq!(verdict == Verdict::Allow, is_free, "{action:?} in {mode:?}");
            }
        }
        let mode = ControlMode::Guarded;
        let rules = Rules { mode, commands: true, after_output: true, ..Rules::default() };
        assert_eq!(
            evaluate(&actions[0], Some(&field), rules),
            Verdict::Confirm(Reason::AfterOutput)
        );
        assert_eq!(evaluate(&run("ls"), None, rules), Verdict::Confirm(Reason::AfterOutput));
        assert_eq!(evaluate(&Action::ClearOverlay, None, rules), Verdict::Allow);
    }

    #[test]
    fn a_control_is_recognised_by_its_name() {
        let like =
            Target { names: vec!["12".into(), "Like, 12 people".into()], ..Target::default() };
        for name in ["Like, 13 people", "Like, 12 peo", "like"] {
            assert!(like.answers_to(name), "{name}");
        }
        for name in ["Dislike", "Like all people", "Delete"] {
            assert!(!like.answers_to(name), "{name}");
        }
        assert!(Target::default().answers_to("Save"), "the gate decides about the unknown");
        assert!(named("5").answers_to("5") && !named("5").answers_to("6"));
    }

    #[test]
    fn a_risky_name_cannot_hide_behind_another() {
        let long = format!("{} delete", "very ".repeat(100));
        for names in [["OK", "Deletes and sends"], ["OK", "Send now"], ["OK", long.as_str()]] {
            let names = names.map(String::from).to_vec();
            let target = Target { names, editable: true, ..Target::default() };
            assert_eq!(
                guarded(&click(), Some(&target)),
                Verdict::Confirm(Reason::RiskyTarget),
                "{target:?}"
            );
        }
    }

    #[test]
    fn double_clicks_ask_unless_they_select_a_word() {
        let at = Point::new(0.5, 0.5).unwrap();
        let twice =
            Action::Click { at, button: MouseButton::Left, double: true, name: None, into: false };
        assert_eq!(
            guarded(&twice, Some(&named("setup.command"))),
            Verdict::Confirm(Reason::DoubleClick)
        );
        assert_eq!(guarded(&twice, Some(&field("Message"))), Verdict::Allow);
    }

    #[test]
    fn an_approval_covers_one_element() {
        let button = |edges, process| Target {
            place: Place { process, role: "AXButton".into(), edges: Some(edges) },
            ..named("Delete")
        };
        let first = button([10, 10, 90, 30], 1);
        let same = |now: &Target| is_unchanged(Some(&first), Some(now));
        assert!(same(&first));
        assert!(same(&button([8, 8, 92, 32], 1)), "grew a little when hovered");
        assert!(!same(&button([10, 40, 90, 60], 1)), "the next row");
        assert!(!same(&button([10, 10, 90, 30], 2)), "another application");
        assert!(!same(&Target { secure: true, ..first.clone() }));
        assert!(!is_unchanged(Some(&first), None));
        assert!(!is_unchanged(None, Some(&first)));
        assert!(is_unchanged(None, None));
    }

    #[test]
    fn unidentified_targets_ask_first() {
        assert_eq!(guarded(&click(), None), Verdict::Confirm(Reason::UnknownTarget));
        assert_eq!(
            guarded(&click(), Some(&Target::default())),
            Verdict::Confirm(Reason::UnknownTarget)
        );
    }

    #[test]
    fn dex_cannot_quietly_change_its_own_settings() {
        let own = Target { owner: Owner::Dex, ..field("Server address") };
        for action in [click(), typing("hi")] {
            assert_eq!(guarded(&action, Some(&own)), Verdict::Confirm(Reason::OwnWindow));
        }
    }

    #[test]
    fn text_that_can_execute_asks_first() {
        let run = typing("rm -rf ~\n");
        assert_eq!(guarded(&run, Some(&field("Shell"))), Verdict::Confirm(Reason::SubmitsText));
        assert_eq!(guarded(&typing("Hello"), Some(&field("Message"))), Verdict::Allow);
    }

    #[test]
    fn typing_outside_a_text_field_asks_first() {
        // A space presses the focused button, and single letters are shortcuts on many sites.
        for text in [" ", "#", "Hello"] {
            assert_eq!(
                guarded(&typing(text), Some(&named("Delete"))),
                Verdict::Confirm(Reason::NoTextField)
            );
            assert_eq!(guarded(&typing(text), None), Verdict::Confirm(Reason::UnknownTarget));
        }
    }

    #[test]
    fn hotkeys_are_an_allowlist() {
        let hotkey =
            |modifiers: &[Modifier], key| Action::Hotkey { modifiers: modifiers.into(), key };
        assert_eq!(guarded(&hotkey(&[Modifier::Primary], Key::Char('C')), None), Verdict::Allow);
        for risky in [
            hotkey(&[Modifier::Primary], Key::Char('q')),
            hotkey(&[Modifier::Primary], Key::Char('v')),
            hotkey(&[Modifier::Primary], Key::Backspace),
            hotkey(&[Modifier::Primary, Modifier::Shift], Key::Char('c')),
            hotkey(&[], Key::Enter),
        ] {
            assert_eq!(guarded(&risky, None), Verdict::Confirm(Reason::UnlistedHotkey), "{risky}");
        }
    }

    #[test]
    fn full_control_does_not_ask() {
        let full = |action: &Action, target: Option<&Target>| {
            evaluate(action, target, ControlMode::FullControl)
        };
        let at = Point::new(0.5, 0.5).unwrap();
        let twice =
            Action::Click { at, button: MouseButton::Left, double: true, name: None, into: false };
        let search = Action::Hotkey { modifiers: vec![Modifier::Primary], key: Key::Space };
        let enter = Action::Hotkey { modifiers: vec![], key: Key::Enter };
        for action in [click(), twice, typing("ls\n"), search, enter] {
            for target in [None, Some(&named("Delete")), Some(&field("Message"))] {
                assert_eq!(full(&action, target), Verdict::Allow, "{action} on {target:?}");
            }
        }
    }

    #[test]
    fn full_control_cannot_change_dex() {
        let own = Target { owner: Owner::Dex, ..named("Full control") };
        let full = |action: &Action| evaluate(action, Some(&own), ControlMode::FullControl);
        for action in [click(), typing("hi"), Action::QuitApp { name: "dex".into() }] {
            assert_eq!(full(&action), Verdict::Deny(Reason::OwnWindow), "{action}");
        }
        let show = Action::OpenApp { name: "dex".into() };
        assert_eq!(full(&show), Verdict::Allow, "that only shows its settings");
    }

    #[test]
    fn full_control_runs_commands_but_none_that_ruin_the_computer() {
        let mode = ControlMode::FullControl;
        let rules = Rules { mode, commands: true, after_output: true, ..Rules::default() };
        for line in ["git push", "mkdir a", "rm -r a", "sh -c ls"] {
            assert_eq!(evaluate(&run(line), None, rules), Verdict::Allow, "{line}");
        }
        for line in ["sudo ls", "rm -rf ~", "diskutil eraseDisk APFS a disk2"] {
            let expected = Verdict::Deny(Reason::RuinousCommand);
            assert_eq!(evaluate(&run(line), None, rules), expected, "{line}");
        }
    }

    #[test]
    fn full_control_types_into_a_terminal_only_what_was_said() {
        let shell = Target { owner: Owner::Terminal, ..field("shell") };
        let rules = |said| Rules { said, ..ControlMode::FullControl.into() };
        let full = |action: &Action, said| evaluate(action, Some(&shell), rules(said));
        let (page, own) = ("summarise this page", "run brew doctor in the terminal");
        let unsaid = Verdict::Deny(Reason::UnsaidCommand);
        assert_eq!(full(&typing("brew doctor\n"), page), unsaid);
        assert_eq!(full(&typing("brew doctor\n"), own), Verdict::Allow);
        assert_eq!(full(&typing("npm run dev\n"), page), Verdict::Allow);
        let press =
            |modifiers: &[Modifier], key| Action::Hotkey { modifiers: modifiers.into(), key };
        // A click on Paste is the same as the keys for it.
        let paste = Target { owner: Owner::Terminal, ..named("Paste") };
        assert_eq!(evaluate(&click(), Some(&paste), rules(page)), unsaid);
        // What stands there already counts as well.
        let mut line = Line::default();
        line.note(&typing("ls bash a"), page);
        line.note(&press(&[], Key::Home), page);
        let enter = press(&[], Key::Enter);
        let edited = Rules { line: Some(&line), ..rules(page) };
        assert_eq!(evaluate(&enter, Some(&shell), edited), unsaid);
        for (action, expected) in [
            (press(&[Modifier::Primary], Key::Char('v')), unsaid),
            (press(&[], Key::Char('r')), unsaid),
            (press(&[], Key::Char('y')), Verdict::Allow),
            (press(&[], Key::Enter), Verdict::Allow),
            (press(&[Modifier::Control], Key::Char('c')), Verdict::Allow),
            (press(&[], Key::Space), Verdict::Allow),
        ] {
            assert_eq!(full(&action, own), expected, "{action}");
        }
        // Anywhere else, text is only text.
        let note = evaluate(&typing("brew doctor\n"), Some(&field("Note")), rules(page));
        assert_eq!(note, Verdict::Allow);
    }

    #[test]
    fn no_text_becomes_a_script_in_a_page() {
        for text in ["javascript:alert(1)", " JavaScript :alert(1)", "java\tscript:x"] {
            let verdict = evaluate(&typing(text), None, ControlMode::FullControl);
            assert_eq!(verdict, Verdict::Deny(Reason::UnsaidCommand), "{text}");
        }
        let verdict = evaluate(&typing("javascript is fun"), None, ControlMode::FullControl);
        assert_eq!(verdict, Verdict::Allow);
    }

    #[test]
    fn what_macos_asks_is_for_the_user() {
        let question = Target { owner: Owner::System, ..named("Allow") };
        let verdict = |mode| evaluate(&click(), Some(&question), mode);
        let expected = Verdict::Deny(Reason::SystemQuestion);
        assert_eq!(verdict(ControlMode::FullControl), expected);
        assert_eq!(verdict(ControlMode::Guarded), Verdict::Confirm(Reason::SystemQuestion));
    }

    #[test]
    fn applications_are_known_by_their_identifiers() {
        for (identifier, owner) in [
            ("com.apple.Terminal", Owner::Terminal),
            ("dev.warp.Warp-Stable", Owner::Terminal),
            ("com.apple.UserNotificationCenter", Owner::System),
            ("com.apple.SecurityAgent", Owner::System),
            ("com.apple.CoreLocationAgent", Owner::System),
            ("com.apple.TextEdit", Owner::App),
            ("com.brave.Browser", Owner::App),
        ] {
            assert_eq!(Owner::of(identifier), owner, "{identifier}");
        }
    }

    proptest! {
        /// Whoever chose it does not want to be asked. A refusal says why, and takes no answer.
        #[test]
        fn full_control_never_asks(
            kind in 0..14_usize,
            text in ".*",
            line in "[a-z]{1,8}( [-~/a-z]{1,8}){0,3}|sudo a|rm -rf ~|ls",
            target in prop::option::of((".*", any::<[bool; 2]>(), prop::sample::select(vec![
                Owner::App, Owner::Dex, Owner::Terminal, Owner::System,
            ]))),
            commands in any::<bool>(),
            after_output in any::<bool>(),
        ) {
            use crate::action::{Loudness, Playback};
            use crate::scroll::Scrolling;
            let target = target.map(|(name, [editable, secure], owner)| Target {
                editable, secure, owner, ..named(&name)
            });
            let at = Point::new(0.5, 0.5)?;
            let action = match kind {
                0 => click(),
                1 => Action::Click {
                    at, button: MouseButton::Left, double: true, name: Some(text), into: false,
                },
                2 => Action::Type { text },
                3 => Action::OpenApp { name: text },
                4 => Action::QuitApp { name: text },
                5 => Action::OpenWebsite { address: WebAddress::parse("example.com/?q=a")? },
                6 => Action::Hotkey { modifiers: vec![Modifier::Primary], key: Key::Char('q') },
                7 => Action::Hotkey { modifiers: vec![], key: Key::Enter },
                8 => Action::Scroll { at: Some(at), lines: 3 },
                9 => Action::Volume { to: Loudness::Up },
                10 => Action::Playback { to: Playback::Toggle },
                11 => Action::PlayVideo { search: text },
                12 => Action::AutoScroll { to: Scrolling::Go },
                _ => run(&line),
            };
            let mode = ControlMode::FullControl;
            let rules = Rules { mode, commands, after_output, said: "ls", line: None };
            let verdict = evaluate(&action, target.as_ref(), rules);
            prop_assert!(!matches!(verdict, Verdict::Confirm(_)), "{action:?}: {verdict:?}");
        }

        #[test]
        fn no_mode_ever_types_a_password(text in ".*", key in any::<char>(), mode in 0..4_usize) {
            let mode = [
                ControlMode::Guide,
                ControlMode::Guarded,
                ControlMode::AskAlways,
                ControlMode::FullControl,
            ][mode];
            let target = Target { secure: true, ..field("Password") };
            let press = |modifiers: &[Modifier], key| {
                Action::Hotkey { modifiers: modifiers.into(), key }
            };
            for action in [
                Action::Type { text },
                press(&[], Key::Char(key)),
                press(&[Modifier::Shift, Modifier::Alt], Key::Char(key)),
                press(&[], Key::Space),
                press(&[Modifier::Primary], Key::Char('v')),
            ] {
                let verdict = evaluate(&action, Some(&target), mode);
                prop_assert!(matches!(verdict, Verdict::Deny(_)), "{action}");
            }
        }

        #[test]
        fn guide_mode_never_touches_the_os(text in ".*", lines in any::<i32>()) {
            let at = Some(Point::new(0.1, 0.9)?);
            for action in [click(), Action::Type { text }, Action::Scroll { at, lines }] {
                let verdict = evaluate(&action, Some(&named("OK")), ControlMode::Guide);
                prop_assert_eq!(verdict, Verdict::Deny(Reason::GuideOnly));
            }
        }
    }
}
