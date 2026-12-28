//! What a command cannot do although it runs: the system itself refuses it.
//!
//! The rules are for the sandbox of macOS, which `sandbox-exec` puts around a program and around
//! everything that it starts. Words can be read in many ways, and a script can hide anything, so
//! this is what holds when nobody is asked. `leash.sb` says what is allowed there.

use std::ffi::{CString, c_char, c_int};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::{env, io, process};

use dex_core::command::Command;
use dex_core::safety::Consent;
use objc2_app_kit::{NSApplicationActivationPolicy, NSRunningApplication, NSWorkspace};
use rustix::process::{Pid, Signal, kill_process};
use tempfile::TempDir;

use crate::agents::Agents;

/// Nothing but looking. The last two lines let the program itself start, and nothing else.
const ONLY_LOOKING: &str = r#"
    (version 1)
    (allow default)
    (deny network*)
    (deny file-write*)
    (allow file-write-data (literal "/dev/null"))
    (deny appleevent-send)
    (deny lsopen)
    (deny job-creation)
    (deny process-exec*)
    (allow process-exec* (literal (param "PROGRAM")))
"#;

/// For what nobody has looked at.
const WORKING: &str = include_str!("leash.sb");

/// How a command is held back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Leash {
    /// Not at all: the user has seen it and agreed, or each of its words is known.
    Off,
    /// It looks, and does nothing else.
    Looking,
    /// It works on the user's files, and some may do a little more.
    Working(May),
}

/// What only some commands may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum May {
    /// Nothing more than all others.
    Nothing,
    /// Bring back files of a repository, for `git`.
    Files,
    /// Change its settings.
    Settings,
    /// Use the keys that `git` needs for a server.
    Server,
    /// Both of it.
    ServerAndSettings,
    /// Use the user's sign-in, for `gh`. Some of what that does is up to `git`.
    GitHub,
    /// End something that has no windows.
    Signals,
}

impl May {
    /// Returns whether it is for a `git`, or for a `gh` that starts one, of which each word is known.
    pub(crate) const fn is_git(self) -> bool {
        !matches!(self, Self::Nothing | Self::Signals)
    }
}

/// For a `git` that may do more than others: nothing that a repository names runs next to it.
const ONLY_GIT: [(&str, &str); 6] = [
    // Some of the other ways to talk to a server start a program.
    ("GIT_ALLOW_PROTOCOL", "https:ssh"),
    ("GIT_ASKPASS", "/usr/bin/false"),
    ("GIT_EDITOR", "/usr/bin/true"),
    ("GIT_SEQUENCE_EDITOR", "/usr/bin/true"),
    ("GIT_PROXY_COMMAND", ""),
    ("GH_PROMPT_DISABLED", "1"),
];
/// Settings that win against those of the repository.
const ONLY_GIT_SETTINGS: [(&str, &str); 9] = [
    ("core.hooksPath", "/dev/null"),
    ("core.fsmonitor", "false"),
    ("core.sshCommand", "/usr/bin/ssh"),
    ("commit.gpgSign", "false"),
    ("push.gpgSign", "false"),
    // Any folder can look like a repository of this kind.
    ("safe.bareRepository", "explicit"),
    // An empty one makes it forget all others.
    ("credential.helper", ""),
    ("credential.helper", "osxkeychain"),
    ("credential.https://github.com.helper", "!gh auth git-credential"),
];

