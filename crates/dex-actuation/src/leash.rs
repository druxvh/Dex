//! What a command cannot do although it runs: the system itself refuses it.
//!
//! The rules are for the sandbox of macOS, which `sandbox-exec` puts around a program and around
//! everything that it starts. They say what is out of reach, and allow the rest, because nobody
//! knows what a command needs for its work.

use std::path::Path;

use dex_core::command::Command;
use dex_core::safety::Consent;
use objc2_app_kit::{NSApplicationActivationPolicy, NSRunningApplication, NSWorkspace};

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

/// For what nobody has looked at. It may work, but not get at what would let it do later, or
/// somewhere else, what the safety gate refuses.
const WORKING: &str = r#"
    (version 1)
    (allow default)
    (define (own path) (string-append (param "HOME") path))
    (define (all-in names) (map (lambda (name) (subpath (own name))) names))

    ; What is in the browser and other people's letters, and what Dex may do.
    (define secrets (all-in '(
        "/.aws" "/.azure" "/.config/gcloud" "/.config/op" "/.docker/config.json" "/.gnupg"
        "/.kube" "/.password-store" "/.claude.json" "/.claude/.credentials.json"
        "/.codex/auth.json" "/.config/anthropic"
        "/Library/Application Support/com.druxvh.dex"
        "/Library/Application Support/1Password" "/Library/Application Support/Bitwarden"
        "/Library/Application Support/Arc" "/Library/Application Support/BraveSoftware"
        "/Library/Application Support/Chromium" "/Library/Application Support/Firefox"
        "/Library/Application Support/Google/Chrome"
        "/Library/Application Support/Microsoft Edge" "/Library/Application Support/Vivaldi"
        "/Library/Application Support/zen" "/Library/Application Support/com.openai.atlas"
        "/Library/Containers/com.apple.Safari" "/Library/Cookies" "/Library/HTTPStorages"
        "/Library/Group Containers/2BUA8C4S2C.com.1password"
        "/Library/Mail" "/Library/Messages" "/Library/Safari")))
    (apply deny file-read-data secrets)
    (apply deny file-write* secrets)

    ; What starts by itself, or whenever the user opens a terminal.
    (apply deny file-write* (all-in '(
        "/.bash_login" "/.bash_logout" "/.bash_profile" "/.bashrc" "/.config/fish" "/.config/git"
        "/.cshrc" "/.gitconfig" "/.login" "/.profile" "/.ssh" "/.tcshrc" "/.zlogin" "/.zlogout"
        "/.zprofile" "/.zshenv" "/.zshrc" "/Library/Application Scripts"
        "/Library/Application Support/com.apple.backgroundtaskmanagementagent"
        "/Library/Keychains" "/Library/LaunchAgents" "/Library/Services"
        "/Library/Preferences/com.apple.loginitems.plist")))
    (deny file-write* (subpath "/Library") (subpath "/Applications/Dex.app"))
    (deny job-creation)

    ; Under another name, all of that would be within reach.
    (apply deny file-write-unlink (map (lambda (name) (literal (own name))) '(
        "" "/.claude" "/.codex" "/.config" "/.docker" "/Library"
        "/Library/Application Support" "/Library/Application Support/Google"
        "/Library/Containers" "/Library/Group Containers" "/Library/Preferences")))

    ; Programs that make somebody else of the user, or lift what protects the computer.
    (deny process-exec*
        (literal "/bin/launchctl") (literal "/usr/bin/at") (literal "/usr/bin/batch")
        (literal "/usr/bin/crontab") (literal "/usr/bin/csrutil") (literal "/usr/bin/dscl")
        (literal "/usr/bin/fdesetup") (literal "/usr/bin/login") (literal "/usr/bin/passwd")
        (literal "/usr/bin/profiles") (literal "/usr/bin/security") (literal "/usr/bin/su")
        (literal "/usr/bin/sudo") (literal "/usr/bin/tccutil") (literal "/usr/sbin/nvram")
        (literal "/usr/sbin/spctl") (literal "/usr/sbin/sysadminctl")
        (literal "/usr/sbin/systemsetup"))

    ; Dex's own hands and eyes are only for what went through the gate.
    (deny appleevent-send)
    (deny mach-lookup (global-name-regex #"^com\.apple\.windowserver"))
"#;

/// Keys that `git` needs to reach a server, and nobody else.
const NO_KEYS: &str = r#"
    (define keys (append
        (list (require-all
            (subpath (own "/.ssh"))
            (require-not (literal (own "/.ssh")))
            (require-not (literal (own "/.ssh/config")))
            (require-not (literal (own "/.ssh/known_hosts")))
            (require-not (regex #"\.pub$"))))
        (all-in '("/.config/gh" "/.git-credentials" "/.netrc" "/Library/Keychains"))))
    (apply deny file-read-data keys)
    (apply deny file-write* (all-in '("/.config/gh" "/.git-credentials" "/.netrc")))
    (deny mach-lookup (global-name "com.apple.SecurityServer"))
"#;
/// What the system opens runs on its own, without these rules.
const NO_OPENING: &str = "(deny lsopen)";
/// An application that is ended this way loses what was not saved.
const NO_SIGNALS: &str = "(deny signal) (allow signal (target same-sandbox))";

/// Files that are only shown when they are opened. Everything else may be a program.
const DOCUMENTS: [&str; 41] = [
    "aac", "aiff", "avi", "bmp", "csv", "doc", "docx", "epub", "flac", "gif", "heic", "jpeg",
    "jpg", "json", "key", "log", "m4a", "m4v", "md", "mkv", "mov", "mp3", "mp4", "numbers", "odt",
    "ogg", "pages", "pdf", "png", "ppt", "pptx", "rtf", "srt", "tiff", "txt", "wav", "webm",
    "webp", "xls", "xlsx", "zip",
];

/// Returns the rules for a command, or `None` if the user has seen it and agreed.
///
/// `path` finds the file that an argument stands for.
pub(crate) fn rules(
    command: &Command,
    consent: Consent,
    path: impl Fn(&str) -> std::path::PathBuf,
) -> Option<String> {
    if command.read_only().is_some() {
        return Some(ONLY_LOOKING.to_owned());
    }
    if consent == Consent::User {
        return None;
    }
    let arguments: Vec<&str> = command.arguments().iter().map(String::as_str).collect();
    let (mut opens, mut has_keys, mut signals) = (false, false, false);
    match command.name() {
        Some("git" | "gh") => has_keys = reaches_a_server(command.name(), &arguments),
        Some("open") => {
            opens = !arguments.is_empty()
                && arguments.iter().all(|what| !what.starts_with('-') && only_shows(&path(what)));
        }
        Some(name @ ("kill" | "killall" | "pkill")) => {
            signals = spares_applications(name, &arguments);
        }
        _ => {}
    }
    let parts = [
        WORKING,
        if has_keys { "" } else { NO_KEYS },
        if opens { "" } else { NO_OPENING },
        if signals { "" } else { NO_SIGNALS },
    ];
    Some(parts.concat())
}

/// Returns whether `git` or `gh` needs a key for this, and does not print it.
fn reaches_a_server(program: Option<&str>, arguments: &[&str]) -> bool {
    let arguments = match arguments {
        ["-C", _, rest @ ..] => rest,
        all => all,
    };
    let wanted: &[&str] = match program {
        Some("git") => &["clone", "fetch", "ls-remote", "pull", "push", "submodule"],
        _ => &[
            "cache", "gist", "issue", "label", "pr", "project", "release", "repo", "run", "search",
        ],
    };
    arguments.first().is_some_and(|first| wanted.contains(first))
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
    process == std::process::id().cast_signed()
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

#[cfg(test)]
mod tests {
    use super::*;

    fn command(line: &str) -> Command {
        let mut words = line.split(' ').map(str::to_owned);
        Command::new(words.next().unwrap(), words.collect(), None).unwrap()
    }

    fn rules_for(line: &str, consent: Consent) -> Option<String> {
        rules(&command(line), consent, |path| path.into())
    }

    #[test]
    fn only_what_the_user_has_seen_runs_free() {
        assert_eq!(rules_for("npm install", Consent::User), None);
        assert!(rules_for("npm install", Consent::Rules).unwrap().contains("secrets"));
        for consent in [Consent::User, Consent::Rules] {
            assert_eq!(rules_for("ls", consent).as_deref(), Some(ONLY_LOOKING));
        }
    }

    #[test]
    fn keys_are_for_those_who_do_not_show_them() {
        let has_keys = |line| !rules_for(line, Consent::Rules).unwrap().contains(NO_KEYS);
        for line in ["git push", "git -C ~/a pull --rebase", "gh pr create", "gh issue list"] {
            assert!(has_keys(line), "{line}");
        }
        for line in [
            "git commit -m a",
            "git credential fill",
            "git -c alias.push=!sh push",
            "gh auth token",
            "gh api /user",
            "curl https://example.com",
            "sh -c git",
        ] {
            assert!(!has_keys(line), "{line}");
        }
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
        let opens = |line| !rules_for(line, Consent::Rules).unwrap().contains(NO_OPENING);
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
        !rules_for(line, Consent::Rules).unwrap().contains(NO_SIGNALS)
    }
}
