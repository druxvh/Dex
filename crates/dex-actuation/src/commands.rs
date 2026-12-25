//! Runs programs in the background, without a terminal or a shell.
//!
//! Whether one may run is up to the safety gate. Those it lets through without a question are
//! also locked in: the system refuses them every change, every connection and every other
//! program, in case a harmless looking argument does more than anybody thought of.

use dex_core::command::{Command, Output};
use dex_core::kill::{Generation, KillSwitch};

use crate::ActuationError;

/// Checks that there is something to run, so that nobody is asked about a mistake.
pub(crate) fn check(command: &Command) -> Result<(), ActuationError> {
    #[cfg(target_os = "macos")]
    return macos::prepare(command).map(drop);
    #[cfg(not(target_os = "macos"))]
    return Err(unsupported(command));
}

/// Runs a command, and stops it with everything it has started once `generation` is cancelled
/// or it takes too long.
pub(crate) async fn run(
    command: Command,
    kill: &KillSwitch,
    generation: Generation,
) -> Result<Output, ActuationError> {
    #[cfg(target_os = "macos")]
    return macos::run(command, kill, generation).await;
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (kill, generation);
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
    use rustix::process::{Pid, Signal, kill_process_group};
    use tokio::io::{AsyncRead, AsyncReadExt as _};
    use tokio::time::{sleep, timeout};

    use super::ActuationError;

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

    /// `/usr/bin/git` only starts one of these, which it would not be allowed to.
    const GIT: [&str; 2] = [
        "/Library/Developer/CommandLineTools/usr/bin/git",
        "/Applications/Xcode.app/Contents/Developer/usr/bin/git",
    ];

    pub(super) async fn run(
        command: Command,
        kill: &KillSwitch,
        generation: Generation,
    ) -> Result<Output, ActuationError> {
        // Looking for files can take a while, on a disk that sleeps for example.
        let process = tokio::task::spawn_blocking(move || prepare(&command))
            .await
            .map_err(|_| ActuationError::Closed)??;
        supervise(process, TIME_LIMIT, kill, generation).await
    }

    /// Returns what to start for a command, or what is missing.
    pub(super) fn prepare(command: &Command) -> Result<process::Command, ActuationError> {
        let home = env::home_dir().ok_or(ActuationError::NoFolder)?;
        let folder = expand(command.folder(), &home);
        if !folder.is_dir() {
            return Err(ActuationError::NoFolder);
        }
        let mut process = if let Some(path) = command.read_only() {
            let is_git = path.ends_with("/git");
            let real = GIT.into_iter().find(|git| is_git && Path::new(git).exists());
            let path = real.unwrap_or(path);
            let mut process = process::Command::new("/usr/bin/sandbox-exec");
            process.args(["-p", ONLY_LOOKING, "-D", &format!("PROGRAM={path}"), path]);
            process
        } else {
            process::Command::new(find(command.program(), &folder, &home)?)
        };
        process
            .args(command.arguments().iter().map(|argument| expand(argument, &home)))
            .current_dir(folder)
            .env_clear()
            .envs(PASSED_ON.into_iter().filter_map(|name| Some((name, env::var_os(name)?))))
            .env("HOME", &home)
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
            run(command(program, arguments, folder), &kill, kill.generation()).await.unwrap()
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
            assert!(matches!(prepare(&nowhere), Err(ActuationError::NoFolder)));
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
                let mut process = prepare(&command("find", &["."], &folder)).unwrap();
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
            let running = run(command("sh", &["-c", script], place.path()), &kill, generation);
            let from = Instant::now();
            let (ended, ()) = tokio::join!(running, async {
                sleep(Duration::from_millis(300)).await;
                kill.trigger();
            });
            assert!(matches!(ended, Err(ActuationError::Cancelled)));
            assert!(from.elapsed() < Duration::from_secs(1), "{:?}", from.elapsed());
            let again = run(command("touch", &["late"], place.path()), &kill, generation).await;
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
            let process = prepare(&endless).unwrap();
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