/// What a `git` may do, and with which options. Others can make it start a program, or read
/// settings from somewhere else.
const GIT: [(&str, May, &str); 19] = [
    (
        "clone",
        May::ServerAndSettings,
        "-b --branch --depth --filter --no-tags --recurse-submodules --recursive \
         --shallow-submodules --single-branch",
    ),
    ("fetch", May::Server, "-f -p -t --all --depth --force --prune --tags --unshallow"),
    ("ls-remote", May::Server, "-h -t --branches --heads --tags"),
    (
        "pull",
        May::Server,
        "-p -r --all --autostash --ff --ff-only --no-edit --no-ff --no-rebase --prune --rebase \
         --recurse-submodules --squash --tags",
    ),
    (
        "push",
        May::ServerAndSettings,
        "-d -f -n -u --all --branches --delete --dry-run --follow-tags --force \
         --force-if-includes --force-with-lease --set-upstream --tags",
    ),
    (
        "submodule",
        May::ServerAndSettings,
        "-b --depth --init --merge --rebase --recursive --remote",
    ),
    ("init", May::Settings, "-b --initial-branch"),
    ("remote", May::Settings, "--add --delete --push"),
    (
        "branch",
        May::Settings,
        "-D -M -a -d -f -m -r -u -vv --all --delete --force --list --merged --move --no-merged \
         --no-track --set-upstream-to --show-current --track --unset-upstream",
    ),
    ("checkout", May::Settings, "- -- -B -b -f -t --force --track"),
    ("switch", May::Settings, "- -C -c -d -f -t --create --detach --force --track"),
    ("worktree", May::Settings, "-B -b -d -f --detach --force"),
    ("cherry-pick", May::Files, "-n -x --abort --continue --no-commit --skip"),
    (
        "merge",
        May::Files,
        "-m --abort --continue --ff --ff-only --no-commit --no-edit --no-ff --squash",
    ),
    ("rebase", May::Files, "--abort --autostash --continue --onto --skip"),
    ("reset", May::Files, "-- --hard --keep --merge --mixed --soft"),
    ("restore", May::Files, "-- -S -W --source --staged --worktree"),
    ("revert", May::Files, "-n --abort --continue --no-commit --no-edit --skip"),
    ("stash", May::Files, "-- -m -u --include-untracked --index --keep-index --message --staged"),
];
/// The same for every one of them.
const GIT_ALWAYS: &str = "-q -v --no-progress --progress --quiet --verbose";

/// What `gh` may do with the user's sign-in. It shows that to nobody then, and sends no files.
const GITHUB: [(&str, &str); 6] = [
    ("issue", "close comment create edit list reopen status view"),
    (
        "pr",
        "checkout checks close comment create diff edit list merge ready reopen review status view",
    ),
    ("release", "list view"),
    ("repo", "clone create list view"),
    ("run", "cancel list rerun view watch"),
    ("search", "code commits issues prs repos"),
];
const GITHUB_OPTIONS: &str = "\
    -A -B -H -L -R -a -c -d -f -l -m -q -r -s --add-assignee --add-label --add-reviewer --approve \
    --assignee --author --auto --base --branch --clone --comment --comments --delete-branch --draft \
    --exit-status --failed --fill --head --job --jq --json --label --limit --log --log-failed \
    --merge --name-only --private --public --push --rebase --remote --repo --request-changes \
    --reviewer --source --squash --state";
/// Whatever comes after one of these is a text, also if it looks like an option.
const GITHUB_TEXTS: &str = "-b -t --body --description --title";

/// Files that are only shown when they are opened. Everything else may be a program.
const DOCUMENTS: [&str; 41] = [
    "aac", "aiff", "avi", "bmp", "csv", "doc", "docx", "epub", "flac", "gif", "heic", "jpeg",
    "jpg", "json", "key", "log", "m4a", "m4v", "md", "mkv", "mov", "mp3", "mp4", "numbers", "odt",
    "ogg", "pages", "pdf", "png", "ppt", "pptx", "rtf", "srt", "tiff", "txt", "wav", "webm",
    "webp", "xls", "xlsx", "zip",
];

impl Leash {
    /// `path` finds the file that an argument stands for.
    pub(crate) fn of(
        command: &Command,
        consent: Consent,
        path: impl Fn(&str) -> PathBuf + Copy,
    ) -> Self {
        if command.read_only().is_some() {
            return Self::Looking;
        }
        let arguments: Vec<&str> = command.arguments().iter().map(String::as_str).collect();
        if consent == Consent::User || is_known(command.program(), &arguments, path) {
            return Self::Off;
        }
        Self::Working(match command.name() {
            Some("git") => git(&arguments),
            Some("gh") if github(&arguments) => May::GitHub,
            // It begins a repository as well.
            Some("cargo")
                if ["init", "new"].iter().any(|first| arguments.first() == Some(first)) =>
            {
                May::Settings
            }
            Some(name @ ("kill" | "killall" | "pkill"))
                if spares_applications(name, &arguments) =>
            {
                May::Signals
            }
            _ => May::Nothing,
        })
    }
}

