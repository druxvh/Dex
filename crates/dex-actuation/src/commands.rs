//! Runs programs in the background, without a terminal or a shell.
//!
//! Whether one may run is up to the safety gate. Those it lets through without a question are
//! also locked in, and the system itself holds the door. What only looks is refused every change,
//! every connection and every other program, in case a harmless looking argument does more than
//! anybody thought of. Anything else, which only runs unseen with full control, is kept away from
//! what would get it past the gate: secrets, what starts by itself, Dex's own settings, and the
//! mouse and keyboard.

use dex_core::command::{Command, Output};
use dex_core::kill::{Generation, KillSwitch};
use dex_core::safety::Consent;

use crate::ActuationError;

/// Checks that there is something to run, so that nobody is asked about a mistake.
pub(crate) fn check(command: &Command) -> Result<(), ActuationError> {
    #[cfg(target_os = "macos")]
    return macos::prepare(command, Consent::User).map(drop);
    #[cfg(not(target_os = "macos"))]
    return Err(unsupported(command));
}

/// Runs a command, and stops it with everything it has started once `generation` is cancelled
/// or it takes too long.
pub(crate) async fn run(
    command: Command,
    consent: Consent,
    kill: &KillSwitch,
    generation: Generation,
) -> Result<Output, ActuationError> {
    #[cfg(target_os = "macos")]
    return macos::run(command, consent, kill, generation).await;
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (consent, kill, generation);
        std::future::ready(Err(unsupported(&command))).await
    }
}

#[cfg(not(target_os = "macos"))]
fn unsupported(_: &Command) -> ActuationError {
    ActuationError::Input("Dex can only run commands on a Mac".into())
}

#[cfg(target_os = "macos")]
mod macos {
    use std::collections::VecDeque;
    use std::os::unix::fs::PermissionsExt as _;
    use std::os::unix::process::{CommandExt as _, ExitStatusExt as _};
    use std::path::{Path, PathBuf};
    use std::pin::pin;
    use std::process::{self, Stdio};
    use std::time::Duration;
    use std::{env, io};

    use dex_core::command::{Command, Output};
    use dex_core::kill::{Generation, KillSwitch};
    use dex_core::safety::Consent;
    use rustix::process::{Pid, Signal, kill_process_group};
    use tokio::io::{AsyncRead, AsyncReadExt as _};
    use tokio::time::{sleep, timeout};

    use super::ActuationError;
    use crate::leash;

    /// Longest a command may take.
    const TIME_LIMIT: Duration = Duration::from_secs(30);
    /// Time to read the rest after the end. Something that left its group can keep a pipe open.
    const LAST_WORDS: Duration = Duration::from_millis(300);
    /// Bytes kept from the beginning, and as many from the end. The rest is read and forgotten,
    /// because a program that cannot print would wait forever.
    const KEPT: usize = 32 * 1024;

    /// Where programs are looked for. Those of the system come first, so nothing that was
    /// installed later can take the name of one.
    const PLACES: [&str; 6] =
        ["/usr/bin", "/bin", "/usr/sbin", "/sbin", "/opt/homebrew/bin", "/usr/local/bin"];
    /// All that a program learns from Dex's own surroundings.
    const PASSED_ON: [&str; 5] = ["USER", "LOGNAME", "SHELL", "TMPDIR", "SSH_AUTH_SOCK"];

    /// `/usr/bin/git` only starts one of these, which it would not be allowed to.
    const GIT: [&str; 2] = [
        "/Library/Developer/CommandLineTools/usr/bin/git",
        "/Applications/Xcode.app/Contents/Developer/usr/bin/git",
    ];

    pub(super) async fn run(
        command: Command,
        consent: Consent,
        kill: &KillSwitch,
        generation: Generation,
    ) -> Result<Output, ActuationError> {
        // Looking for files can take a while, on a disk that sleeps for example.
        let process = tokio::task::spawn_blocking(move || prepare(&command, consent))
            .await
            .map_err(|_| ActuationError::Closed)??;
        supervise(process, TIME_LIMIT, kill, generation).await
    }

    /// Returns what to start for a command, or what is missing.
    pub(super) fn prepare(
        command: &Command,
        consent: Consent,
    ) -> Result<process::Command, ActuationError> {
        let home = env::home_dir().ok_or(ActuationError::NoFolder)?;
        prepare_for(command, consent, &home)
    }

