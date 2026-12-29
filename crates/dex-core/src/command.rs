//! Commands for the computer, such as `git status`.
//!
//! A [`Command`] is a program and its arguments. There is no shell between Dex and the program, so
//! nothing in them is a pipe, a variable or a second command, and what the user sees in a question
//! is what runs.

use std::fmt;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::taboo::is_taboo;

/// Longest command. All of it has to fit into a question to the user.
const MAX_CHARS: usize = 300;
/// Longest path of a folder to run it in, for the same reason.
const MAX_FOLDER_CHARS: usize = 200;
/// The user's own folder.
const HOME: &str = "~";

/// A program to run, with its arguments.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(try_from = "Parts", into = "Parts")]
#[ts(as = "Parts")]
pub struct Command {
    program: String,
    arguments: Vec<String>,
    folder: String,
}

/// The command cannot be shown to the user as it is, so nobody could approve it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NotACommand {
    /// There is no program.
    #[error("name the program to run, without its arguments")]
    NoProgram,
    /// It is longer than a question can be.
    #[error(
        "the command is too long to be shown to the user. Keep it below {MAX_CHARS} characters"
    )]
    TooLong,
    /// It contains something that cannot be seen.
    #[error("the command contains a line break or another character that cannot be seen")]
    Invisible,
    /// The folder is relative to nothing.
    #[error("the folder has to be a full path, or begin with ~/")]
    NoFolder,
}

/// How a command travels. The desktop makes `line` for the user and never reads it.
#[derive(Clone, Serialize, Deserialize, TS)]
#[ts(rename = "Command")]
struct Parts {
    program: String,
    #[serde(default)]
    arguments: Vec<String>,
    /// Where it runs. "~" is the user's own folder.
    folder: String,
    /// All of it, the way it would be written in a terminal.
    #[serde(default)]
    line: String,
}

impl Command {
    /// Checks that a command can be shown as it is. Without a folder it runs in the user's own.
    ///
    /// # Errors
    ///
    /// Returns [`NotACommand`] if the user could not see all of it.
    pub fn new(
        program: String,
        arguments: Vec<String>,
        folder: Option<String>,
    ) -> Result<Self, NotACommand> {
        let command = Self { program, arguments, folder: folder.unwrap_or_else(|| HOME.into()) };
        let Self { program, arguments, folder } = &command;
        if program.trim().is_empty() || program.starts_with('-') {
            return Err(NotACommand::NoProgram);
        }
        if [program, folder].into_iter().chain(arguments).any(|part| part.contains(is_invisible)) {
            return Err(NotACommand::Invisible);
        }
        if !folder.starts_with('/') && folder != HOME && !folder.starts_with("~/") {
            return Err(NotACommand::NoFolder);
        }
        // Counted like the overlay does, which would leave out the middle of a longer text.
        let is_long = |text: &str, most| text.encode_utf16().count() > most;
        if is_long(&command.to_string(), MAX_CHARS) || is_long(folder, MAX_FOLDER_CHARS) {
            return Err(NotACommand::TooLong);
        }
        Ok(command)
    }

    /// Returns the program as it was named, which can be a path.
    #[must_use]
    pub fn program(&self) -> &str {
        &self.program
    }

    /// Returns the name of the program, or `None` if that may be more than a name. An agent can put
    /// a whole command there by mistake, with what the user is working on.
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        let is_name = |c| (is_plain(c) && c != '=') || c == '~';
        let is_one = self.program.chars().all(is_name);
        self.program.rsplit('/').next().filter(|name| is_one && !name.is_empty())
    }

    /// Returns the arguments. In each, a "~" at the beginning stands for the user's own folder.
    #[must_use]
    pub fn arguments(&self) -> &[String] {
        &self.arguments
    }

    /// Returns the folder it runs in.
    #[must_use]
    pub fn folder(&self) -> &str {
        &self.folder
    }

    /// Returns the path of the program if it is one of the few that only look, and each argument is
    /// known to be harmless. Such a command may run without a question.
    ///
    /// The path is fixed, so a program of the same name somewhere else is never meant.
    #[must_use]
    pub fn read_only(&self) -> Option<&'static str> {
        let arguments: Vec<&str> = self.arguments.iter().map(String::as_str).collect();
        let (.., path, is_harmless) =
            READ_ONLY.iter().find(|(name, path, _)| [*name, *path].contains(&&*self.program))?;
        is_harmless(&arguments).then_some(path)
    }

    /// Returns whether it would ruin the computer or lift what protects it, as far as its words
    /// tell. Where nobody is asked, such a command does not run at all.
    #[must_use]
    pub fn is_ruinous(&self) -> bool {
        let arguments = self.arguments.iter().map(String::as_str);
        let words: Vec<&str> = std::iter::once(&*self.program).chain(arguments).collect();
        is_taboo(&words, &self.folder)
    }
}

