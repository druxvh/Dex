//! The folders of agents in a project, such as `.claude`.
//!
//! An agent starts what is in there as soon as somebody opens the project with it, and does not ask.
//! So a command that nobody has looked at must not write them. `git` has to, if they are part of a
//! repository. Dex looks afterwards whether anything else would start now, and puts back what was
//! there before.

use std::path::{Path, PathBuf};
use std::{fs, io};

use dex_core::command::Command;

/// What these folders are called.
const FOLDERS: [&str; 4] = [".claude", ".codex", ".cursor", ".gemini"];
/// The files in them that say what starts.
const STARTS: [&str; 7] = [
    ".claude/settings.json",
    ".claude/settings.local.json",
    ".codex/config.toml",
    ".codex/hooks.json",
    ".cursor/hooks.json",
    ".cursor/mcp.json",
    ".gemini/settings.json",
];

/// Where a command may write these folders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Agents {
    /// Nowhere.
    Closed,
    /// In this repository, if [`Hooks`] is there to look at it afterwards.
    In(PathBuf),
    /// In a folder that is new, so nobody works in it yet.
    New,
}

impl Agents {
    /// Returns that for a `git` or a `gh` of which each word is known. `path` finds the folder that an
    /// argument stands for, and `home` is the user's own one, by its real name.
    pub(crate) fn of(command: &Command, path: impl Fn(&str) -> PathBuf, home: &Path) -> Self {
        let arguments: Vec<&str> = command.arguments().iter().map(String::as_str).collect();
        let (folder, arguments) = match arguments[..] {
            ["-C", folder, ref rest @ ..] => (path(folder), rest),
            ref all => (path("."), all),
        };
        let folder = folder.canonicalize().unwrap_or(folder);
        let new = match (command.name(), arguments) {
            (Some("git"), ["clone", rest @ ..] | ["worktree", "add", rest @ ..])
            | (Some("gh"), ["repo", "clone", rest @ ..]) => Some(rest),
            _ => None,
        };
        if let Some(rest) = new {
            // A new folder can also be one of these, in a project that is not.
            let is_one = |name: &str| FOLDERS.iter().any(|one| one.eq_ignore_ascii_case(name));
            let is_inside = folder.iter().any(|name| name.to_str().is_none_or(is_one))
                || rest.iter().any(|word| word.split(['/', '=']).any(is_one));
            return if is_inside { Self::Closed } else { Self::New };
        }
        let top = folder.ancestors().find(|folder| folder.join(".git").exists());
        // What is in the user's own folder counts everywhere.
        top.filter(|top| *top != home).map_or(Self::Closed, |top| Self::In(top.to_owned()))
    }

    /// Returns what the sandbox has to know about it: a name, and a folder if it needs one.
    pub(crate) fn rules(&self) -> Vec<(&'static str, PathBuf)> {
        match self {
            Self::Closed => Vec::new(),
            Self::In(top) => vec![("TOP", top.clone())],
            Self::New => vec![("NEW", PathBuf::from("1"))],
        }
    }
}

/// What is at a place.
#[derive(Debug, PartialEq, Eq)]
enum Found {
    Nothing,
    /// A file with this text.
    Text(Vec<u8>),
    /// It leads somewhere else, where a script could write.
    Link(PathBuf),
    Folder,
}

impl Found {
    fn at(path: &Path) -> Self {
        let Ok(about) = path.symlink_metadata() else { return Self::Nothing };
        if about.is_symlink() {
            fs::read_link(path).map_or(Self::Nothing, Self::Link)
        } else if about.is_dir() {
            Self::Folder
        } else {
            fs::read(path).map_or(Self::Nothing, Self::Text)
        }
    }
}

/// What agents start by themselves in a repository, as it was before a command.
#[derive(Debug)]
pub(crate) struct Hooks {
    before: Vec<(PathBuf, Found)>,
}

impl Hooks {
    pub(crate) fn of(top: &Path) -> Self {
        let places = FOLDERS.iter().chain(&STARTS).map(|place| top.join(place));
        Self { before: places.map(|place| (place.clone(), Found::at(&place))).collect() }
    }

