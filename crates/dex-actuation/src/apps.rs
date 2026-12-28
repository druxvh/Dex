//! Finds the application the user means, and opens it or a website.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use dex_core::apps::{NoneSuch, is_any_browser, likely, typed};
use dex_core::safety::{Owner, Place, Target};
use dex_core::web::WebAddress;

use crate::ActuationError;

/// How long an application may take until it is in front.
const PATIENCE: Duration = Duration::from_secs(5);
/// How long an application in front may take to show a window. Some have none.
const WINDOW_PATIENCE: Duration = Duration::from_millis(1_500);
const POLL: Duration = Duration::from_millis(25);
/// How long an application may take to quit. Then it is most likely asking about something.
const QUIT_PATIENCE: Duration = Duration::from_secs(3);
/// How long to remember the default browser. People change it about once a year.
const BROWSER_LASTS: Duration = Duration::from_secs(60);
/// Some applications come in a folder of their own.
const MAX_DEPTH: usize = 2;

/// An application on this computer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct App {
    name: String,
    path: PathBuf,
}

impl App {
    /// Describes what would open, for the safety gate and the user.
    pub(crate) fn target(&self) -> Target {
        Target {
            names: vec![self.name.clone()],
            owner: if is_own(&self.path) { Owner::Dex } else { Owner::App },
            place: Place { role: "AXApplication".to_owned(), ..Place::default() },
            ..Target::default()
        }
    }
}

/// The installed applications. Reading them takes a while, so they are kept, and read again once
/// one was added or removed.
#[derive(Debug, Default)]
pub(crate) struct Catalog {
    apps: Vec<App>,
    /// Every folder that was read, and when something was last added to it or removed.
    folders: Vec<(PathBuf, Option<SystemTime>)>,
    /// The default browser, and when Dex asked for it.
    browser: Option<(Option<String>, Instant)>,
}

impl Catalog {
    /// Returns the applications of right now.
    pub(crate) fn apps(&mut self) -> &[App] {
        self.apps_in(&roots())
    }

    fn apps_in(&mut self, roots: &[PathBuf]) -> &[App] {
        let is_current = !self.folders.is_empty()
            && self.folders.iter().all(|(folder, changed)| last_change(folder) == *changed);
        if !is_current {
            self.apps.clear();
            self.folders.clear();
            for root in roots {
                self.collect(root.clone(), MAX_DEPTH);
            }
        }
        &self.apps
    }

    fn collect(&mut self, path: PathBuf, depth: usize) {
        if path.extension().is_some_and(|extension| extension == "app") {
            self.apps.push(app(path));
            return;
        }
        let Some(depth) = depth.checked_sub(1) else { return };
        let changed = last_change(&path);
        let entries = std::fs::read_dir(&path);
        if entries.is_ok() || !path.exists() {
            // One that is missing may appear.
            self.folders.push((path, changed));
        }
        for entry in entries.into_iter().flatten().flatten() {
            self.collect(entry.path(), depth);
        }
    }

    pub(crate) fn names(&mut self) -> Vec<String> {
        self.apps().iter().map(|app| app.name.clone()).collect()
    }

    /// Returns the name of the application that opens websites.
    pub(crate) fn default_browser(&mut self) -> Option<String> {
        let is_known = self.browser.as_ref().is_some_and(|(_, at)| at.elapsed() < BROWSER_LASTS);
        if !is_known {
            self.browser = Some((browser().map(|browser| browser.name), Instant::now()));
        }
        self.browser.as_ref()?.0.clone()
    }

    /// Finds the application that `request` names among those the user has installed.
    pub(crate) fn find(&mut self, request: &str) -> Result<App, ActuationError> {
        if is_any_browser(request)
            && let Some(browser) = browser()
        {
            return Ok(browser);
        }
        pick(request, self.apps()).cloned()
    }

