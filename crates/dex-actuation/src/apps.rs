//! Finds the application the user means, and opens it or a website.

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use dex_core::safety::{Place, Target};
use dex_core::web::WebAddress;

use crate::ActuationError;

/// How long an application may take until it is in front.
const PATIENCE: Duration = Duration::from_secs(5);
/// How long an application in front may take to show a window. Some have none.
const WINDOW_PATIENCE: Duration = Duration::from_millis(1_500);
const POLL: Duration = Duration::from_millis(25);
/// Applications suggested if there is none by the name the agent used.
const SUGGESTIONS: usize = 5;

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
            own: is_own(&self.path),
            place: Place { role: "AXApplication".to_owned(), ..Place::default() },
            ..Target::default()
        }
    }
}

/// What people and models call some applications.
const NICKNAMES: &[(&str, &str)] = &[
    ("preferences", "systemsettings"),
    ("settings", "systemsettings"),
    ("systempreferences", "systemsettings"),
    ("vscode", "visualstudiocode"),
];

/// Words that say what it is, not which.
const FILLERS: &[&str] = &["app", "application", "browser", "my", "the"];

fn words(name: &str) -> Vec<String> {
    let parts = name.split(|c: char| !c.is_alphanumeric()).filter(|part| !part.is_empty());
    parts.map(str::to_lowercase).collect()
}

/// Returns the application that `request` names, or an error the agent can learn from.
fn pick<'a>(request: &str, installed: &'a [App]) -> Result<&'a App, ActuationError> {
    let asked = words(request);
    let joined = asked.concat();
    let nickname = NICKNAMES.iter().find(|(nickname, _)| *nickname == joined);
    let is_named = |full: &str| installed.iter().find(|app| words(&app.name).concat() == full);
    if let Some(app) = is_named(&joined).or_else(|| is_named(nickname?.1)) {
        return Ok(app);
    }
    // "Chrome" is Google Chrome, and not Google Chrome Dev.
    let telling: Vec<_> = asked.iter().filter(|word| !FILLERS.contains(&word.as_str())).collect();
    let mut fitting: Vec<(usize, &App)> = installed
        .iter()
        .map(|app| (words(&app.name), app))
        .filter(|(own, _)| !telling.is_empty() && telling.iter().all(|word| own.contains(word)))
        .map(|(own, app)| (own.len(), app))
        .collect();
    fitting.sort_by_key(|(length, _)| *length);
    match fitting[..] {
        [(_, app)] => return Ok(app),
        [(shortest, app), (next, _), ..] if shortest < next => return Ok(app),
        _ => {}
    }
    let similar = |app: &&App| {
        let own = words(&app.name);
        telling.iter().any(|word| own.iter().any(|own| own.starts_with(word.as_str())))
    };
    let names = installed.iter().filter(similar).map(|app| app.name.as_str());
    let names = names.take(SUGGESTIONS).collect::<Vec<_>>().join(", ");
    Err(ActuationError::NoApp { similar: names })
}

/// Finds the application that `request` names among those the user has installed.
pub(crate) fn find(request: &str) -> Result<App, ActuationError> {
    let asked = words(request);
    let is_any_browser = asked.iter().any(|word| word == "browser")
        && asked.iter().all(|word| FILLERS.contains(&word.as_str()));
    if is_any_browser && let Some(browser) = browser() {
        return Ok(browser);
    }
    pick(request, &installed()).cloned()
}

/// Opens an application and returns once it is in front, or takes too long.
pub(crate) fn open(
    app: &App,
    check: impl Fn() -> Result<(), ActuationError>,
) -> Result<(), ActuationError> {
    launch(app.path.as_os_str(), &check)?;
    wait_for(|| progress(&app.path), &check, PATIENCE)
}

/// Opens a website in the user's browser.
pub(crate) fn visit(
    address: &WebAddress,
    check: impl Fn() -> Result<(), ActuationError>,
) -> Result<(), ActuationError> {
    launch(address.as_str().as_ref(), &check)?;
    match browser() {
        Some(browser) => wait_for(|| progress(&browser.path), &check, PATIENCE),
        None => Ok(()),
    }
}