/// Returns what a `git` may do. Its first word says so, and no option may change what that means.
fn git(arguments: &[&str]) -> May {
    let arguments = match arguments {
        ["-C", _, rest @ ..] => rest,
        all => all,
    };
    let Some((first, rest)) = arguments.split_first() else { return May::Nothing };
    // `git submodule foreach` starts whatever comes next.
    let mut words = rest.iter().filter(|word| !word.starts_with('-'));
    if *first == "submodule"
        && !words.next().is_some_and(|what| is_one_of("add init status sync update", what))
    {
        return May::Nothing;
    }
    let known = GIT.iter().find(|(name, _, options)| {
        let is_fine = |word: &str| is_one_of(options, word) || is_one_of(GIT_ALWAYS, word);
        name == first && rest.iter().all(|word| is_harmless(word, is_fine))
    });
    known.map_or(May::Nothing, |(_, may, _)| *may)
}

/// Returns whether `gh` needs the user's sign-in for this, and shows it to nobody.
fn github(arguments: &[&str]) -> bool {
    let [first, second, rest @ ..] = arguments else { return false };
    let mut is_text = false;
    GITHUB.iter().any(|(name, fine)| name == first && is_one_of(fine, second))
        && rest.iter().all(|word| {
            let is_fine = is_text
                || is_harmless(word, |word| {
                    is_one_of(GITHUB_OPTIONS, word) || is_one_of(GITHUB_TEXTS, word)
                });
            is_text = !is_text && is_one_of(GITHUB_TEXTS, word);
            is_fine
        })
}

fn is_one_of(all: &str, word: &str) -> bool {
    all.split(' ').any(|one| one == word)
}

/// Returns whether a word is no option, or one that `is_fine`, with or without a value.
fn is_harmless(word: &str, is_fine: impl Fn(&str) -> bool) -> bool {
    !word.starts_with('-') || is_fine(word.split_once('=').map_or(word, |(name, _)| name))
}

/// Returns whether macOS or Homebrew does this for whoever asks, and each word of it is known. The
/// rules for the others would only be in the way, because it does not do it by itself.
fn is_known(program: &str, words: &[&str], path: impl Fn(&str) -> PathBuf) -> bool {
    let is_plain = |word: &str| {
        !word.is_empty()
            && !word.starts_with('-')
            && word.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
    };
    match (program, words) {
        ("open", ["-R", what]) => path(what).exists(),
        ("open", what) => {
            // A folder can be called "-a".
            let is_shown = |what: &&str| !what.starts_with('-') && only_shows(&path(what));
            !what.is_empty() && what.iter().all(is_shown)
        }
        ("brew", words) => brew(words),
        // They come back at once, and nobody works in them.
        ("killall", ["ControlCenter" | "Dock" | "SystemUIServer"])
        | ("networkQuality", [] | ["-s"])
        | ("pmset", ["displaysleepnow" | "sleepnow"])
        | ("shortcuts", ["list"]) => true,
        // The user has made it.
        ("shortcuts", ["run", name]) => !name.starts_with('-'),
        (
            "networksetup",
            ["-setairportpower", device, "off" | "on"] | ["-getairportpower", device],
        ) => is_plain(device),
        ("ping", ["-c", count, host]) => {
            count.parse().is_ok_and(|count: u8| count <= 20) && is_plain(host)
        }
        ("dig" | "host" | "nslookup", [host]) => is_plain(host),
        ("defaults", ["read", domain]) => LOOKS.contains(domain),
        ("defaults", ["read", domain, key]) => LOOKS.contains(domain) && is_plain(key),
        ("defaults", ["write", domain, key, "-bool" | "-float" | "-int" | "-string", value]) => {
            // All that is in the Dock would be gone.
            LOOKS.contains(domain)
                && is_plain(key)
                && !key.starts_with("persistent")
                && is_plain(value)
        }
        _ => false,
    }
}

/// Where macOS keeps how it looks, and nothing that it would start.
const LOOKS: [&str; 4] =
    ["com.apple.dock", "com.apple.finder", "com.apple.menuextra.clock", "com.apple.screencapture"];

/// Returns whether Homebrew only gets names, for something that it does with its own packages.
/// Somebody has looked at those, and it brings its own sandbox, which does not fit into another.
fn brew(words: &[&str]) -> bool {
    let is_name = |word: &str| {
        let parts: Vec<&str> = word.split('.').collect();
        let is_digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
        word.starts_with(|c: char| c.is_ascii_alphanumeric())
            && word.chars().all(|c| {
                c.is_ascii_lowercase() || c.is_ascii_digit() || "@+._-".contains(c)
            })
            // A file with a recipe has an ending, and `python@3.14` has not.
            && parts.windows(2).all(|two| {
                is_digit(two[0].chars().last()) && is_digit(two[1].chars().next())
            })
    };
    let Some((verb, rest)) = words.split_first() else { return false };
    is_one_of("info install list outdated reinstall search uninstall update upgrade", verb)
        && rest.iter().all(|word| is_one_of("--cask --formula --quiet", word) || is_name(word))
}