    /// Finds an application that can be asked to quit.
    pub(crate) fn find_running(&mut self, request: &str) -> Result<Running, ActuationError> {
        let app = self.find(request)?;
        let process =
            running(&app.path).ok_or_else(|| ActuationError::NotOpen(app.name.clone()))?;
        Ok(Running { app, process })
    }
}

/// An application that somebody may be looking for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundApp {
    /// Its name, in the user's language.
    pub name: String,
    /// Where it is installed.
    pub path: PathBuf,
}

/// Looks through the installed applications while somebody types. That needs no permission, and
/// it opens nothing: that is up to [`crate::Desktop`].
#[derive(Debug, Default)]
pub struct AppSearch(Catalog);

impl AppSearch {
    /// Returns up to `most` applications whose names `text` begins, the best first.
    pub fn find(&mut self, text: &str, most: usize) -> Vec<FoundApp> {
        let apps = self.0.apps();
        let names: Vec<&str> = apps.iter().map(|app| app.name.as_str()).collect();
        let found = typed(text, &names, most).into_iter().map(|index| &apps[index]);
        found.map(|app| FoundApp { name: app.name.clone(), path: app.path.clone() }).collect()
    }
}

fn last_change(folder: &Path) -> Option<SystemTime> {
    std::fs::metadata(folder).and_then(|folder| folder.modified()).ok()
}

/// Returns the application that `request` names, or an error the agent can learn from.
fn pick<'a>(request: &str, installed: &'a [App]) -> Result<&'a App, ActuationError> {
    let names: Vec<&str> = installed.iter().map(|app| app.name.as_str()).collect();
    match likely(request, &names) {
        Ok(index) => Ok(&installed[index]),
        Err(NoneSuch { similar }) => Err(ActuationError::NoApp { similar: similar.join(", ") }),
    }
}

/// An application that is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Running {
    app: App,
    process: i32,
}

impl Running {
    /// Describes what would quit, for the safety gate and the user.
    pub(crate) fn target(&self) -> Target {
        let mut target = self.app.target();
        target.place.process = self.process;
        target
    }

    /// Asks the application to quit, and returns once it has. It is never forced to: if
    /// something is not saved it asks the user, and that can take as long as it likes.
    pub(crate) fn quit(
        &self,
        check: impl Fn() -> Result<(), ActuationError>,
    ) -> Result<(), ActuationError> {
        check()?;
        ask_to_quit(self.process);
        until_gone(|| is_running(self.process), check, QUIT_PATIENCE)
    }
}

fn until_gone(
    is_running: impl Fn() -> bool,
    check: impl Fn() -> Result<(), ActuationError>,
    patience: Duration,
) -> Result<(), ActuationError> {
    let deadline = Instant::now() + patience;
    while is_running() {
        if Instant::now() > deadline {
            return Err(ActuationError::StillOpen);
        }
        check()?;
        thread::sleep(POLL);
    }
    Ok(())
}

/// Opens an application and returns once it is in front, or takes too long.
pub(crate) fn open(
    app: &App,
    check: impl Fn() -> Result<(), ActuationError>,
) -> Result<(), ActuationError> {
    launch(&[app.path.as_os_str()], &check)?;
    wait_for(|| progress(&app.path), &check, PATIENCE)
}

/// Returns the process of the user's browser, if it is open.
pub(crate) fn browser_process() -> Option<i32> {
    running(&browser()?.path)
}

/// Returns whether the user has their browser in front.
pub(crate) fn is_browsing() -> bool {
    browser().is_none_or(|browser| progress(&browser.path) != Progress::Behind)
}

/// Opens a website in the user's browser, and leaves that where it is, behind whatever is in front.
pub(crate) fn visit_behind(
    address: &WebAddress,
    check: impl Fn() -> Result<(), ActuationError>,
) -> Result<(), ActuationError> {
    const BEHIND: &[&str] = if cfg!(target_os = "macos") { &["-g"] } else { &[] };
    let all: Vec<&OsStr> =
        BEHIND.iter().copied().chain([address.as_str()]).map(OsStr::new).collect();
    launch(&all, &check)
}

