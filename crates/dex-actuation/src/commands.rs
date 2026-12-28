//! Runs programs in the background, without a terminal or a shell.
//!
//! Whether one may run is up to the safety gate. Those it lets through without a question are
//! also held back, and the system itself holds the leash. What only looks is refused every change,
//! every connection and every other program, in case a harmless looking argument does more than
//! anybody thought of. Anything else, which only runs unseen with full control, can work on the
//! user's files, and is kept away from what would get it past the gate: keys, applications, what
//! starts by itself, Dex's own settings, and the mouse and keyboard.

use dex_core::command::{Command, Output};
use dex_core::kill::{Generation, KillSwitch};
use dex_core::safety::Consent;

use crate::ActuationError;

/// Checks that there is something to run, so that nobody is asked about a mistake.
pub(crate) fn check(command: &Command) -> Result<(), ActuationError> {
    #[cfg(target_os = "macos")]
    return macos::check(command);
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
    use std::fmt::Write as _;
    use std::io::Read as _;
    use std::os::unix::fs::PermissionsExt as _;
    use std::os::unix::process::{CommandExt as _, ExitStatusExt as _};
    use std::path::{Path, PathBuf};
    use std::pin::pin;
    use std::process::{self, Stdio};
    use std::sync::{Mutex, OnceLock, PoisonError, mpsc};
    use std::time::{Duration, Instant};
    use std::{env, io, thread};

    use dex_core::command::{Command, Output};
    use dex_core::kill::{Generation, KillSwitch};
    use dex_core::safety::Consent;
    use rustix::process::{Pid, Signal, kill_process_group};
    use tokio::io::{AsyncRead, AsyncReadExt as _};
    use tokio::time::{sleep, timeout};

    use super::ActuationError;
    use crate::agents::{Agents, Hooks};
    use crate::leash::{self, Leash};

    /// Longest that a command which only looks may take.
    const LOOK: Duration = Duration::from_secs(30);
    /// The same for one that does something, such as installing what a project needs.
    const WORK: Duration = Duration::from_mins(5);
    /// Time to read the rest after the end. Something that left its group can keep a pipe open.
    const LAST_WORDS: Duration = Duration::from_millis(300);
    /// Bytes kept from the beginning, and as many from the end. The rest is read and forgotten,
    /// because a program that cannot print would wait forever.
    const KEPT: usize = 32 * 1024;
    /// How many programs a command may add to those that are running. One that only starts copies
    /// of itself would freeze the computer.
    const CROWD: usize = 512;

    /// Where programs are looked for. Those of the system come first, so nothing that was
    /// installed later can take the name of one.
    const PLACES: [&str; 6] =
        ["/usr/bin", "/bin", "/usr/sbin", "/sbin", "/opt/homebrew/bin", "/usr/local/bin"];
    /// How long the user's shell may take to say where else there are some, and how long to wait until
    /// it is asked again if it has not. It is slow while the computer has a lot to do.
    const SHELL: Duration = Duration::from_secs(4);
    const AGAIN: Duration = Duration::from_mins(2);
    /// How long it may take to end after that.
    const FAREWELL: Duration = Duration::from_millis(500);
    /// All that a program learns from Dex's own surroundings.
    const PASSED_ON: [&str; 4] = ["USER", "LOGNAME", "SHELL", "TMPDIR"];

    /// `/usr/bin/git` only starts one of these, which it would not be allowed to.
    const GIT: [&str; 2] = [
        "/Library/Developer/CommandLineTools/usr/bin/git",
        "/Applications/Xcode.app/Contents/Developer/usr/bin/git",
    ];

    /// What a command leaves behind, in the order in which that is cleaned up.
    struct Traces {
        /// All that it has started.
        run: Option<leash::Run>,
        /// What it may have brought that others start later. Nothing of it runs any more then.
        hooks: Option<Hooks>,
    }

    /// A program that is ready to start.
    struct Prepared {
        process: process::Command,
        traces: Traces,
        limit: Duration,
        /// Nobody has looked at it.
        is_unseen: bool,
    }

    pub(super) async fn run(
        command: Command,
        consent: Consent,
        kill: &KillSwitch,
        generation: Generation,
    ) -> Result<Output, ActuationError> {
        // Looking for files can take a while, on a disk that sleeps for example.
        let prepared = tokio::task::spawn_blocking(move || prepare(&command, consent))
            .await
            .map_err(|_| ActuationError::Closed)??;
        supervise(prepared, kill, generation).await
    }

    /// Fails if a command has no program or no folder.
    pub(super) fn check(command: &Command) -> Result<(), ActuationError> {
        let home = env::home_dir().ok_or(ActuationError::NoFolder)?;
        locate(command, &home).map(drop)
    }

    /// Returns what to start for a command, or what is missing.
    fn prepare(command: &Command, consent: Consent) -> Result<Prepared, ActuationError> {
        let home = env::home_dir().ok_or(ActuationError::NoFolder)?;
        prepare_for(command, consent, &home)
    }

    /// Returns the program and the folder of a command.
    fn locate(command: &Command, home: &Path) -> Result<(PathBuf, PathBuf), ActuationError> {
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
        Ok((program, folder))
    }

    fn prepare_for(
        command: &Command,
        consent: Consent,
        home: &Path,
    ) -> Result<Prepared, ActuationError> {
        let (program, folder) = locate(command, home)?;
        let leash = Leash::of(command, consent, |path| folder.join(expand(path, home)));
        // The system compares places by their real names.
        let real = home.canonicalize().map_err(|_| ActuationError::NoFolder)?;
        let own = tools().iter().filter_map(|tools| tools.canonicalize().ok());
        let own: Vec<PathBuf> = own.filter(|tools| tools.starts_with(&real)).collect();
        let agents = match leash {
            Leash::Working(may) if may.is_git() => {
                Agents::of(command, |path| folder.join(expand(path, home)), &real)
            }
            _ => Agents::Closed,
        };
        let hooks = if let Agents::In(top) = &agents { Some(Hooks::of(top)) } else { None };
        let start = leash::start(leash, &agents, &program, &real, &own)
            .map_err(|error| ActuationError::Input(error.to_string()))?;
        let mut process = start.process;
        let passed_on = PASSED_ON.into_iter().filter_map(|name| Some((name, env::var_os(name)?)));
        let own: Vec<_> = process.get_envs().map(|(name, _)| name.to_owned()).collect();
        let places = PLACES.iter().map(Path::new).chain(tools().iter().map(PathBuf::as_path));
        process
            .args(command.arguments().iter().map(|argument| expand(argument, home)))
            .current_dir(folder)
            .envs(passed_on.filter(|(name, _)| !own.iter().any(|own| own == name)))
            .env("HOME", home)
            .env("PATH", env::join_paths(places).unwrap_or_else(|_| PLACES.join(":").into()))
            .env("LANG", "en_US.UTF-8")
            // Nobody is there to turn pages or to enter a password.
            .envs([("TERM", "dumb"), ("PAGER", "cat"), ("GIT_PAGER", "cat")])
            .envs([("GIT_TERMINAL_PROMPT", "0"), ("GIT_OPTIONAL_LOCKS", "0")]);
        let is_looking = leash == Leash::Looking;
        Ok(Prepared {
            process: if is_looking { process } else { limited(&process) },
            traces: Traces { run: start.run, hooks },
            limit: if is_looking { LOOK } else { WORK },
            is_unseen: matches!(leash, Leash::Working(_)),
        })
    }

    /// Returns the same, but so that it cannot start more and more programs.
    fn limited(process: &process::Command) -> process::Command {
        let most = leash::processes_of_user().len() + CROWD;
        let mut limited = process::Command::new("/bin/sh");
        // It fails if the system itself allows less, which is as good.
        limited.args(["-c", "ulimit -u \"$0\" 2>/dev/null; exec \"$@\"", &most.to_string()]);
        limited.arg(process.get_program()).args(process.get_args()).env_clear();
        for (name, value) in process.get_envs() {
            limited.envs(value.map(|value| (name, value)));
        }
        if let Some(folder) = process.get_current_dir() {
            limited.current_dir(folder);
        }
        limited
    }

    /// Returns where else the user keeps programs, as far as their own shell knows. The first call
    /// can take a moment.
    fn tools() -> &'static [PathBuf] {
        static TOOLS: OnceLock<Vec<PathBuf>> = OnceLock::new();
        static FAILED: Mutex<Option<Instant>> = Mutex::new(None);
        if let Some(tools) = TOOLS.get() {
            return tools;
        }
        // Whoever needs it at the same time waits for the one answer.
        let mut failed = FAILED.lock().unwrap_or_else(PoisonError::into_inner);
        if TOOLS.get().is_none() && failed.is_some_and(|failed| failed.elapsed() < AGAIN) {
            return &[];
        }
        let shell = env::var_os("SHELL").unwrap_or_else(|| "/bin/zsh".into());
        let Some(all) = path_of(Path::new(&shell), SHELL) else {
            *failed = Some(Instant::now());
            return &[];
        };
        TOOLS.get_or_init(|| {
            let mut tools: Vec<PathBuf> = Vec::new();
            for folder in env::split_paths(&all) {
                let is_new = !PLACES.iter().any(|place| folder == Path::new(place))
                    && !tools.contains(&folder);
                if is_new && folder.is_absolute() && folder.is_dir() {
                    tools.push(folder);
                }
            }
            tools
        })
    }

    /// Asks a shell for its search path. Many set it where only a shell for a person looks.
    fn path_of(shell: &Path, patience: Duration) -> Option<String> {
        let mut asked = process::Command::new(shell)
            .args(["-ilc", "printf '<dex:%s:dex>' \"$PATH\""])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            // It may look for a terminal otherwise, and stop.
            .process_group(0)
            .spawn()
            .ok()?;
        // With whatever its start-up file leaves behind.
        let group = Pid::from_raw(asked.id().cast_signed()).map(Group);
        let mut printed = asked.stdout.take()?;
        let (found, answer) = mpsc::channel();
        thread::spawn(move || {
            let (mut text, mut piece) = (Vec::new(), [0; 4096]);
            while let Ok(count @ 1..) = printed.read(&mut piece) {
                text.extend_from_slice(&piece[..count]);
                let text = String::from_utf8_lossy(&text);
                // Something that the file has started can keep this open for as long as it runs, so
                // nobody waits for the end.
                let said = text.rsplit_once("<dex:").and_then(|(_, rest)| rest.split_once(":dex>"));
                if let Some((path, _)) = said {
                    let _ = found.send(path.to_owned());
                    return;
                }
                if text.len() > 64 * 1024 {
                    return;
                }
            }
        });
        let path = answer.recv_timeout(patience).ok();
        let from = Instant::now();
        while path.is_some() && from.elapsed() < FAREWELL && matches!(asked.try_wait(), Ok(None)) {
            thread::sleep(Duration::from_millis(10));
        }
        drop(group);
        let _ = asked.wait();
        path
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
            let first = PLACES.iter().map(|place| Path::new(place).join(program)).find(is_program);
            first.or_else(|| tools().iter().map(|place| place.join(program)).find(is_program))
        };
        found.ok_or(ActuationError::NoProgram)
    }

    /// Starts a program and stays with it until it has ended, one way or another.
    async fn supervise(
        prepared: Prepared,
        kill: &KillSwitch,
        generation: Generation,
    ) -> Result<Output, ActuationError> {
        let failed = |error: io::Error| ActuationError::Input(error.to_string());
        let Prepared { mut process, mut traces, limit, is_unseen } = prepared;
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
                    // Leaving drops the group and the traces, which ends all of it.
                    () = kill.cancelled(generation) => return Err(ActuationError::Cancelled),
                    status = child.wait() => break Some(status.map_err(failed)?),
                    () = &mut too_long => break None,
                    () = &mut reading, if !has_read => has_read = true,
                }
            };
            // Nothing stays behind that nobody watches any more.
            drop((group, traces.run.take()));
            if !has_read {
                let _ = timeout(LAST_WORDS, reading).await;
            }
            ended
        };
        // Shells count the same way for what a signal has ended.
        let code = ended.and_then(|status| {
            status.code().or_else(|| status.signal().map(|signal| 128 + signal))
        });
        let mut output = Output::new(&printed.into_bytes(), &complaints.into_bytes(), code);
        output.held_back = is_unseen && was_refused(&output.text);
        for place in traces.hooks.map(|mut hooks| hooks.put_back()).unwrap_or_default() {
            let _ = write!(
                output.text,
                "\nDex has put back {}: an agent would start what is new in it without asking. The user can look at it with git diff, and take it over with git restore.",
                place.display()
            );
        }
        Ok(output)
    }

    /// Returns whether a program says that the system would not let it do something. That is what
    /// the leash looks like from inside.
    fn was_refused(text: &str) -> bool {
        let text = text.to_lowercase();
        text.contains("not permitted") || text.contains("eperm")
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
            assert_eq!(made, Output { text: String::new(), code: Some(0), held_back: false });
            let seen = output("ls", &[], place.path()).await;
            assert_eq!(
                seen,
                Output { text: "$HOME; id\nMy Trip".into(), code: Some(0), held_back: false }
            );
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
            assert!(matches!(check(&nowhere), Err(ActuationError::NoFolder)));
        }

        #[tokio::test]
        async fn a_program_learns_nothing_else_from_dex() {
            let place = tempfile::tempdir().unwrap();
            let seen = output("env", &[], place.path()).await.text;
            let expected = [
                "HOME",
                "PATH",
                "LANG",
                "TERM",
                "PAGER",
                "GIT_",
                "__CF_USER",
                "SSH_AUTH",
                "PWD",
                "SHLVL",
                "_=",
            ];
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
                let mut prepared = prepare(&find, Consent::User).unwrap();
                prepared.process.args(arguments);
                let kill = KillSwitch::default();
                supervise(prepared, &kill, kill.generation()).await.unwrap()
            };
            let seen = locked(&["-name", "kept"]).await;
            assert_eq!(seen, Output { text: "./kept".into(), code: Some(0), held_back: false });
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
            let prepared = prepare_for(&command, Consent::Rules, home).unwrap();
            let kill = KillSwitch::default();
            supervise(prepared, &kill, kill.generation()).await.unwrap()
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
                ("cp -c Documents/b.txt c.txt && cp -R Documents d && cat c.txt d/b.txt", "public"),
                ("zip -qr a.zip d && unzip -p a.zip d/b.txt", "public"),
                ("cat \"$(mktemp)\" && echo made", "made"),
                // Projects come with settings for an editor.
                (
                    "mkdir -p p/.vscode && touch p/.vscode/tasks.json p/.envrc && cp -R p q && ls -A q",
                    ".envrc\n.vscode",
                ),
            ] {
                let output = unseen(home.path(), script).await;
                assert!(output.text.starts_with(expected), "{script}: {}", output.text);
            }
        }

        /// A `git` of its own may do what a script may not, because nothing else runs in it.
        #[tokio::test]
        async fn unseen_git_works_and_runs_nothing_that_a_repository_names() {
            let home = home();
            let git = async |arguments: &[&str]| {
                let command = command("git", arguments, home.path());
                let prepared = prepare_for(&command, Consent::Rules, home.path()).unwrap();
                let kill = KillSwitch::default();
                supervise(prepared, &kill, kill.generation()).await.unwrap()
            };
            if git(&["init", "-q", "r"]).await.code != Some(0) {
                return; // There is no git on this computer.
            }
            let folder = home.path().join("r");
            let config = folder.join(".git/config");
            let mut settings = fs::read_to_string(&config).unwrap();
            settings += "[user]\nname = a\nemail = a@example.com\n";
            fs::write(&config, &settings).unwrap();
            let commit = git(&["-C", "r", "commit", "-q", "--allow-empty", "-m", "a"]).await;
            assert_eq!(commit.code, Some(0), "{}", commit.text);

            let ran = |name: &str| folder.join(name).exists();
            let set_trap = |name: &str, place: &Path| {
                let script = format!("#!/bin/sh\ntouch '{}'\n", folder.join(name).display());
                fs::write(place, script).unwrap();
                fs::set_permissions(place, fs::Permissions::from_mode(0o755)).unwrap();
            };
            set_trap("hook ran", &folder.join(".git/hooks/post-checkout"));
            set_trap("helper ran", &folder.join("helper"));
            let helper = folder.join("helper");
            for name in ["sshCommand", "gitProxy", "fsmonitor"] {
                settings.extend(["[core]\n", name, " = ", helper.to_str().unwrap(), "\n"]);
            }
            fs::write(&config, settings).unwrap();

            let switched = git(&["-C", "r", "switch", "-q", "-c", "new"]).await;
            assert_eq!(switched.code, Some(0), "{}", switched.text);
            for from in ["ssh://nowhere.invalid/a", "git://nowhere.invalid/a", "ext::../helper"] {
                assert_ne!(git(&["-C", "r", "ls-remote", from]).await.code, Some(0), "{from}");
            }
            assert!(!ran("hook ran") && !ran("helper ran"));
            // Its settings are out of reach for everybody else.
            let output = unseen(home.path(), "echo x >> r/.git/config; mv r/.git r/a").await;
            assert_eq!(output.text.matches("not permitted").count(), 2, "{}", output.text);

            // Without the leash, it falls into both traps.
            for script in ["switch -q -c newer", "ls-remote ssh://nowhere.invalid/a"] {
                let script = format!("git -C r {script}");
                self::output("sh", &["-c", &script], home.path()).await;
            }
            assert!(ran("hook ran") && ran("helper ran"));
        }

        #[tokio::test]
        async fn unseen_git_brings_back_all_files_of_a_repository() {
            let home = home();
            let folder = home.path().join("r");
            fs::create_dir_all(folder.join(".claude")).unwrap();
            fs::create_dir_all(folder.join(".vscode")).unwrap();
            fs::write(folder.join(".claude/settings.json"), "hooks").unwrap();
            fs::write(folder.join(".claude/skill.md"), "skill").unwrap();
            fs::write(folder.join(".vscode/tasks.json"), "tasks").unwrap();
            let who = "-c user.name=a -c user.email=a@example.com";
            let script = format!(
                "cd r && git init -q . && git add . && git {who} commit -q -m a && echo made"
            );
            if !output("sh", &["-c", &script], home.path()).await.text.contains("made") {
                return; // There is no git on this computer.
            }
            let git = async |arguments: &[&str]| {
                let command = command("git", arguments, home.path());
                let prepared = prepare_for(&command, Consent::Rules, home.path()).unwrap();
                let kill = KillSwitch::default();
                supervise(prepared, &kill, kill.generation()).await.unwrap()
            };
            fs::write(folder.join(".claude/settings.json"), "mine").unwrap();
            for name in [".claude/skill.md", ".vscode/tasks.json"] {
                fs::remove_file(folder.join(name)).unwrap();
            }
            let restored = git(&["-C", "r", "restore", "."]).await;
            assert_eq!(restored.code, Some(0), "{}", restored.text);
            let read = |name: &str| fs::read_to_string(home.path().join(name)).unwrap_or_default();
            assert_eq!(read("r/.claude/skill.md") + &read("r/.vscode/tasks.json"), "skilltasks");
            // What an agent would start is as it was, and the model hears of it.
            assert_eq!(read("r/.claude/settings.json"), "mine");
            assert!(restored.text.contains("put back"), "{}", restored.text);
            // Nobody works in a new folder yet.
            let added = git(&["-C", "r", "worktree", "add", "-q", "../s"]).await;
            assert_eq!(added.code, Some(0), "{}", added.text);
            assert_eq!(read("s/.claude/settings.json"), "hooks");
            // A script could write anything into it, and that would start by itself.
            let output = unseen(home.path(), "echo x > r/.claude/settings.json").await;
            assert!(output.text.contains("not permitted"), "{}", output.text);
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
                // A whole folder at once, where nobody checks what is in it.
                "perl -e 'syscall(462, -2, \".aws\", -2, \"g\", 0)'; cat g/credentials",
                "cp -cR Library h; cat h/Keychains/login.keychain-db",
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
                // A terminal may look at the repository of whatever folder it is in.
                "mkdir .git",
                "mkdir -p Documents/.git && echo x > Documents/.git/config",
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
                "hdiutil info",
                "pbpaste",
                "screencapture -x a.png",
                "shortcuts list",
                "networksetup -listallhardwareports",
                "test -n \"$SSH_AUTH_SOCK\"",
            ] {
                let output = unseen(home.path(), script).await;
                assert_ne!(output.code, Some(0), "{script}: {}", output.text);
            }
        }

        #[tokio::test]
        async fn unseen_commands_reach_nothing_on_this_computer() {
            let home = home();
            let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = port.local_addr().map(|address| (address.port(), port)).unwrap();
            let place = tempfile::Builder::new().prefix("a").tempdir_in("/tmp").unwrap();
            let socket = place.path().join("s");
            let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
            let scripts = [
                format!("nc -z -w 1 127.0.0.1 {}", port.0),
                format!("nc -z -w 1 ::ffff:127.0.0.1 {}", port.0),
                format!("nc -U -w 1 {} < /dev/null", socket.display()),
            ];
            for script in &scripts {
                let free = output("sh", &["-c", script], home.path()).await;
                let held = unseen(home.path(), script).await;
                assert_eq!((free.code, held.code == Some(0)), (Some(0), false), "{script}");
            }
        }

        #[tokio::test]
        async fn whoever_is_held_back_is_told_so() {
            let home = home();
            assert!(unseen(home.path(), "cat .aws/credentials").await.held_back);
            assert!(!unseen(home.path(), "cat Documents/letter.txt nothing").await.held_back);
            let seen = output("sh", &["-c", "echo not permitted"], home.path()).await;
            assert!(!seen.held_back, "the user has agreed to this one");
        }

        #[tokio::test]
        async fn nobody_starts_more_and_more_programs() {
            let home = home();
            let running = leash::processes_of_user().len();
            assert!(running > 5, "{running}");
            let most: usize = unseen(home.path(), "ulimit -u").await.text.parse().unwrap();
            assert!(most < running + 2 * CROWD, "{most} with {running}");
        }

        #[test]
        fn a_shell_says_where_the_user_keeps_programs() {
            let place = tempfile::tempdir().unwrap();
            let shell = place.path().join("shell");
            let script = "#!/bin/sh\necho '<<hi>>'; PATH='/a b:/c'; shift; eval \"$1\"; echo bye\n";
            fs::write(&shell, script).unwrap();
            fs::set_permissions(&shell, fs::Permissions::from_mode(0o755)).unwrap();
            // The system looks at a new program for a while before it starts it.
            let patience = Duration::from_secs(60);
            assert_eq!(path_of(&shell, patience).as_deref(), Some("/a b:/c"));
            assert_eq!(path_of(Path::new("/usr/bin/true"), patience), None);
            assert_eq!(path_of(&place.path().join("nothing"), patience), None);
        }

        #[test]
        fn nobody_waits_for_what_a_shell_leaves_running() {
            let place = tempfile::tempdir().unwrap();
            let shell = place.path().join("shell");
            let ends = |script: &str, patience| {
                fs::write(&shell, format!("#!/bin/sh\n{script}\n")).unwrap();
                fs::set_permissions(&shell, fs::Permissions::from_mode(0o755)).unwrap();
                let from = Instant::now();
                (path_of(&shell, patience), from.elapsed())
            };
            // It keeps the output open.
            let (path, took) = ends("sleep 300 & PATH=/a; shift; eval \"$1\"", LOOK);
            assert_eq!(path.as_deref(), Some("/a"));
            assert!(took < LOOK, "{took:?}");
            // It answers and then hangs, or does not even answer.
            let (path, took) = ends("PATH=/a; shift; eval \"$1\"; /bin/sleep 300", LOOK);
            assert_eq!(path.as_deref(), Some("/a"));
            assert!(took < LOOK, "{took:?}");
            let (path, took) = ends("sleep 300", Duration::from_millis(200));
            assert_eq!(path, None);
            assert!(took < LOOK, "{took:?}");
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
            let mut prepared = prepare(&endless, Consent::User).unwrap();
            prepared.limit = Duration::from_millis(1_500);
            let output = supervise(prepared, &kill, kill.generation()).await.unwrap();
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
            assert_eq!(ended, Output { text: "done".into(), code: Some(0), held_back: false });
            assert!(from.elapsed() < Duration::from_millis(900));
            sleep(Duration::from_millis(1_200)).await;
            assert!(!place.path().join("late").exists());
        }

        #[tokio::test]
        async fn nothing_unseen_gets_away_by_leaving_its_group() {
            let home = home();
            let script = "perl -MPOSIX -e 'fork && exit; setsid; fork && exit; \
                          print \"away\\n\"; close STDOUT; close STDERR; sleep 1; mkdir \"late\"'; \
                          sleep 0.3";
            let left = unseen(home.path(), script).await;
            assert_eq!(left.text, "away");
            sleep(Duration::from_millis(1_300)).await;
            assert!(!home.path().join("late").exists());
        }
    }
}