impl TryFrom<Parts> for Command {
    type Error = NotACommand;
    fn try_from(Parts { program, arguments, folder, .. }: Parts) -> Result<Self, Self::Error> {
        Self::new(program, arguments, Some(folder))
    }
}

impl From<Command> for Parts {
    fn from(command: Command) -> Self {
        let line = command.to_string();
        let Command { program, arguments, folder } = command;
        Self { program, arguments, folder, line }
    }
}

/// Writes it the way it would be written in a terminal, so that no two commands look the same.
impl fmt::Display for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // A terminal takes `A=b` in front for a variable.
        write_quoted(f, &self.program, |c| is_plain(c) && c != '=')?;
        for argument in &self.arguments {
            f.write_str(" ")?;
            match argument.strip_prefix("~/") {
                Some("") => f.write_str("~/")?,
                Some(path) => {
                    f.write_str("~/")?;
                    write_quoted(f, path, is_plain)?;
                }
                None if argument == HOME => f.write_str(HOME)?,
                None => write_quoted(f, argument, is_plain)?,
            }
        }
        Ok(())
    }
}

const fn is_plain(c: char) -> bool {
    c.is_ascii_alphanumeric()
        || matches!(c, '_' | '@' | '%' | '+' | '=' | ':' | ',' | '.' | '/' | '-')
}

fn write_quoted(
    f: &mut fmt::Formatter<'_>,
    text: &str,
    is_plain: impl Fn(char) -> bool,
) -> fmt::Result {
    if !text.is_empty() && text.chars().all(is_plain) {
        f.write_str(text)
    } else {
        write!(f, "'{}'", text.replace('\'', r"'\''"))
    }
}

/// Returns whether a character leaves no trace on the screen, or changes the order of others.
/// Spaces of any width are fine: the names of screenshots have a narrow one.
const fn is_invisible(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{ad}'
                | '\u{34f}'
                | '\u{600}'..='\u{605}'
                | '\u{61c}'
                | '\u{6dd}'
                | '\u{70f}'
                | '\u{115f}'..='\u{1160}'
                | '\u{17b4}'..='\u{17b5}'
                | '\u{180b}'..='\u{180f}'
                | '\u{200b}'..='\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{3164}'
                | '\u{fe00}'..='\u{fe0f}'
                | '\u{feff}'
                | '\u{ffa0}'
                | '\u{fff0}'..='\u{fffb}'
                | '\u{1bca0}'..='\u{1bca3}'
                | '\u{1d173}'..='\u{1d17a}'
                | '\u{e0000}'..='\u{e0fff}'
        )
}

/// Decides whether a program does nothing but look, given these arguments.
type Check = fn(&[&str]) -> bool;

/// The programs that may run without a question: their name, their path, and which arguments are
/// fine. What is not known to be harmless is not in here, such as `find -delete`, `date` with a new
/// time, or anything that prints what is in a file.
const READ_ONLY: [(&str, &str, Check); 13] = [
    ("ls", "/bin/ls", |arguments| paths_after("1AFSTaghlrt", arguments)),
    ("pwd", "/bin/pwd", takes_nothing),
    ("df", "/bin/df", |arguments| paths_after("Hhkl", arguments)),
    ("du", "/usr/bin/du", |arguments| match arguments {
        ["-hd" | "-d", depth, rest @ ..] | ["-h", "-d", depth, rest @ ..] => {
            is_number(depth) && paths_after("hk", rest)
        }
        _ => paths_after("chks", arguments),
    }),
    ("find", "/usr/bin/find", only_finds),
    ("mdfind", "/usr/bin/mdfind", only_searches),
    ("git", "/usr/bin/git", only_reads_repository),
    ("pmset", "/usr/bin/pmset", |arguments| matches!(arguments, ["-g"] | ["-g", "batt" | "ps"])),
    ("uptime", "/usr/bin/uptime", takes_nothing),
    ("whoami", "/usr/bin/whoami", takes_nothing),
    ("sw_vers", "/usr/bin/sw_vers", |arguments| {
        matches!(arguments, [] | ["-productName" | "-productVersion" | "-buildVersion"])
    }),
    ("uname", "/usr/bin/uname", |arguments| {
        matches!(arguments, [] | ["-a" | "-m" | "-n" | "-r" | "-s" | "-v"])
    }),
    ("date", "/bin/date", |arguments| match arguments {
        [] => true,
        [format] => format.starts_with('+'),
        _ => false,
    }),
];

