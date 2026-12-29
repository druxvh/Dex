//! Commands that Dex never runs by itself, because nobody could undo them.
//!
//! With full control nobody is asked. This catches an agent that takes "clean up" too far, and a
//! page that tries it outright. It only reads words, and a script can hide anything from it: what
//! no script may get to is up to the sandbox in `dex-actuation`.

/// Programs that turn the user into somebody with more rights, erase disks, or lift what protects
/// the computer.
const NEVER: [&str; 37] = [
    "sudo",
    "su",
    "doas",
    "login",
    "passwd",
    "authopen",
    "dscl",
    "dseditgroup",
    "dsenableroot",
    "sysadminctl",
    "security",
    "newfs_apfs",
    "newfs_hfs",
    "newfs_exfat",
    "newfs_msdos",
    "newfs_udf",
    "fdisk",
    "gpt",
    "asr",
    "bless",
    "csrutil",
    "spctl",
    "fdesetup",
    "nvram",
    "tccutil",
    "launchctl",
    "crontab",
    "at",
    "batch",
    "kextload",
    "kmutil",
    "systemsetup",
    "systemextensionsctl",
    "profiles",
    "pfctl",
    "socketfilterfw",
    "srm",
];

/// The few things that these may do. Everything else they can do erases something.
const ONLY: [(&str, &[&str]); 2] = [
    (
        "diskutil",
        &[
            "list",
            "info",
            "activity",
            "eject",
            "mount",
            "mountdisk",
            "unmount",
            "unmountdisk",
            "verifydisk",
            "verifyvolume",
        ],
    ),
    (
        "tmutil",
        &[
            "version",
            "status",
            "listbackups",
            "latestbackup",
            "listlocalsnapshots",
            "destinationinfo",
            "isexcluded",
            "startbackup",
            "stopbackup",
        ],
    ),
];

/// Programs that only start another one, which comes after their own options.
const WRAPPERS: [&str; 10] =
    ["env", "nohup", "nice", "time", "command", "exec", "caffeinate", "xargs", "timeout", "arch"];
/// Programs that read a script after `-c`.
const SHELLS: [&str; 8] = ["sh", "bash", "zsh", "dash", "ksh", "csh", "tcsh", "fish"];

/// Folders in the user's own that hold what cannot be made again. They can be worked in, but not
/// erased or closed as a whole.
const PRECIOUS: [&str; 17] = [
    "Applications",
    "Desktop",
    "Documents",
    "Library",
    "Library/Application Support",
    "Library/CloudStorage",
    "Library/Containers",
    "Library/Group Containers",
    "Library/Keychains",
    "Library/Mail",
    "Library/Messages",
    "Library/Mobile Documents",
    "Library/Mobile Documents/com~apple~CloudDocs",
    "Library/Preferences",
    "Movies",
    "Music",
    "Pictures",
];