/// Returns whether a file is a document or a folder, so that opening it runs nothing.
fn only_shows(path: &Path) -> bool {
    // A link can have any name.
    let Ok(path) = path.canonicalize() else { return false };
    let ending = path.extension().map(|ending| ending.to_string_lossy().to_lowercase());
    // The ending of a folder can make it an application.
    ending.map_or_else(|| path.is_dir(), |ending| DOCUMENTS.contains(&ending.as_str()))
}

/// Returns whether `kill` and the like clearly mean something without windows. What was not saved
/// in an application would be lost.
fn spares_applications(program: &str, arguments: &[&str]) -> bool {
    let is_flag = |word: &str| {
        // More than a signal can turn the meaning around, or mean everything that is running.
        let is_number = |text: &str| (1..=2).contains(&text.len()) && text.parse::<u8>().is_ok();
        word.strip_prefix('-').is_some_and(|flag| {
            is_number(flag)
                || ["HUP", "INT", "KILL", "TERM"].contains(&flag)
                || (program == "pkill" && ["f", "x"].contains(&flag))
        })
    };
    let count = arguments.iter().take_while(|word| is_flag(word)).count();
    // After a signal, `kill -1` is everything.
    let count = if program == "kill" { count.min(1) } else { count };
    let targets = &arguments[count..];
    if targets.is_empty() {
        return false;
    }
    if program == "kill" {
        return targets.iter().all(|target| {
            target.parse::<i32>().is_ok_and(|process| process > 1 && !has_windows(process))
        });
    }
    let open = applications();
    targets.iter().all(|target| {
        // `pkill` takes patterns, and looks for them in the whole path of a program.
        let is_plain = |c: char| c.is_alphanumeric() || " -_/:".contains(c);
        !target.starts_with('-')
            && target.chars().all(is_plain)
            && !open.iter().any(|application| application.contains(&target.to_lowercase()))
    })
}

fn has_windows(process: i32) -> bool {
    process == process::id().cast_signed()
        || NSRunningApplication::runningApplicationWithProcessIdentifier(process)
            .is_some_and(|app| app.activationPolicy() != NSApplicationActivationPolicy::Prohibited)
}

/// Returns the names and paths of all applications that are open, Dex among them.
fn applications() -> Vec<String> {
    let apps = NSWorkspace::sharedWorkspace().runningApplications();
    let shown = apps
        .iter()
        .filter(|app| app.activationPolicy() != NSApplicationActivationPolicy::Prohibited);
    let mut names: Vec<String> = shown
        .flat_map(|app| {
            let name = app.localizedName().map(|name| name.to_string());
            let path = app.executableURL().and_then(|url| url.path()).map(|path| path.to_string());
            [name, path]
        })
        .flatten()
        .map(|name| name.to_lowercase())
        .collect();
    names.push("dex".to_owned());
    names
}

/// A command with all that it has started, also what has left its process group. All of it ends
/// when this is dropped, and its folder is gone.
#[derive(Debug)]
pub(crate) struct Run {
    /// Only its rules allow this name, so they tell it apart.
    name: String,
    folder: Option<TempDir>,
}

impl Run {
    fn new() -> io::Result<Self> {
        let folder = tempfile::Builder::new().prefix("dex-").rand_bytes(16).tempdir()?;
        let name = folder.path().file_name().map(|name| name.to_string_lossy().replace('-', "."));
        Ok(Self { name: name.unwrap_or_default(), folder: Some(folder) })
    }

    /// Returns all processes that have the rules of this run.
    fn processes(&self) -> Vec<Pid> {
        let (yes, no) = (format!("{}.yes", self.name), format!("{}.no", self.name));
        let (Ok(yes), Ok(no)) = (CString::new(yes), CString::new(no)) else { return Vec::new() };
        let all = processes_of_user().into_iter().filter(|&process| process > 1);
        all.filter(|&process| may_look_up(process, &no) == Some(false))
            .filter(|&process| may_look_up(process, &yes) == Some(true))
            .filter_map(Pid::from_raw)
            .collect()
    }