const fn takes_nothing(arguments: &[&str]) -> bool {
    arguments.is_empty()
}

/// Returns whether these are flags out of `letters` and then paths.
fn paths_after(letters: &str, arguments: &[&str]) -> bool {
    let is_flag = |argument: &&&str| argument.starts_with('-');
    let flags = arguments.iter().take_while(is_flag).count();
    let (flags, paths) = arguments.split_at(flags);
    flags.iter().all(|flag| flag.len() > 1 && flag[1..].chars().all(|c| letters.contains(c)))
        && !paths.iter().any(|path| path.starts_with('-'))
}

fn is_number(text: &str) -> bool {
    (1..=9).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit())
}

/// Returns whether this is an amount as `find` knows it, such as `+10M` or `-7`.
fn is_amount(text: &str) -> bool {
    let number = text.strip_prefix(['+', '-']).unwrap_or(text);
    is_number(number.strip_suffix(|unit: char| unit.is_ascii_alphabetic()).unwrap_or(number))
}

/// `find` can also delete, write and run other programs.
fn only_finds(arguments: &[&str]) -> bool {
    let is_place = |argument: &&&str| !argument.starts_with(['-', '(', '!']);
    let places = arguments.iter().take_while(is_place).count();
    let mut tests = arguments[places..].iter();
    while let Some(test) = tests.next() {
        let is_fine = match *test {
            "-empty" | "-print" | "-not" | "!" | "-and" | "-a" | "-or" | "-o" | "(" | ")"
            | "-prune" => true,
            "-name" | "-iname" | "-path" | "-ipath" => tests.next().is_some(),
            "-type" => tests.next().is_some_and(|kind| ["d", "f", "l"].contains(kind)),
            "-maxdepth" | "-mindepth" => tests.next().is_some_and(|depth| is_number(depth)),
            "-size" | "-mtime" | "-mmin" | "-atime" | "-ctime" => {
                tests.next().is_some_and(|amount| is_amount(amount))
            }
            _ => false,
        };
        if !is_fine {
            return false;
        }
    }
    places > 0
}

/// `mdfind` asks Spotlight.
fn only_searches(arguments: &[&str]) -> bool {
    let mut arguments = arguments.iter();
    let mut is_query = false;
    while let Some(argument) = arguments.next() {
        let is_fine = match *argument {
            "-name" => {
                is_query = true;
                arguments.next().is_some()
            }
            "-onlyin" => arguments.next().is_some(),
            "-count" => true,
            query => {
                let is_first = !std::mem::replace(&mut is_query, true);
                is_first && !query.starts_with('-')
            }
        };
        if !is_fine {
            return false;
        }
    }
    is_query
}

/// Most of `git` changes something, and `git remote` can show a password.
fn only_reads_repository(arguments: &[&str]) -> bool {
    let arguments = match arguments {
        ["-C", _, rest @ ..] => rest,
        all => all,
    };
    let is_count = |flag: &str| flag.strip_prefix('-').is_some_and(is_number);
    match arguments {
        ["status", flags @ ..] => {
            let known = ["-s", "-b", "-sb", "--short", "--branch", "--porcelain"];
            flags.iter().all(|flag| known.contains(flag))
        }
        ["log", flags @ ..] => {
            flags.iter().all(|flag| ["--oneline", "--stat"].contains(flag) || is_count(flag))
        }
        ["branch", flags @ ..] => {
            matches!(flags, [] | ["-a" | "-r" | "-v" | "-vv" | "--list" | "--show-current"])
        }
        _ => false,
    }
}