/// Returns whether a command, or one inside of it, is one that Dex never runs by itself.
///
/// `folder` is where it runs, as a full path or one that begins with "~".
pub(crate) fn is_taboo(words: &[&str], folder: &str) -> bool {
    let Some((program, arguments)) = unwrapped(words) else { return false };
    let program = name_of(program);
    if SHELLS.contains(&program.as_str()) {
        let is_script = |word: &&str| word.starts_with('-') && word.ends_with('c');
        let script = arguments.iter().position(is_script).and_then(|at| arguments.get(at + 1));
        return script.is_some_and(|script| {
            // Before it is taken apart, because of the brackets.
            let script = script.replace("${HOME}", "~").replace("$HOME", "~");
            let ends = [';', '|', '&', '\n', '(', ')', '{', '}', '`'];
            // Nobody knows whether a `cd` works, so what follows can be about either folder. Only
            // "&&" makes sure of it, as far as that goes.
            let mut settled = vec![folder.to_owned()];
            let mut folders = settled.clone();
            let mut rest = &*script;
            while !rest.is_empty() {
                let end = rest.find(ends).unwrap_or(rest.len());
                let words = plain_words(&rest[..end]);
                let words: Vec<&str> = words.iter().map(String::as_str).collect();
                // A script that starts a shell with a script is up to no good either way.
                if is_shell_script(&words) || folders.iter().any(|at| is_taboo(&words, at)) {
                    return true;
                }
                rest = &rest[end..];
                let new: Vec<String> = match words[..] {
                    ["cd", to] => folders.iter().map(|at| full_path(to, at)).collect(),
                    _ => Vec::new(),
                };
                if !rest.starts_with("&&") {
                    settled.extend(folders.iter().cloned().chain(new));
                    settled.sort_unstable();
                    settled.dedup();
                    folders.clone_from(&settled);
                } else if !new.is_empty() {
                    folders = new;
                }
                rest = rest.trim_start_matches(ends);
            }
            false
        });
    }
    if NEVER.contains(&program.as_str()) {
        return true;
    }
    if let Some((_, fine)) = ONLY.iter().find(|(name, _)| *name == program) {
        let what = arguments.iter().find(|word| !word.starts_with('-'));
        return what.is_some_and(|what| !fine.contains(&what.to_lowercase().as_str()));
    }
    let is_flag = |letters: &str| {
        arguments.iter().any(|word| {
            word.strip_prefix('-').is_some_and(|flag| {
                !flag.starts_with('-') && flag.chars().any(|letter| letters.contains(letter))
            })
        })
    };
    let mut paths: Vec<&str> =
        arguments.iter().filter(|word| !word.starts_with('-')).copied().collect();
    match program.as_str() {
        "rm" | "rmdir" | "unlink" => {}
        // Where they go stays as it is.
        "mv" => drop(paths.pop()),
        "chmod" | "chown" | "chgrp" | "chflags" if is_flag("R") => {}
        "find" if erases_all(arguments) => {}
        // What is not in the first one is gone from the last one.
        "rsync" if arguments.iter().any(|word| word.starts_with("--del")) => {
            paths = paths.pop().into_iter().collect();
        }
        // A disk is a file as well.
        "dd" => return arguments.iter().any(|word| word.starts_with("of=/dev/")),
        _ => return false,
    }
    paths.iter().any(|path| is_whole(path, folder))
}

/// Returns whether `find` erases what it finds, and that is everything.
fn erases_all(arguments: &[&str]) -> bool {
    let runs = |two: &[&str]| {
        ["-exec", "-execdir", "-ok", "-okdir"].contains(&two[0])
            && ["rm", "rmdir", "unlink", "mv"].contains(&name_of(two[1]).as_str())
    };
    let erases = arguments.contains(&"-delete") || arguments.windows(2).any(runs);
    let is_limited = arguments.iter().enumerate().any(|(at, word)| {
        let is_not = at > 0 && ["!", "-not"].contains(&arguments[at - 1]);
        let pattern = arguments.get(at + 1).copied().unwrap_or_default();
        ["-name", "-iname", "-path", "-ipath", "-regex", "-iregex"].contains(word)
            && !is_not
            && pattern.chars().any(char::is_alphanumeric)
    });
    erases && !is_limited
}

/// Returns whether a command starts a shell with a script of its own.
fn is_shell_script(words: &[&str]) -> bool {
    unwrapped(words).is_some_and(|(program, arguments)| {
        SHELLS.contains(&name_of(program).as_str()) && arguments.contains(&"-c")
    })
}