/// Hands `what` to the system. It is an absolute path or an address with a scheme, so it cannot
/// pass for an option.
fn launch(
    what: &std::ffi::OsStr,
    check: &impl Fn() -> Result<(), ActuationError>,
) -> Result<(), ActuationError> {
    const OPENER: &str = if cfg!(target_os = "macos") { "/usr/bin/open" } else { "xdg-open" };
    let failed = |error: std::io::Error| ActuationError::Input(error.to_string());
    check()?;
    let mut opener = Command::new(OPENER)
        .arg(what)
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
use macos::{browser, installed, is_own, progress};

#[cfg(target_os = "macos")]
mod macos {
    use std::path::{Path, PathBuf};

    use objc2_app_kit::NSWorkspace;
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
    /// Some applications come in a folder of their own.
    const MAX_DEPTH: usize = 2;

    pub(super) fn installed() -> Vec<App> {
        let mut apps = Vec::new();
        for folder in FOLDERS {
            collect(Path::new(folder), MAX_DEPTH, &mut apps);
        }
        if let Some(home) = std::env::home_dir() {
            collect(&home.join("Applications"), MAX_DEPTH, &mut apps);
        }
        apps
    }

    fn collect(path: &Path, depth: usize, apps: &mut Vec<App>) {
        if path.extension().is_some_and(|extension| extension == "app") {
            apps.push(app(path.to_owned()));
            return;
        }
        let Some(depth) = depth.checked_sub(1) else { return };
        let Ok(entries) = std::fs::read_dir(path) else { return };
        for entry in entries.flatten() {
            collect(&entry.path(), depth, apps);
        }
    }

    fn app(path: PathBuf) -> App {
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

    pub(super) fn progress(path: &Path) -> Progress {
        let Some(front) = NSWorkspace::sharedWorkspace().frontmostApplication() else {
            return Progress::Behind;
        };
        let Some(bundle) = front.bundleURL().and_then(|url| url.path()) else {
            return Progress::Behind;
        };
        let bundle = PathBuf::from(bundle.to_string());
        // Safari has two places.
        if bundle != path && bundle.file_name() != path.file_name() {
            Progress::Behind
        } else if accessibility::has_window(front.processIdentifier()) {
            Progress::Ready
        } else {
            Progress::InFront
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn installed() -> Vec<App> {
    Vec::new()
}

#[cfg(not(target_os = "macos"))]
fn browser() -> Option<App> {
    None
}

#[cfg(not(target_os = "macos"))]
fn is_own(_path: &std::path::Path) -> bool {
    false
}

#[cfg(not(target_os = "macos"))]
fn progress(_path: &std::path::Path) -> Progress {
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

    fn apps(names: &[&str]) -> Vec<App> {
        let app = |name: &&str| App { name: (*name).to_owned(), path: format!("/{name}").into() };
        names.iter().map(app).collect()
    }

    #[test]
    fn applications_go_by_the_names_people_use() {
        let installed = apps(&[
            "Google Chrome Dev",
            "Google Chrome",
            "Safari",
            "Visual Studio Code",
            "Microsoft Teams",
            "System Settings",
            "Notes",
            "MongoDB Compass",
        ]);
        for (request, name) in [
            ("safari", "Safari"),
            ("Safari browser", "Safari"),
            ("the Notes app", "Notes"),
            ("chrome", "Google Chrome"),
            ("Google Chrome Dev", "Google Chrome Dev"),
            ("VS Code", "Visual Studio Code"),
            ("vscode", "Visual Studio Code"),
            ("teams", "Microsoft Teams"),
            ("Settings", "System Settings"),
            ("mongo db compass", "MongoDB Compass"),
        ] {
            assert_eq!(pick(request, &installed).unwrap().name, name, "{request}");
        }
    }

    #[test]
    fn an_unclear_name_is_explained_and_nothing_opens() {
        let installed = apps(&["Microsoft Word", "Microsoft Excel", "Notes"]);
        let error = pick("Microsoft", &installed).unwrap_err().to_string();
        assert!(error.contains("Microsoft Word, Microsoft Excel"), "{error}");
        for request in ["", "the app", "Photoshop", "/Applications/Notes.app/../../evil"] {
            let found = pick(request, &installed);
            assert!(matches!(found, Err(ActuationError::NoApp { .. })), "{request}: {found:?}");
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn every_mac_has_a_finder_and_settings() {
        for name in ["Finder", "Calculator", "Settings"] {
            let app = find(name).unwrap();
            assert!(app.path.is_absolute() && app.path.exists(), "{app:?}");
            assert!(!app.target().own);
        }
        assert!(find("my browser").is_ok());
        assert!(find("Nonsense browser").is_err(), "not just any");
    }
}