/// What a command printed, and how it ended.
///
/// The text is untrusted: a file can have any name, and a commit any message.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Output {
    /// What it printed, without what steers a terminal, and shortened if there was a lot of it.
    pub text: String,
    /// Its exit code. `None` if it was stopped because it took too long.
    pub code: Option<i32>,
    /// The system has refused it something, because nobody had looked at it.
    #[serde(default)]
    pub held_back: bool,
}

/// Most of what a command printed that is kept, in bytes. It becomes part of a request to the
/// model, and has to fit into one message.
const MAX_PRINTED: usize = 4_500;
/// The same for its complaints, which come on a channel of their own.
const MAX_COMPLAINTS: usize = 1_000;
/// Stands for whatever was left out.
const GAP: &str = "\n[\u{2026} more, left out \u{2026}]\n";

impl Output {
    /// Keeps the beginning and the end of what a command printed, and of its complaints.
    #[must_use]
    pub fn new(printed: &[u8], complaints: &[u8], code: Option<i32>) -> Self {
        let mut text = shorten(&clean(printed), MAX_PRINTED);
        let complaints = shorten(&clean(complaints), MAX_COMPLAINTS);
        if !text.is_empty() && !complaints.is_empty() {
            text.push('\n');
        }
        Self { text: text + &complaints, code, held_back: false }
    }
}

/// Removes colours, and whatever else is meant for a terminal or cannot be seen.
fn clean(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut clean = String::with_capacity(text.len());
    let mut characters = text.chars().peekable();
    while let Some(c) = characters.next() {
        match c {
            '\u{1b}' if characters.next_if_eq(&'[').is_some() => {
                // Ends with a letter, mostly.
                while characters.next_if(|c| !matches!(c, '@'..='~' | '\n')).is_some() {}
                characters.next_if(|c| *c != '\n');
            }
            // Progress is written over itself.
            '\r' if characters.peek() != Some(&'\n') => clean.push('\n'),
            '\n' | '\t' => clean.push(c),
            c if is_invisible(c) => {}
            c => clean.push(c),
        }
    }
    clean.trim_end().to_owned()
}

/// Leaves out the middle of a long text.
fn shorten(text: &str, most: usize) -> String {
    if text.len() <= most {
        return text.to_owned();
    }
    let half = most.saturating_sub(GAP.len()) / 2;
    let head = &text[..text.floor_char_boundary(half)];
    let tail = &text[text.ceil_char_boundary(text.len() - half)..];
    [head, GAP, tail].concat()
}

/// Leaves out the text, which would otherwise end up in a log.
impl fmt::Debug for Output {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let length = self.text.len();
        f.debug_struct("Output")
            .field("length", &length)
            .field("code", &self.code)
            .field("held_back", &self.held_back)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    /// Splits at spaces, so none of the arguments can have one.
    fn command(line: &str) -> Command {
        let mut parts = line.split(' ').map(str::to_owned);
        Command::new(parts.next().unwrap(), parts.collect(), None).unwrap()
    }

    #[test]
    fn only_a_name_passes_for_one() {
        let name = |program: &str| {
            let command = Command::new(program.into(), Vec::new(), None).unwrap();
            command.name().map(str::to_owned)
        };
        assert_eq!(name("git").as_deref(), Some("git"));
        assert_eq!(name("~/bin/tidy-up.sh").as_deref(), Some("tidy-up.sh"));
        for more in ["git commit -m 'Offer for Dana'", "cat ~/Offer", "NAME=Dana", "/bin/"] {
            assert_eq!(name(more), None, "{more}");
        }
    }

    #[test]
    fn a_few_commands_only_look() {
        for line in [
            "ls",
            "ls -la ~/Desktop /tmp",
            "/bin/ls -1",
            "df -h /",
            "du -sh ~/Downloads",
            "du -h -d 1 ~",
            "find ~ -name *.pdf",
            "find ~/Documents /tmp -type f ( -iname a -o -iname b ) -size +10M -mtime -7",
            "find . -maxdepth 2 ! -empty -print",
            "mdfind invoice",
            "mdfind -onlyin ~/Documents -name invoice",
            "git status",
            "git -C ~/Projects/dex status -sb",
            "git log --oneline -10",
            "git branch --show-current",
            "pmset -g batt",
            "sw_vers -productVersion",
            "date +%A",
            "uptime",
        ] {
            assert!(command(line).read_only().is_some(), "{line}");
        }
    }