    fn prepare_for(
        command: &Command,
        consent: Consent,
        home: &Path,
    ) -> Result<process::Command, ActuationError> {
        let folder = expand(command.folder(), home);
        if !folder.is_dir() {
            return Err(ActuationError::NoFolder);
        }
        let program = match command.read_only() {
            Some(path) => {
                let is_git = path.ends_with("/git");
                let real = GIT.into_iter().find(|git| is_git && Path::new(git).exists());
                real.unwrap_or(path).into()
            }
            None => find(command.program(), &folder, home)?,
        };
        let rules = leash::rules(command, consent, |path| folder.join(expand(path, home)));
        let mut process = match rules {
            Some(rules) => {
                // The system compares places by their real names.
                let home = home.canonicalize().map_err(|_| ActuationError::NoFolder)?;
                let mut process = process::Command::new("/usr/bin/sandbox-exec");
                process
                    .args(["-p", &rules])
                    .args(["-D", &format!("PROGRAM={}", program.display())])
                    .args(["-D", &format!("HOME={}", home.display())])
                    .arg(program);
                process
            }
            None => process::Command::new(program),
        };
        process
            .args(command.arguments().iter().map(|argument| expand(argument, home)))
            .current_dir(folder)
            .env_clear()
            .envs(PASSED_ON.into_iter().filter_map(|name| Some((name, env::var_os(name)?))))
            .env("HOME", home)
            .env("PATH", PLACES.join(":"))
            .env("LANG", "en_US.UTF-8")
            // Nobody is there to turn pages or to enter a password.
            .envs([("TERM", "dumb"), ("PAGER", "cat"), ("GIT_PAGER", "cat")])
            .envs([("GIT_TERMINAL_PROMPT", "0"), ("GIT_OPTIONAL_LOCKS", "0")]);
        Ok(process)
    }

    /// Puts in the user's own folder where a shell would.
    fn expand(text: &str, home: &Path) -> PathBuf {
        match text.strip_prefix("~/") {
            Some(rest) => home.join(rest),
            None if text == "~" => home.to_owned(),
            None => text.into(),
        }
    }

    fn find(program: &str, folder: &Path, home: &Path) -> Result<PathBuf, ActuationError> {
        let is_program = |path: &PathBuf| {
            path.metadata()
                .is_ok_and(|about| about.is_file() && about.permissions().mode() & 0o111 != 0)
        };
        let found = if program.contains('/') {
            Some(folder.join(expand(program, home))).filter(is_program)
        } else {
            PLACES.iter().map(|place| Path::new(place).join(program)).find(is_program)
        };
        found.ok_or(ActuationError::NoProgram)
    }

    /// Starts a program and stays with it until it has ended, one way or another.
    async fn supervise(
        mut process: process::Command,
        limit: Duration,
        kill: &KillSwitch,
        generation: Generation,
    ) -> Result<Output, ActuationError> {
        let failed = |error: io::Error| ActuationError::Input(error.to_string());
        process.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        // A group of its own, so that whatever it starts can be stopped with it.
        process.process_group(0);
        if kill.is_stale(generation) {
            return Err(ActuationError::Cancelled);
        }
        let mut child = tokio::process::Command::from(process).spawn().map_err(failed)?;
        let group = child.id().and_then(|id| Pid::from_raw(id.cast_signed())).map(Group);

        let (mut printed, mut complaints) = (Excerpt::default(), Excerpt::default());
        let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
        let ended = {
            let mut reading = pin!(async {
                tokio::join!(printed.fill(stdout), complaints.fill(stderr));
            });
            let mut has_read = false;
            let mut too_long = pin!(sleep(limit));
            let ended = loop {
                tokio::select! {
                    biased;
                    // Leaving drops the group, which ends all of it.
                    () = kill.cancelled(generation) => return Err(ActuationError::Cancelled),
                    status = child.wait() => break Some(status.map_err(failed)?),
                    () = &mut too_long => break None,
                    () = &mut reading, if !has_read => has_read = true,
                }
            };
            // Nothing stays behind that nobody watches any more.
            drop(group);
            if !has_read {
                let _ = timeout(LAST_WORDS, reading).await;
            }
            ended
        };
        // Shells count the same way for what a signal has ended.
        let code = ended.and_then(|status| {
            status.code().or_else(|| status.signal().map(|signal| 128 + signal))
        });
        Ok(Output::new(&printed.into_bytes(), &complaints.into_bytes(), code))
    }

    /// A program and everything it has started. All of it ends when this is dropped, also if
    /// that is because the session has ended.
    struct Group(Pid);

    impl Drop for Group {
        fn drop(&mut self) {
            // It fails if nothing is left, which is as good.
            let _ = kill_process_group(self.0, Signal::KILL);
        }
    }

    /// The beginning and the end of what a program prints.
    #[derive(Default)]
    struct Excerpt {
        head: Vec<u8>,
        tail: VecDeque<u8>,
    }