/// Opens a website in the user's browser, and brings that to the front.
pub(crate) fn visit(
    address: &WebAddress,
    check: impl Fn() -> Result<(), ActuationError>,
) -> Result<(), ActuationError> {
    launch(&[address.as_str().as_ref()], &check)?;
    match browser() {
        Some(browser) => wait_for(|| progress(&browser.path), &check, PATIENCE),
        None => Ok(()),
    }
}

/// Hands something to the system. The last of `what` is an absolute path or an address with a scheme,
/// so it cannot pass for an option.
fn launch(
    what: &[&OsStr],
    check: &impl Fn() -> Result<(), ActuationError>,
) -> Result<(), ActuationError> {
    const OPENER: &str = if cfg!(target_os = "macos") { "/usr/bin/open" } else { "xdg-open" };
    let failed = |error: std::io::Error| ActuationError::Input(error.to_string());
    check()?;
    let mut opener = Command::new(OPENER)
        .args(what)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(failed)?;
    let deadline = Instant::now() + PATIENCE;
    loop {
        match opener.try_wait().map_err(failed)? {
            Some(status) if status.success() => return Ok(()),
            Some(_) => return Err(ActuationError::Input("it could not be opened".to_owned())),
            // It goes on by itself.
            None if Instant::now() > deadline => return Ok(()),
            None => thread::sleep(POLL),
        }
    }
}

/// Waits until an application is in front. Fails if it is not after `patience`, because what
/// follows would reach another one.
fn wait_for(
    progress: impl Fn() -> Progress,
    check: &impl Fn() -> Result<(), ActuationError>,
    patience: Duration,
) -> Result<(), ActuationError> {
    let mut deadline = Instant::now() + patience;
    let mut is_in_front = false;
    loop {
        check()?;
        let progress = progress();
        if progress != Progress::Behind && !is_in_front {
            is_in_front = true;
            deadline = Instant::now() + WINDOW_PATIENCE;
        }
        if progress == Progress::Ready {
            return Ok(());
        }
        if Instant::now() > deadline {
            return if is_in_front { Ok(()) } else { Err(ActuationError::Behind) };
        }
        thread::sleep(POLL);
    }
}

/// How far an application is that was opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(target_os = "macos"), expect(dead_code, reason = "nothing can tell"))]
enum Progress {
    /// Something else is in front.
    Behind,
    /// It is in front, without a window.
    InFront,
    Ready,
}

#[cfg(target_os = "macos")]
pub(crate) use macos::front;
#[cfg(target_os = "macos")]
use macos::{app, ask_to_quit, browser, is_own, is_running, progress, roots, running};

#[cfg(target_os = "macos")]
mod macos {
    use std::path::{Path, PathBuf};

    use objc2_app_kit::{NSRunningApplication, NSWorkspace};
    use objc2_foundation::{NSBundle, NSFileManager, NSString, NSURL};

    use super::{App, Progress};
    use crate::accessibility;

    /// Where applications are installed. Nothing in Downloads counts, for example.
    const FOLDERS: &[&str] = &[
        "/Applications",
        "/System/Applications",
        "/System/Cryptexes/App/System/Applications",
        "/System/Library/CoreServices/Finder.app",
    ];

    pub(super) fn roots() -> Vec<PathBuf> {
        let home = std::env::home_dir().map(|home| home.join("Applications"));
        FOLDERS.iter().map(PathBuf::from).chain(home).collect()
    }

    pub(super) fn app(path: PathBuf) -> App {
        // In the user's language.
        let name = NSFileManager::defaultManager()
            .displayNameAtPath(&NSString::from_str(&path.to_string_lossy()))
            .to_string();
        App { name: name.trim_end_matches(".app").to_owned(), path }
    }

    pub(super) fn browser() -> Option<App> {
        let any = NSURL::URLWithString(&NSString::from_str("https://example.com"))?;
        let url = NSWorkspace::sharedWorkspace().URLForApplicationToOpenURL(&any)?;
        Some(app(url.path()?.to_string().into()))
    }