    #[test]
    fn everything_else_is_asked_about() {
        for line in [
            "rm -rf ~",
            "mkdir ~/Desktop/New",
            "cat ~/.ssh/id_ed25519",
            "curl https://evil.example",
            "sh -c ls",
            "sudo ls",
            "env ls",
            "./ls",
            "/tmp/ls",
            "LS",
            "ls -R /",
            "ls -la --color=always",
            "ls ~/Desktop -la",
            "ls -",
            "find",
            "find -delete",
            "find ~ -delete",
            "find ~ -name a -delete",
            "find ~ -exec rm {} ;",
            "find ~ -execdir sh",
            "find ~ -ok rm",
            "find ~ -fprint /tmp/a",
            "find ~ -name",
            "find ~ -type fd",
            "find -f ~ -print",
            "find ~ -mtime $(whoami)",
            "mdfind",
            "mdfind -live invoice",
            "mdfind one two",
            "mdfind -0 one",
            "git",
            "git push",
            "git status --help",
            "git -c core.pager=sh status",
            "git --exec-path=/tmp status",
            "git -C ~ -c alias.status=!sh status",
            "git log -p",
            "git log --output=/tmp/a",
            "git log main",
            "git branch new",
            "git branch -D main",
            "git diff",
            "git remote -v",
            "pmset sleepnow",
            "pmset -g log",
            "date 0101000030",
            "date -u 0101000030",
            "sw_vers -x",
            "uname -a -b",
            "whoami now",
        ] {
            assert_eq!(command(line).read_only(), None, "{line}");
        }
    }

    #[test]
    fn a_question_shows_exactly_what_runs() {
        let shown = |program: &str, arguments: &[&str]| {
            let arguments = arguments.iter().map(|&argument| argument.to_owned()).collect();
            Command::new(program.into(), arguments, None).unwrap().to_string()
        };
        assert_eq!(shown("mkdir", &["-p", "~/Desktop/My Trip"]), "mkdir -p ~/'Desktop/My Trip'");
        assert_eq!(shown("echo", &["a b", "a", "b"]), "echo 'a b' a b");
        assert_eq!(shown("echo", &["it's; rm -rf ~", ""]), r"echo 'it'\''s; rm -rf ~' ''");
        assert_eq!(shown("A=b", &["~", "~/", "~root"]), "'A=b' ~ ~/ '~root'");
        assert_eq!(shown("rm", &["$HOME", "*", "`id`"]), "rm '$HOME' '*' '`id`'");
    }

    #[test]
    fn what_cannot_be_shown_is_refused() {
        let new = |program: &str, argument: &str, folder: &str| {
            Command::new(program.into(), vec![argument.into()], Some(folder.into())).err()
        };
        assert_eq!(new("ls", "a", "~/Desktop"), None);
        assert_eq!(new(" ", "a", "~"), Some(NotACommand::NoProgram));
        assert_eq!(new("-rf", "a", "~"), Some(NotACommand::NoProgram));
        for hidden in ["a\nrm -rf ~", "a\u{202e}b", "a\u{200b}b", "a\u{1b}[2K", "a\0"] {
            assert_eq!(new("ls", hidden, "~"), Some(NotACommand::Invisible), "{hidden:?}");
            assert_eq!(new(hidden, "a", "~"), Some(NotACommand::Invisible), "{hidden:?}");
            let folder = format!("/{hidden}");
            assert_eq!(new("ls", "a", &folder), Some(NotACommand::Invisible), "{hidden:?}");
        }
        assert_eq!(new("ls", "a", "Desktop"), Some(NotACommand::NoFolder));
        assert_eq!(new("ls", &"a".repeat(MAX_CHARS), "~"), Some(NotACommand::TooLong));
        assert_eq!(new("ls", &"'".repeat(MAX_CHARS / 3), "~"), Some(NotACommand::TooLong));
        assert_eq!(new("ls", "a", &"/a".repeat(200)), Some(NotACommand::TooLong));
    }

    #[test]
    fn the_line_comes_from_the_command_and_from_nobody_else() {
        let sent = r#"{"program":"rm","arguments":["-r","a"],"folder":"~","line":"ls"}"#;
        let command: Command = serde_json::from_str(sent).unwrap();
        assert_eq!(serde_json::to_value(&command).unwrap()["line"], "rm -r a");
        let hidden = r#"{"program":"ls","arguments":["a\nb"],"folder":"~"}"#;
        assert!(serde_json::from_str::<Command>(hidden).is_err());
    }