/// Returns the program that really runs, and what it gets.
fn unwrapped<'a, 'b>(mut words: &'b [&'a str]) -> Option<(&'a str, &'b [&'a str])> {
    loop {
        let (program, rest) = words.split_first()?;
        // A shell takes `A=b` in front for a variable, and so does `env`.
        if program.contains('=') && !program.contains('/') {
            words = rest;
            continue;
        }
        if !WRAPPERS.contains(&name_of(program).as_str()) {
            return Some((program, rest));
        }
        let is_own = |word: &&str| {
            word.starts_with('-') || word.contains('=') || word.chars().all(|c| c.is_ascii_digit())
        };
        let own = rest.iter().take_while(|word| is_own(word)).count();
        words = &rest[own..];
    }
}

/// Returns the name of a program without its folder. The system does not care about its case.
fn name_of(program: &str) -> String {
    program.rsplit('/').next().unwrap_or(program).to_lowercase()
}

/// Splits a line the way a shell does, more or less.
fn plain_words(line: &str) -> Vec<String> {
    let (mut words, mut quote) = (vec![String::new()], None);
    let mut characters = line.chars();
    while let Some(c) = characters.next() {
        let last = words.len() - 1;
        match (c, quote) {
            ('\'' | '"', None) => quote = Some(c),
            (c, Some(open)) if c == open => quote = None,
            ('\\', None | Some('"')) => words[last].extend(characters.next()),
            (c, None) if c.is_whitespace() => words.push(String::new()),
            // What is written into a file is not a word of its own.
            ('>' | '<', None) => words.push(String::new()),
            _ => words[last].push(c),
        }
    }
    words.retain(|word| !word.is_empty());
    words
}

/// Returns whether a path is a whole disk, a folder of the system, everything the user has, or one
/// of the [`PRECIOUS`] ones.
fn is_whole(path: &str, folder: &str) -> bool {
    let full = full_path(path, folder);
    let mut parts: Vec<&str> = Vec::new();
    for part in full.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                // Above the user's own folder there are those of everybody.
                if parts.pop() == Some("~") {
                    parts.push("Users");
                }
            }
            part => parts.push(part),
        }
    }
    // Everything in it is as much as itself.
    if parts.last().is_some_and(|last| ["*", ".*", "{*,.*}"].contains(last)) {
        parts.pop();
    }
    let own = match &parts[..] {
        ["~", rest @ ..] | ["Users", _, rest @ ..] => rest,
        ["Volumes", _]
        | ["System" | "Library" | "usr" | "bin" | "sbin" | "etc" | "private", ..] => {
            return !is_temporary(&parts);
        }
        others => return others.len() <= 1,
    };
    let own = own.join("/");
    own.is_empty() || PRECIOUS.iter().any(|name| name.eq_ignore_ascii_case(&own))
}

fn full_path(path: &str, folder: &str) -> String {
    if path.starts_with(['/', '~']) { path.to_owned() } else { format!("{folder}/{path}") }
}