    pub(super) fn is_own(path: &Path) -> bool {
        const OWN: &str = "com.druxvh.dex";
        let path = NSString::from_str(&path.to_string_lossy());
        NSBundle::bundleWithPath(&path)
            .and_then(|bundle| bundle.bundleIdentifier())
            .is_some_and(|identifier| identifier.to_string().starts_with(OWN))
    }

    /// Returns whether a process belongs to the application at `path`.
    fn is_from(app: &NSRunningApplication, path: &Path) -> bool {
        let bundle = app.bundleURL().and_then(|url| url.path()).map(|path| path.to_string());
        // Safari has two places.
        bundle.is_some_and(|bundle| {
            Path::new(&bundle) == path || Path::new(&bundle).file_name() == path.file_name()
        })
    }

    /// Returns the process of an application that is open. The Finder does not count: without it
    /// there is no desktop.
    pub(super) fn running(path: &Path) -> Option<i32> {
        const ALWAYS_OPEN: &str = "com.apple.finder";
        let bundle = NSBundle::bundleWithPath(&NSString::from_str(path.to_str()?))?;
        let identifier = bundle.bundleIdentifier()?;
        if identifier.to_string() == ALWAYS_OPEN {
            return None;
        }
        // The workspace has a list too, but it is only as new as the last turn of the main loop.
        let apps = NSRunningApplication::runningApplicationsWithBundleIdentifier(&identifier);
        apps.iter().find(|app| is_from(app, path)).map(|app| app.processIdentifier())
    }

    pub(super) fn is_running(process: i32) -> bool {
        NSRunningApplication::runningApplicationWithProcessIdentifier(process)
            .is_some_and(|app| !app.isTerminated())
    }

    /// Does the same as Quit in the menu of the application. Never `forceTerminate`, which would
    /// lose whatever is not saved.
    pub(super) fn ask_to_quit(process: i32) {
        if let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(process) {
            // Whether it was asked says nothing about whether it does.
            let _ = app.terminate();
        }
    }

    /// Returns the identifier of the application in front.
    pub(crate) fn front() -> Option<String> {
        let front = NSWorkspace::sharedWorkspace().frontmostApplication()?;
        front.bundleIdentifier().map(|identifier| identifier.to_string())
    }