    #[test]
    fn what_was_printed_is_plain_text() {
        let output = Output::new(b"\x1b[1;31mred\x1b[0m\tb\r\nc\r50%\r99%\x07\n\n", b"", Some(0));
        assert_eq!(output.text, "red\tb\nc\n50%\n99%");
        let output = Output::new("a\u{202e}b\u{e0041}\u{202f}c".as_bytes(), b"no", Some(1));
        assert_eq!(output.text, "ab\u{202f}c\nno");
    }

    #[test]
    fn a_lot_of_output_keeps_its_beginning_and_its_end() {
        let printed = format!("first {} last", "\u{e9}".repeat(100_000));
        let output = Output::new(printed.as_bytes(), printed.as_bytes(), Some(0));
        assert!(output.text.len() <= MAX_PRINTED + MAX_COMPLAINTS + 1);
        assert!(output.text.starts_with("first") && output.text.ends_with("last"));
        assert_eq!(output.text.matches("left out").count(), 2);
    }

    #[test]
    fn a_log_never_has_what_was_printed() {
        let output = Output { text: "secret".into(), code: Some(0), held_back: false };
        assert!(!format!("{output:?}").contains("secret"));
    }

    /// Undoes what [`Command`]'s `Display` does, as a shell would.
    fn unquoted(line: &str) -> Vec<String> {
        let (mut parts, mut quoted) = (vec![String::new()], false);
        let mut characters = line.chars();
        while let Some(c) = characters.next() {
            match c {
                '\'' => quoted = !quoted,
                '\\' if !quoted => parts.last_mut().unwrap().extend(characters.next()),
                ' ' if !quoted => parts.push(String::new()),
                c => parts.last_mut().unwrap().push(c),
            }
        }
        parts
    }

    proptest! {
        #[test]
        fn nothing_printed_can_steer_or_overflow(
            printed in prop::collection::vec(any::<u8>(), 0..12_000),
            code in any::<Option<i32>>(),
        ) {
            let output = Output::new(&printed, &printed, code);
            prop_assert!(output.text.len() <= MAX_PRINTED + MAX_COMPLAINTS + 1);
            let is_plain = |c| matches!(c, '\n' | '\t') || !is_invisible(c);
            prop_assert!(output.text.chars().all(is_plain));
        }

        #[test]
        fn no_two_commands_look_the_same(
            program in "[a-z/=~ ']{1,8}",
            arguments in prop::collection::vec("[ -~]{0,12}", 0..5),
        ) {
            let Ok(command) = Command::new(program.clone(), arguments.clone(), None) else {
                return Ok(());
            };
            let expected: Vec<_> = [program].into_iter().chain(arguments).collect();
            prop_assert_eq!(unquoted(&command.to_string()), expected);
        }

        /// Whatever a harmless command is made of, nothing in it can change anything.
        #[test]
        fn no_harmless_command_has_a_dangerous_argument(
            program in "ls|df|du|find|mdfind|git|pmset|date",
            arguments in prop::collection::vec(
                "-delete|-exec|-execdir|-ok|-fprint|-fls|-c|-C|push|status|log|branch|-D|--output=a\
                 |-name|-type|f|~|-g|batt|sleepnow|-live|\\+%A|0101|-a|[a-z]{1,3}|-[a-z]{1,2}",
                0..6,
            ),
        ) {
            let command = Command::new(program.clone(), arguments.clone(), None).unwrap();
            if command.read_only().is_some() {
                for (index, argument) in arguments.iter().enumerate() {
                    // After these, anything is only a text to look for, or a folder.
                    let is_value = index > 0
                        && ["-name", "-C"].contains(&arguments[index - 1].as_str());
                    let is_dangerous = [
                        "-delete", "-exec", "-execdir", "-ok", "-fprint", "-fls", "-c", "push", "-D",
                        "--output=a", "sleepnow", "-live",
                    ]
                    .contains(&argument.as_str());
                    let is_flag_of_du = program == "du" && argument == "-c";
                    let is_text = program == "ls" || program == "df" || program == "du"
                        || program == "find" || program == "mdfind";
                    let is_word = is_text && !argument.starts_with('-');
                    prop_assert!(!is_dangerous || is_value || is_flag_of_du || is_word, "{command}");
                }
            }
        }
    }
}