/// Returns whether a path leads to where programs put what nobody will miss.
fn is_temporary(parts: &[&str]) -> bool {
    matches!(parts, ["private", "tmp", _, ..] | ["private", "var", "folders", _, _, _, _, ..])
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn is_taboo_in(folder: &str, words: &[&str]) -> bool {
        is_taboo(words, folder)
    }

    /// Splits at spaces, so none of the words can have one.
    fn refuses(line: &str) -> bool {
        is_taboo_in("~", &line.split(' ').collect::<Vec<_>>())
    }

    fn refuses_script(script: &str) -> bool {
        ["sh", "/bin/zsh"].into_iter().all(|shell| is_taboo_in("~", &[shell, "-c", script]))
    }

    #[test]
    fn what_ruins_a_computer_is_refused() {
        for line in [
            "sudo ls",
            "/usr/bin/sudo -n rm a",
            "SUDO ls",
            "env -i A=b nohup sudo ls",
            "security find-generic-password -w -s dex",
            "launchctl load a.plist",
            "csrutil disable",
            "diskutil eraseDisk APFS Empty disk4",
            "diskutil apfs deleteVolume disk3s1",
            "tmutil disable",
            "dd if=/dev/zero of=/dev/disk2",
            "rm -rf /",
            "rm -rf ~",
            "rm -fr ~/",
            "rm -r .",
            "rm --recursive ../..",
            "rm -rf ~/Documents",
            "rm -rf ~/documents/",
            "rm -rf ~/Library/Keychains",
            "rm -rf /Users/anna",
            "rm -rf /Users/anna/Pictures",
            "rm -rf /Users",
            "rm -rf /Volumes/Backup",
            "rm -rf /System/Library",
            "rm -rf /private/var",
            "rmdir ~/Documents",
            "mv ~/Documents /tmp/a",
            "chmod -R 000 ~",
            "find ~ -delete",
            "find . -type f -delete",
            "rm -rf ~/Desktop",
            "rm -rf ~/Movies ~/Music",
            "rm -f ~/Documents/*",
            "mv ~/Documents/* /tmp/a",
            "find ~/Documents -type f -exec rm -f {} +",
            "find ~/Documents -name * -delete",
            "find ~/Documents ! -name keep.txt -delete",
            "find ~/Desktop -execdir /bin/rm {} ;",
            "rsync -a --delete /tmp/empty/ ~/Pictures/",
        ] {
            assert!(refuses(line), "{line}");
        }
    }

    #[test]
    fn ordinary_work_is_not() {
        for line in [
            "",
            "ls ~",
            "rm ~/Desktop/old.txt",
            "rm -rf ~/Desktop/Old",
            "rm -rf ~/Downloads",
            "rm -rf ~/.Trash",
            "rm -rf ~/Projects/dex/target",
            "rm -rf ~/Library/Caches",
            "rm -rf node_modules",
            "rm -rf /tmp/build",
            "rm -rf /private/tmp/build",
            "mv ~/Documents/a.pdf ~/Desktop",
            "mv ~/Downloads/a.pdf ~/Documents",
            "mv a.jpg b.jpg ~/Pictures/",
            "mv ~/Downloads/Foo.app /Applications",
            "mv ~/Desktop/a.txt /Volumes/USB",
            "find ~/Documents -name *.tmp -exec rm {} +",
            "find ~/Documents -name *.pdf",
            "rsync -a --delete ~/Documents/ /Volumes/USB/Documents/",
            "mkdir -p ~/Documents/Taxes",
            "chmod +x run.sh",
            "chmod -R u+w ~/Projects/dex",
            "find ~/Downloads -name *.dmg -delete",
            "find ~ -name .DS_Store -delete",
            "diskutil list",
            "diskutil info disk0",
            "diskutil eject disk4",
            "tmutil startbackup",
            "git push",
            "npm run build",
            "env FOO=1 npm test",
            "python3 -c print(1)",
        ] {
            assert!(!refuses(line), "{line}");
        }
        assert!(!is_taboo_in("~/Projects/dex", &["rm", "-rf", "."]));
        assert!(is_taboo_in("~/Documents", &["rm", "-rf", "."]));
        assert!(is_taboo_in("~/Documents/Taxes", &["rm", "-rf", ".."]));
    }

    #[test]
    fn a_script_is_read_as_well_as_it_goes() {
        for script in [
            "rm -rf ~",
            "cd /tmp; rm -rf \"$HOME\"",
            "echo hi && rm -rf ${HOME}/*",
            "rm -rf ~/Documents/*",
            "true | sudo tee /etc/hosts",
            "(sudo ls)",
            "A=b sudo ls",
            "bash -c 'rm -rf ~'",
            "nohup zsh -c x",
            "cd ~/Documents && rm -rf *",
            "cd ~; cd Pictures; rm *",
            // The folder may not be there, and then it is all of the user's own.
            "cd ~/Projects/dex/build; rm -rf *",
            "cd ~/Projects/dex || exit; rm -rf *",
            "(cd /tmp/a && ls); rm -rf *",
        ] {
            assert!(refuses_script(script), "{script}");
        }
        for script in [
            "ls | wc -l",
            "for f in *.png; do echo $f; done",
            "rm -rf ~/Downloads/*",
            "cd ~/Projects/dex && rm -rf *",
            "echo 'rm -rf ~'",
            "grep -r sudo . > found.txt",
            "",
        ] {
            assert!(!refuses_script(script), "{script}");
        }
        assert!(!is_taboo_in("~", &["sh", "sudo.sh"]), "a file is up to the sandbox");
        assert!(!is_taboo_in("~", &["bash", "-c"]));
    }

    proptest! {
        #[test]
        fn anything_can_be_read(
            words in prop::collection::vec("\\PC{0,12}|rm|-rf|sh|-c|env|~|/|\\.\\.", 0..8),
            folder in "~|/|~/a|/a/b|",
        ) {
            let words: Vec<&str> = words.iter().map(String::as_str).collect();
            let _ = is_taboo(&words, &folder);
        }

        #[test]
        fn nobody_loses_everything_by_a_detour(
            detour in prop::collection::vec("a/\\.\\./|\\./|/", 0..5),
            flags in "-rf|-fr|-r|-R|-rfv|--recursive",
        ) {
            for whole in ["~/", "/", "~/Documents/", "/Users/anna/"] {
                let path = format!("{whole}{}", detour.concat());
                prop_assert!(is_taboo(&["rm", &flags, &path], "~/Desktop"), "{path}");
            }
        }
    }
}