    pub(super) fn progress(path: &Path) -> Progress {
        let Some(front) = NSWorkspace::sharedWorkspace().frontmostApplication() else {
            return Progress::Behind;
        };
        if !is_from(&front, path) {
            Progress::Behind
        } else if accessibility::has_window(front.processIdentifier()) {
            Progress::Ready
        } else {
            Progress::InFront
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn roots() -> Vec<PathBuf> {
    Vec::new()
}

#[cfg(not(target_os = "macos"))]
fn app(path: PathBuf) -> App {
    let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    App { name, path }
}

#[cfg(not(target_os = "macos"))]
fn running(_path: &Path) -> Option<i32> {
    None
}

#[cfg(not(target_os = "macos"))]
fn is_running(_process: i32) -> bool {
    false
}

#[cfg(not(target_os = "macos"))]
fn ask_to_quit(_process: i32) {}

#[cfg(not(target_os = "macos"))]
fn browser() -> Option<App> {
    None
}

#[cfg(not(target_os = "macos"))]
fn is_own(_path: &Path) -> bool {
    false
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn front() -> Option<String> {
    None
}

#[cfg(not(target_os = "macos"))]
fn progress(_path: &Path) -> Progress {
    Progress::Ready
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_application_that_stays_behind_is_not_open() {
        let fine = || Ok(());
        let wait = |progress| wait_for(|| progress, &fine, Duration::from_millis(30));
        assert!(matches!(wait(Progress::Behind), Err(ActuationError::Behind)));
        assert!(wait(Progress::Ready).is_ok());
        let stopped = || Err(ActuationError::Cancelled);
        let outcome = wait_for(|| Progress::Behind, &stopped, PATIENCE);
        assert!(matches!(outcome, Err(ActuationError::Cancelled)));
    }

    #[test]
    fn an_application_that_asks_about_unsaved_work_stays_open() {
        let patience = Duration::from_millis(30);
        let fine = || Ok(());
        assert_eq!(until_gone(|| true, fine, patience), Err(ActuationError::StillOpen));
        assert_eq!(until_gone(|| false, fine, patience), Ok(()));
        let stopped = || Err(ActuationError::Cancelled);
        assert_eq!(until_gone(|| true, stopped, patience), Err(ActuationError::Cancelled));
    }

    #[test]
    fn an_unclear_name_is_explained_and_nothing_opens() {
        let app = |name: &str| App { name: name.to_owned(), path: format!("/{name}").into() };
        let installed = ["Microsoft Word", "Microsoft Excel", "Notes"].map(app);
        assert_eq!(pick("the Notes app", &installed), Ok(&installed[2]));
        let error = pick("Microsoft", &installed).unwrap_err().to_string();
        assert!(error.contains("Microsoft Word, Microsoft Excel"), "{error}");
    }

    #[test]
    fn the_list_is_read_again_only_when_an_application_comes_or_goes() {
        let place = tempfile::tempdir().unwrap();
        let (root, later) = (place.path().join("Applications"), place.path().join("Later"));
        let install = |path: &str| std::fs::create_dir_all(root.join(path)).unwrap();
        let mut catalog = Catalog::default();
        let mut names = || {
            let apps = catalog.apps_in(&[root.clone(), later.clone()]);
            let mut names: Vec<_> = apps
                .iter()
                .map(|app| app.path.file_stem().unwrap().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        };
        install("One.app/Contents/Helper.app");
        install("Suite/Two.app");
        assert_eq!(names(), ["One", "Two"], "not what is inside of one");
        install("Suite/Three.app");
        assert_eq!(names(), ["One", "Three", "Two"]);
        std::fs::remove_dir_all(root.join("One.app")).unwrap();
        assert_eq!(names(), ["Three", "Two"]);
        std::fs::create_dir_all(later.join("Four.app")).unwrap();
        assert_eq!(names(), ["Four", "Three", "Two"], "the folder was not there before");

        let before = catalog.apps_in(&[root.clone(), later.clone()]).as_ptr();
        let after = catalog.apps_in(&[root.clone(), later.clone()]).as_ptr();
        assert_eq!(before, after, "nothing changed, so nothing is read");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn every_mac_has_a_finder_and_settings() {
        let mut catalog = Catalog::default();
        for name in ["Finder", "Calculator", "Settings"] {
            let app = catalog.find(name).unwrap();
            assert!(app.path.is_absolute() && app.path.exists(), "{app:?}");
            assert_eq!(app.target().owner, Owner::App);
        }
        assert!(catalog.find("my browser").is_ok());
        assert!(catalog.find("Nonsense browser").is_err(), "not just any");
        assert!(catalog.names().contains(&"Calculator".to_owned()));
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "opens and quits the Calculator, so run it while nobody uses that"]
    fn quits_an_application_the_way_its_menu_does() {
        let mut catalog = Catalog::default();
        assert!(catalog.find_running("Calculator").is_err(), "somebody uses it");
        let path = catalog.find("Calculator").unwrap().path;
        launch(&[path.as_os_str()], &|| Ok(())).unwrap();
        // It cannot react to being asked while it is still starting.
        thread::sleep(Duration::from_secs(3));
        let from = Instant::now();
        catalog.find_running("the calculator app").unwrap().quit(|| Ok(())).unwrap();
        assert!(from.elapsed() < QUIT_PATIENCE);
        assert!(catalog.find_running("Calculator").is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_finder_cannot_quit() {
        let found = Catalog::default().find_running("Finder");
        assert!(matches!(found, Err(ActuationError::NotOpen(_))), "{found:?}");
    }
}