    fn end(&self) {
        // One of them can start another meanwhile, so it asks until there is none.
        for _ in 0..50 {
            let left = self.processes();
            if left.is_empty() {
                return;
            }
            for process in left {
                // It fails if that one has ended, which is as good.
                let _ = kill_process(process, Signal::KILL);
            }
        }
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        self.end();
        // There can be a lot in it, and nobody has to wait for that.
        let folder = self.folder.take();
        std::thread::spawn(move || drop(folder));
    }
}

// SAFETY: this is how Chromium declares them, which are in no header. Both are in libSystem.
#[expect(unsafe_code, reason = "nothing else tells which rules a process has")]
unsafe extern "C" {
    fn sandbox_check(process: c_int, operation: *const c_char, filter: c_int, ...) -> c_int;
    safe static SANDBOX_CHECK_NO_REPORT: c_int;
}

/// Returns whether the rules of a process let it look for a service, or `None` if it has ended.
#[expect(unsafe_code, reason = "nothing else tells which rules a process has")]
fn may_look_up(process: i32, service: &CString) -> Option<bool> {
    const GLOBAL_NAME: c_int = 2;
    let filter = GLOBAL_NAME | SANDBOX_CHECK_NO_REPORT;
    // SAFETY: with this filter it takes one more argument, a text. Both texts end with a zero, and
    // it only reads them during the call.
    match unsafe { sandbox_check(process, c"mach-lookup".as_ptr(), filter, service.as_ptr()) } {
        0 => Some(true),
        1 => Some(false),
        _ => None,
    }
}

/// Returns the ids of everything that runs for the user.
#[expect(unsafe_code, reason = "the list of processes is a C function")]
pub(crate) fn processes_of_user() -> Vec<i32> {
    const OF_USER: u32 = 4;
    let user = rustix::process::getuid().as_raw();
    let mut found = vec![0_i32; 16 * 1024];
    let bytes = c_int::try_from(size_of_val(&found[..])).unwrap_or(0);
    // SAFETY: the buffer is as large as it says, and any bits are a valid number.
    let bytes = unsafe { libc::proc_listpids(OF_USER, user, found.as_mut_ptr().cast(), bytes) };
    found.truncate(usize::try_from(bytes).unwrap_or(0) / size_of::<i32>());
    found
}

/// A program that is held back, and is yet to get its arguments.
pub(crate) struct Start {
    /// Its surroundings are empty.
    pub(crate) process: process::Command,
    /// All that it starts. It has to live as long as that.
    pub(crate) run: Option<Run>,
}