    /// Puts back whatever would start something else now, and returns where that was.
    pub(crate) fn put_back(&mut self) -> Vec<PathBuf> {
        let before = std::mem::take(&mut self.before).into_iter();
        // Whoever has it no longer starts nothing.
        let is_new = |(place, before): &(PathBuf, Found)| match (before, Found::at(place)) {
            (_, Found::Nothing | Found::Folder) => false,
            (before, now) => *before != now,
        };
        let put_back = |(place, before): (PathBuf, Found)| {
            // Only the link, and not what it leads to.
            let done = fs::remove_file(&place).and_then(|()| match before {
                Found::Text(text) => fs::write(&place, text),
                Found::Link(to) => link(&to, &place),
                Found::Nothing | Found::Folder => Ok(()),
            });
            done.is_ok().then_some(place)
        };
        before.filter(is_new).filter_map(put_back).collect()
    }
}

/// Also if whoever waits for the command goes away.
impl Drop for Hooks {
    fn drop(&mut self) {
        self.put_back();
    }
}

fn link(to: &Path, place: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(to, place)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_repository_and_a_new_folder_are_open() {
        let place = tempfile::tempdir().unwrap();
        let home = place.path().canonicalize().unwrap();
        for folder in ["app/.git", "app/src", "plain", "app/.claude"] {
            fs::create_dir_all(home.join(folder)).unwrap();
        }
        let agents = |line: &str, folder: &str| {
            let mut words = line.split(' ').map(str::to_owned);
            let command = Command::new(words.next().unwrap(), words.collect(), None).unwrap();
            Agents::of(&command, |path| home.join(folder).join(path), &home)
        };
        let app = Agents::In(home.join("app"));
        assert_eq!(agents("git pull", "app/src"), app);
        assert_eq!(agents("git -C app switch main", "."), app);
        assert_eq!(agents("gh pr checkout 5", "app"), app);
        assert_eq!(agents("git pull", "plain"), Agents::Closed);
        for line in
            ["git clone https://example.com/a", "gh repo clone a/b", "git worktree add ../b"]
        {
            assert_eq!(agents(line, "plain"), Agents::New, "{line}");
        }
        assert_eq!(agents("git clone https://example.com/a app/.claude", "."), Agents::Closed);
        assert_eq!(agents("git clone https://example.com/a .Claude", "app"), Agents::Closed);
        assert_eq!(agents("git clone https://example.com/a hooks", "app/.claude"), Agents::Closed);
        // Whatever is in the user's own folder counts in every project.
        fs::create_dir(home.join(".git")).unwrap();
        assert_eq!(agents("git pull", "plain"), Agents::Closed);
    }

    #[test]
    fn what_would_start_is_put_back() {
        let place = tempfile::tempdir().unwrap();
        let top = place.path();
        let write = |name: &str, text: &str| {
            fs::create_dir_all(top.join(name).parent().unwrap()).unwrap();
            fs::write(top.join(name), text).unwrap();
        };
        let read = |name: &str| fs::read_to_string(top.join(name)).ok();
        write(".claude/settings.json", "mine");
        write(".cursor/mcp.json", "mine");
        let mut hooks = Hooks::of(top);
        // Another branch has these.
        write(".claude/settings.json", "theirs");
        write(".claude/settings.local.json", "theirs");
        write(".claude/skills/a.md", "theirs");
        write("evil/config.toml", "theirs");
        link(Path::new("evil"), &top.join(".codex")).unwrap();
        fs::remove_file(top.join(".cursor/mcp.json")).unwrap();
        let expected = [".codex", ".claude/settings.json", ".claude/settings.local.json"];
        assert_eq!(hooks.put_back(), expected.map(|name| top.join(name)));
        assert_eq!(read(".claude/settings.json").as_deref(), Some("mine"));
        assert_eq!(read(".claude/settings.local.json"), None);
        assert_eq!(read(".codex/config.toml"), None);
        assert_eq!(read("evil/config.toml").as_deref(), Some("theirs"));
        // The rest is there, and what is gone starts nothing.
        assert_eq!(read(".claude/skills/a.md").as_deref(), Some("theirs"));
        assert_eq!(read(".cursor/mcp.json"), None);

        let hooks = Hooks::of(top);
        link(Path::new("../evil/config.toml"), &top.join(".claude/settings.local.json")).unwrap();
        drop(hooks);
        assert_eq!(read(".claude/settings.local.json"), None, "also if nobody waits for it");
        assert_eq!(Hooks::of(top).put_back(), [""; 0].map(PathBuf::from));
    }
}