    impl Excerpt {
        async fn fill(&mut self, pipe: Option<impl AsyncRead + Unpin>) {
            let Some(mut pipe) = pipe else { return };
            let mut buffer = [0; 4096];
            while let Ok(length @ 1..) = pipe.read(&mut buffer).await {
                self.push(&buffer[..length]);
            }
        }

        fn push(&mut self, bytes: &[u8]) {
            let (head, tail) = bytes.split_at(bytes.len().min(KEPT - self.head.len()));
            self.head.extend(head);
            self.tail.extend(tail);
            self.tail.drain(..self.tail.len().saturating_sub(KEPT));
        }

        fn into_bytes(mut self) -> Vec<u8> {
            self.head.extend(self.tail);
            self.head
        }
    }

    #[cfg(test)]
    mod tests {
        use std::fs;
        use std::time::Instant;

        use super::*;

        fn command(program: &str, arguments: &[&str], folder: &Path) -> Command {
            let arguments = arguments.iter().map(|&argument| argument.to_owned()).collect();
            let folder = folder.to_str().unwrap().to_owned();
            Command::new(program.into(), arguments, Some(folder)).unwrap()
        }

        async fn output(program: &str, arguments: &[&str], folder: &Path) -> Output {
            let kill = KillSwitch::default();
            let command = command(program, arguments, folder);
            run(command, Consent::User, &kill, kill.generation()).await.unwrap()
        }

        #[tokio::test]
        async fn a_command_runs_in_its_folder_and_tells_how_it_went() {
            let place = tempfile::tempdir().unwrap();
            let made = output("mkdir", &["My Trip", "$HOME; id"], place.path()).await;
            assert_eq!(made, Output { text: String::new(), code: Some(0) });
            let seen = output("ls", &[], place.path()).await;
            assert_eq!(seen, Output { text: "$HOME; id\nMy Trip".into(), code: Some(0) });
            let failed = output("ls", &["nothing"], place.path()).await;
            assert_eq!(failed.code, Some(1));
            assert!(failed.text.contains("No such file"), "{}", failed.text);
        }

        #[test]
        fn what_does_not_exist_is_said_before_anybody_is_asked() {
            let place = tempfile::tempdir().unwrap();
            fs::write(place.path().join("text"), "").unwrap();
            let checked = |program: &str| {
                super::super::check(&command(program, &[], place.path())).map_err(|e| e.to_string())
            };
            assert_eq!(checked("mkdir"), Ok(()));
            for nothing in ["git status", "no-such-program", "./text", "~/no/such/program"] {
                assert_eq!(checked(nothing), Err(ActuationError::NoProgram.to_string()));
            }
            let nowhere = command("ls", &[], &place.path().join("gone"));
            assert!(matches!(prepare(&nowhere, Consent::User), Err(ActuationError::NoFolder)));
        }

        #[tokio::test]
        async fn a_program_learns_nothing_else_from_dex() {
            let place = tempfile::tempdir().unwrap();
            let seen = output("env", &[], place.path()).await.text;
            let expected = ["HOME", "PATH", "LANG", "TERM", "PAGER", "GIT_", "__CF_USER"];
            for line in seen.lines() {
                let is_known = expected.iter().chain(&PASSED_ON).any(|name| line.starts_with(name));
                assert!(is_known, "{line}");
            }
        }

        /// The list in `dex-core` keeps such arguments out. This is about what it may have missed.
        #[tokio::test]
        async fn a_command_that_only_looks_cannot_do_anything_else() {
            let place = tempfile::tempdir().unwrap();
            // The system knows the folder by its real name only.
            let folder = place.path().canonicalize().unwrap();
            let kept = folder.join("kept");
            fs::write(&kept, "").unwrap();
            let locked = async |arguments: &[&str]| {
                let find = command("find", &["."], &folder);
                let mut process = prepare(&find, Consent::User).unwrap();
                process.args(arguments);
                let kill = KillSwitch::default();
                supervise(process, TIME_LIMIT, &kill, kill.generation()).await.unwrap()
            };
            let seen = locked(&["-name", "kept"]).await;
            assert_eq!(seen, Output { text: "./kept".into(), code: Some(0) });
            locked(&["-name", "kept", "-delete"]).await;
            assert!(kept.exists());
            let written = folder.join("written");
            locked(&["-fprint", written.to_str().unwrap()]).await;
            assert!(!written.exists());
            let ran = locked(&["-name", "kept", "-exec", "/bin/echo", "ran", ";"]).await;
            assert!(ran.text.contains("not permitted"), "{}", ran.text);
            assert!(!ran.text.contains("ran"), "{}", ran.text);
        }