/// Returns how to start `program`. `home` is the user's own folder, and `tools` are others where
/// the user keeps programs. All of these have to be real paths, because the system compares those.
pub(crate) fn start(
    leash: Leash,
    agents: &Agents,
    program: &Path,
    home: &Path,
    tools: &[PathBuf],
) -> io::Result<Start> {
    let agent = env::var_os("SSH_AUTH_SOCK").map(PathBuf::from);
    let may = match leash {
        Leash::Off => {
            let mut process = process::Command::new(program);
            process.env_clear().envs(agent.map(|agent| ("SSH_AUTH_SOCK", agent)));
            if program.ends_with("brew") {
                let options = ["ASK", "COLOR", "EMOJI", "ENV_HINTS", "SUDO"];
                process.envs(options.map(|name| (format!("HOMEBREW_NO_{name}"), "1")));
            }
            return Ok(Start { process, run: None });
        }
        Leash::Looking => {
            let mut process = process::Command::new("/usr/bin/sandbox-exec");
            process.env_clear().args(["-p", ONLY_LOOKING]).arg("-D");
            process.arg(format!("PROGRAM={}", program.display())).arg(program);
            return Ok(Start { process, run: None });
        }
        Leash::Working(may) => may,
    };
    let run = Run::new()?;
    let place = run.folder.as_ref().map(|folder| folder.path().canonicalize()).transpose()?;
    let place = place.unwrap_or_default();
    let has_keys = matches!(may, May::Server | May::ServerAndSettings);
    // Without an agent, the keys are read from their files.
    let agent = agent.filter(|_| has_keys).and_then(|agent| agent.canonicalize().ok());

    let mut rules = WORKING.to_owned();
    let mut process = process::Command::new("/usr/bin/sandbox-exec");
    process.env_clear().env("TMPDIR", &place);
    let mut give = |name: &str, value: &Path| {
        process.arg("-D").arg(format!("{name}={}", value.display()));
    };
    give("HOME", home);
    give("PLACE", &place);
    give("RUN", Path::new(&run.name));
    for (at, folder) in tools.iter().enumerate() {
        let _ = writeln!(rules, "(deny file-write* (subpath (param \"TOOLS_{at}\")))");
        give(&format!("TOOLS_{at}"), folder);
    }
    if has_keys {
        give("SERVER", agent.as_deref().unwrap_or(Path::new("/dev/null")));
    }
    for (name, value) in agents.rules() {
        give(name, &value);
    }
    for (name, is_given) in [
        // `gh` can be what has the key to GitHub.
        ("GITHUB", has_keys || may == May::GitHub),
        ("REPOSITORY", matches!(may, May::Settings | May::ServerAndSettings | May::GitHub)),
        ("SIGNALS", may == May::Signals),
    ] {
        if is_given {
            give(name, Path::new("1"));
        }
    }
    process.arg("-p").arg(rules).arg(program);
    if may.is_git() {
        process.envs(agent.map(|agent| ("SSH_AUTH_SOCK", agent))).envs(ONLY_GIT);
        for (at, (name, value)) in ONLY_GIT_SETTINGS.into_iter().enumerate() {
            process.env(format!("GIT_CONFIG_KEY_{at}"), name);
            process.env(format!("GIT_CONFIG_VALUE_{at}"), value);
        }
        process.env("GIT_CONFIG_COUNT", ONLY_GIT_SETTINGS.len().to_string());
    }
    Ok(Start { process, run: Some(run) })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command(line: &str) -> Command {
        let mut words = line.split(' ').map(str::to_owned);
        Command::new(words.next().unwrap(), words.collect(), None).unwrap()
    }

    fn leash(line: &str, consent: Consent) -> Leash {
        Leash::of(&command(line), consent, |path| path.into())
    }

    /// Returns what a command may do that nobody has looked at.
    fn may(line: &str) -> May {
        match leash(line, Consent::Rules) {
            Leash::Working(may) => may,
            other => panic!("{line}: {other:?}"),
        }
    }

    #[test]
    fn only_what_the_user_has_seen_runs_free() {
        assert_eq!(leash("npm install", Consent::User), Leash::Off);
        assert_eq!(leash("npm install", Consent::Rules), Leash::Working(May::Nothing));
        for consent in [Consent::User, Consent::Rules] {
            assert_eq!(leash("ls", consent), Leash::Looking);
        }
    }

    #[test]
    fn keys_are_for_those_who_do_not_show_them() {
        for line in [
            "git push",
            "git push -u origin main --force-with-lease=main",
            "git -C ~/a pull --rebase",
            "git clone --depth 1 https://example.com/a.git b",
            "git submodule update --init --recursive",
        ] {
            assert!(matches!(may(line), May::Server | May::ServerAndSettings), "{line}");
        }
        for line in ["gh pr create -t --Fix -b -F --fill", "gh issue list -L 5 --state=open"] {
            assert_eq!(may(line), May::GitHub, "{line}");
        }
        for line in [
            "git commit -m a",
            "git credential fill",
            // They start whatever they are told to.
            "git -c alias.push=!sh push",
            "git -C a -c core.sshCommand=sh push",
            "git clone -c core.fsmonitor=sh a",
            "git clone --config=core.fsmonitor=sh a",
            "git clone --template=a b",
            "git clone --separate-git-dir=a b",
            "git clone -u sh a",
            "git fetch --upload-pack=sh a",
            "git fetch --upload-pa sh a",
            "git push --receive-pack=sh a",
            "git push --exec=sh a",
            "git submodule foreach cat",
            "git submodule --quiet foreach cat",
            "git submodule",
            // They print it, or send any file.
            "gh auth token",
            "gh api /user",
            "gh gist create a",
            "gh release create a b",
            "gh pr create -F a",
            "gh pr create -dF a",
            "gh pr create --body-file=a",
            "gh pr create -b a -F b",
            "gh pr create --body=a -F b",
            "gh repo clone a -- -u sh",
            "gh pr",
            "curl https://example.com",
            "sh -c git",
        ] {
            assert_eq!(may(line), May::Nothing, "{line}");
        }
        for line in ["git init", "git switch -c a", "git remote add a b", "cargo new a"] {
            assert_eq!(may(line), May::Settings, "{line}");
        }
        assert_eq!(may("git init --template=a"), May::Nothing);
    }

    #[test]
    fn what_macos_does_for_everybody_needs_no_rules_if_each_word_is_known() {
        for line in [
            "brew install ffmpeg python@3.14 gtk+3",
            "brew upgrade",
            "brew uninstall --cask some-app",
            "defaults write com.apple.dock autohide -bool true",
            "defaults read com.apple.finder",
            "killall Dock",
            "networksetup -setairportpower en0 off",
            "open -R /tmp",
            "ping -c 3 example.com",
            "shortcuts run a",
        ] {
            assert_eq!(leash(line, Consent::Rules), Leash::Off, "{line}");
        }
        for line in [
            "/tmp/brew install ffmpeg",
            "./open /tmp",
            "brew",
            "brew install a.rb",
            "brew install ./a",
            "brew install /tmp/a",
            "brew install some/tap/a",
            "brew install a--1.0.bottle.tar.gz",
            "brew install --debug a",
            "brew services start a",
            "brew tap a/b",
            "brew sh",
            "defaults write com.apple.dock persistent-apps -string a",
            "defaults write com.apple.dock a -array",
            "defaults write com.apple.Terminal a -string b",
            "defaults delete com.apple.dock",
            "killall Finder",
            "networksetup -setwebproxy Wi-Fi example.com 80",
            "open -a Terminal",
            "ping -c 3 -s 9000",
            "ping example.com",
            "pmset -a sleep 0",
            "shortcuts run --help",
        ] {
            assert!(matches!(leash(line, Consent::Rules), Leash::Working(_)), "{line}");
        }
    }

    #[test]
    fn nobody_changes_the_programs_that_the_user_starts() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path().canonicalize().unwrap();
        let tools = home.join("tools/bin");
        std::fs::create_dir_all(&tools).unwrap();
        let shell = Path::new("/bin/sh");
        let leash = Leash::Working(May::Nothing);
        let mut start =
            start(leash, &Agents::Closed, shell, &home, std::slice::from_ref(&tools)).unwrap();
        let script = "cd tools; echo a > a; echo a > bin/git; mv bin b; ls . bin";
        let printed = start.process.args(["-c", script]).current_dir(&home).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&printed.stdout), ".:\na\nbin\n\nbin:\n");
    }

    #[test]
    fn only_documents_and_folders_are_opened() {
        let place = tempfile::tempdir().unwrap();
        let path = |name: &str| place.path().join(name);
        for name in ["a.pdf", "a.PNG", "run", "a.command", "a.sh", "a.terminal", "a.webloc"] {
            std::fs::write(path(name), "").unwrap();
        }
        for name in ["Folder", "Fake.app", "a.workflow"] {
            std::fs::create_dir(path(name)).unwrap();
        }
        std::os::unix::fs::symlink(path("a.command"), path("link.pdf")).unwrap();
        for name in ["a.pdf", "a.PNG", "Folder"] {
            assert!(only_shows(&path(name)), "{name}");
        }
        for name in [
            "run",
            "a.command",
            "a.sh",
            "a.terminal",
            "a.webloc",
            "Fake.app",
            "a.workflow",
            "no.pdf",
            "link.pdf",
        ] {
            assert!(!only_shows(&path(name)), "{name}");
        }
        let opens = |line| leash(line, Consent::Rules) == Leash::Off;
        assert!(opens("open /tmp"));
        for line in ["open", "open -a Terminal /tmp", "open /tmp https://example.com", "sh /tmp"] {
            assert!(!opens(line), "{line}");
        }
    }

    #[test]
    fn no_application_is_ended_with_its_work() {
        let own = std::process::id();
        for line in [
            &format!("kill {own}"),
            "kill 1",
            "kill -1",
            "kill -9 -1",
            &format!("kill -9 -1 {own}"),
            "kill -s KILL 99999",
            "killall Dex",
            "killall Finder",
            "killall -u admin",
            "killall -m .",
            "pkill",
            "pkill finder",
            "pkill -f .*",
            "pkill -f Find.r",
            "pkill -v nothing",
            "pkill -f nothing -u admin",
        ] {
            assert!(!spares(line), "{line}");
        }
        let mut child = std::process::Command::new("/bin/sleep").arg("9").spawn().unwrap();
        assert!(spares(&format!("kill -9 {}", child.id())));
        assert!(spares("pkill -f no-such-server"));
        child.kill().unwrap();
        child.wait().unwrap();
    }

    fn spares(line: &str) -> bool {
        may(line) == May::Signals
    }
}