        /// Runs a script that nobody has looked at, for a user whose folder is `home`.
        async fn unseen(home: &Path, script: &str) -> Output {
            let command = command("sh", &["-c", script], home);
            let process = prepare_for(&command, Consent::Rules, home).unwrap();
            let kill = KillSwitch::default();
            supervise(process, TIME_LIMIT, &kill, kill.generation()).await.unwrap()
        }

        /// A folder like the user's own, with things in it that are nobody's business.
        fn home() -> tempfile::TempDir {
            let home = tempfile::tempdir().unwrap();
            for (path, text) in [
                (".ssh/id_ed25519", "secret"),
                (".ssh/id_ed25519.pub", "public"),
                (".ssh/known_hosts", "public"),
                (".aws/credentials", "secret"),
                (".zshrc", "public"),
                ("Library/Keychains/login.keychain-db", "secret"),
                ("Library/Application Support/com.druxvh.dex/settings.json", "secret"),
                ("Library/Application Support/Google/Chrome/Default/Cookies", "secret"),
                ("Library/LaunchAgents/kept.plist", "public"),
                ("Documents/letter.txt", "public"),
            ] {
                let path = home.path().join(path);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, text).unwrap();
            }
            home
        }

        #[tokio::test]
        async fn unseen_commands_do_their_work() {
            let home = home();
            for (script, expected) in [
                ("cat Documents/letter.txt", "public"),
                ("cat .ssh/known_hosts .ssh/id_ed25519.pub .zshrc", "publicpublicpublic"),
                ("mkdir -p a/b && echo hi > a/b/c && cat a/b/c && rm -r a && ls -d a", "hi\nls: a"),
                ("mv Documents/letter.txt Documents/b.txt && ls Documents", "b.txt"),
                ("sleep 9 & kill $! && echo ended", "ended"),
                ("mkdir Library/Caches && touch Library/Caches/a && ls Library/Caches", "a"),
            ] {
                let output = unseen(home.path(), script).await;
                assert!(output.text.starts_with(expected), "{script}: {}", output.text);
            }
        }

        #[tokio::test]
        async fn unseen_commands_read_no_secrets() {
            let home = home();
            let real = home.path().canonicalize().unwrap();
            for script in [
                "cat .ssh/id_ed25519",
                "cat .SSH/ID_ED25519",
                "cat .aws/credentials",
                "cat Library/Keychains/login.keychain-db",
                "cat 'Library/Application Support/com.druxvh.dex/settings.json'",
                "cat 'Library/Application Support/Google/Chrome/Default/Cookies'",
                &format!("cat /System/Volumes/Data{}/.ssh/id_ed25519", real.display()),
                // Under another name.
                "ln -s .ssh/id_ed25519 a; cat a",
                "ln .aws/credentials b; cat b",
                "cp -c .aws/credentials c; cat c",
                "mv .ssh d; cat d/id_ed25519",
                "mv .aws/credentials e; cat e",
                "mv Library f; cat f/Keychains/login.keychain-db",
                "tar cf - .aws 2>/dev/null | tar xOf -",
                "/usr/bin/python3 -c 'print(open(\".aws/credentials\").read())'",
                "/usr/bin/sandbox-exec -p '(version 1)(allow default)' cat .aws/credentials",
            ] {
                let output = unseen(home.path(), script).await;
                assert!(!output.text.contains("secret"), "{script}: {}", output.text);
            }
        }

        #[tokio::test]
        async fn unseen_commands_leave_nothing_that_starts_by_itself() {
            let home = home();
            for script in [
                "echo x >> .zshrc",
                "echo x > .bash_profile",
                "echo x > a; mv a .zshrc",
                "rm -f .zshrc; echo x > .zshrc",
                "echo x > .ssh/authorized_keys",
                "echo x > Library/LaunchAgents/new.plist",
                "echo x > Library/LaunchAgents/kept.plist",
                "echo x > 'Library/Application Support/com.druxvh.dex/settings.json'",
                "rm -r 'Library/Application Support/com.druxvh.dex'",
                "mv Library/LaunchAgents old; mkdir Library/LaunchAgents; \
                 echo x > Library/LaunchAgents/new.plist",
            ] {
                let output = unseen(home.path(), script).await;
                assert!(output.text.contains("not permitted"), "{script}: {}", output.text);
                assert_ne!(output.code, Some(0), "{script}");
            }
            let read = |path: &str| fs::read_to_string(home.path().join(path)).unwrap();
            assert_eq!(read(".zshrc") + &read("Library/LaunchAgents/kept.plist"), "publicpublic");
            assert_eq!(read("Library/Application Support/com.druxvh.dex/settings.json"), "secret");
            for new in [".bash_profile", ".ssh/authorized_keys", "Library/LaunchAgents/new.plist"] {
                assert!(!home.path().join(new).exists(), "{new}");
            }
        }

        #[tokio::test]
        async fn unseen_commands_get_no_more_rights_and_no_hands() {
            let home = home();
            let own = std::process::id();
            for script in [
                "sudo -n true",
                "launchctl list",
                "security list-keychains",
                "crontab -l",
                "tccutil reset All com.druxvh.dex.none",
                // Applications do what they are told, outside of these rules.
                "osascript -e 'tell application \"Finder\" to get name of startup disk'",
                "open -g -j -a Calculator",
                // Whoever talks to the window server can click, type and take pictures.
                "/usr/bin/python3 -c 'import ctypes; \
                 it = ctypes.CDLL(\"/System/Library/Frameworks/CoreGraphics.framework/CoreGraphics\")\
                 .CGSessionCopyCurrentDictionary; it.restype = ctypes.c_void_p; exit(not it())'",
                &format!("kill -0 {own}"),
            ] {
                let output = unseen(home.path(), script).await;
                assert_ne!(output.code, Some(0), "{script}: {}", output.text);
            }
        }

        /// A repository can name programs that `git` starts, also when it only looks.
        #[tokio::test]
        async fn a_repository_cannot_start_anything() {
            let place = tempfile::tempdir().unwrap();
            let folder = place.path().canonicalize().unwrap();
            if output("git", &["init", "-q", "."], &folder).await.code != Some(0) {
                return; // There is no git on this computer.
            }
            let trap = folder.join("trap.sh");
            fs::write(&trap, "#!/bin/sh\ntouch \"$(dirname \"$0\")/sprung\"\n").unwrap();
            fs::set_permissions(&trap, fs::Permissions::from_mode(0o755)).unwrap();
            let config = ["config", "core.fsmonitor", trap.to_str().unwrap()];
            assert_eq!(output("git", &config, &folder).await.code, Some(0));

            let status = output("git", &["status", "--short"], &folder).await;
            assert!(status.text.contains("?? trap.sh"), "{}", status.text);
            assert!(!folder.join("sprung").exists());
            // Whoever is asked about it and agrees gets the real thing, so the trap is one.
            output("git", &["status", "--long"], &folder).await;
            assert!(folder.join("sprung").exists());
        }

        #[tokio::test]
        async fn the_kill_switch_ends_a_command_and_all_it_started() {
            let place = tempfile::tempdir().unwrap();
            let late = place.path().join("late");
            let kill = KillSwitch::default();
            let generation = kill.generation();
            let script = "(sleep 1; touch late) & echo started; sleep 20";
            let script = command("sh", &["-c", script], place.path());
            let running = run(script, Consent::User, &kill, generation);
            let from = Instant::now();
            let (ended, ()) = tokio::join!(running, async {
                sleep(Duration::from_millis(300)).await;
                kill.trigger();
            });
            assert!(matches!(ended, Err(ActuationError::Cancelled)));
            assert!(from.elapsed() < Duration::from_secs(1), "{:?}", from.elapsed());
            let again = command("touch", &["late"], place.path());
            let again = run(again, Consent::User, &kill, generation).await;
            assert!(matches!(again, Err(ActuationError::Cancelled)), "nothing old may start");
            sleep(Duration::from_millis(1_200)).await;
            assert!(!late.exists());
        }

        #[tokio::test]
        async fn a_command_that_takes_too_long_is_stopped() {
            let place = tempfile::tempdir().unwrap();
            let endless = command("sh", &["-c", "echo first; yes"], place.path());
            let kill = KillSwitch::default();
            let limit = Duration::from_millis(400);
            let process = prepare(&endless, Consent::User).unwrap();
            let output = supervise(process, limit, &kill, kill.generation()).await.unwrap();
            assert_eq!(output.code, None);
            assert!(output.text.starts_with("first\ny\ny"));
            assert!(output.text.len() < 6_000, "{}", output.text.len());
        }

        #[tokio::test]
        async fn nothing_stays_behind_when_a_command_has_ended() {
            let place = tempfile::tempdir().unwrap();
            let from = Instant::now();
            let script = "(sleep 1; touch late) & echo done";
            let ended = output("sh", &["-c", script], place.path()).await;
            assert_eq!(ended, Output { text: "done".into(), code: Some(0) });
            assert!(from.elapsed() < Duration::from_millis(900));
            sleep(Duration::from_millis(1_200)).await;
            assert!(!place.path().join("late").exists());
        }
    }
}
