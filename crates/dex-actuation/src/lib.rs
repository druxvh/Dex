//! Turns approved actions into operating system input.
//!
//! Nothing in this crate decides whether an action is allowed. That is the job of
//! [`dex_core::safety`], which needs to know what an action would hit; [`Desktop`] answers
//! that question through the accessibility API.

mod accessibility;
#[cfg(target_os = "macos")]
mod agents;
mod apps;
mod commands;
mod displays;
mod followed;
mod glide;
mod input;
#[cfg(target_os = "macos")]
mod keymap;
#[cfg(target_os = "macos")]
mod leash;
mod overrides;
mod page;
mod scroll;
mod sound;
mod video;
mod wheel;

use std::sync::Arc;
use std::sync::mpsc::{Sender, channel};
use std::thread;

use dex_core::action::Action;
use dex_core::command::Output;
use dex_core::event::{Cue, DesktopContext};
use dex_core::geometry::DisplayId;
use dex_core::kill::{Generation, KillSwitch};
use dex_core::reading::Text;
use dex_core::safety::{Consent, Target};
use dex_core::settings::PointerSpeed;
use tokio::sync::oneshot;

pub use accessibility::{has_permission, request_permission};
pub use apps::{AppSearch, FoundApp};
pub use overrides::watch_overrides;
pub use scroll::Lookout;

/// An action could not be carried out.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ActuationError {
    /// The user has not granted the permission.
    #[error(
        "Dex can't use the mouse and keyboard. Allow it under System Settings, Privacy & Security, Accessibility"
    )]
    Denied,
    /// The kill switch fired.
    #[error("stopped by the user")]
    Cancelled,
    /// The user moved the mouse while Dex was using it.
    #[error("the user took over the mouse")]
    TakenOver,
    /// The pointer or the focus is on something else than what was approved.
    #[error("something else was there by then, so Dex did not go on. Look again")]
    Changed,
    /// What was opened has not come to the front.
    #[error("it is opening, but something else is still in front. Look again before you go on")]
    Behind,
    /// A click did not put the cursor into a field.
    #[error("the cursor is not in that field. Look again, or click it and then type")]
    NoFocus,
    /// No application goes by the name.
    #[error("no installed application is clearly called that{}", if similar.is_empty() {
        String::new()
    } else {
        format!(". There is: {similar}")
    })]
    NoApp {
        /// Names that come close.
        similar: String,
    },
    /// An application that should quit is not open.
    #[error("{0} is not open")]
    NotOpen(String),
    /// An application was asked to quit and has not done so.
    #[error("it has not quit yet. Something in it may not be saved, so have a look at it")]
    StillOpen,
    /// There is nothing in front that could scroll.
    #[error("there is nothing in front that Dex could scroll")]
    NothingToScroll,
    /// Somebody wants the next video where there is no feed.
    #[error("this is no feed of short videos, so there is no next one. Look at the page")]
    NoFeed,
    /// The next video of a feed has not come.
    #[error("the page does not go on to another video")]
    NoNext,
    /// Somebody wants a feed to go faster.
    #[error("here each video plays to its end. Say \u{201c}next\u{201d} to skip one")]
    NoPace,
    /// A search has found no video.
    #[error("the search is open, but Dex can't tell which video to start. Look at the page")]
    NoVideo,
    /// There is no such program.
    // It does not say which, because this ends up in the history.
    #[error("there is no such program. Name it without its arguments, or give its full path")]
    NoProgram,
    /// The folder for a command does not exist.
    #[error("the folder to run it in does not exist")]
    NoFolder,
    /// The operating system reported an error.
    #[error("the system refused the input: {0}")]
    Input(String),
    /// The worker thread is gone.
    #[error("input control has stopped")]
    Closed,
}

/// How the hands work.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Manner {
    /// How fast the pointer glides.
    pub speed: PointerSpeed,
    /// They stay on the main display, wherever the focused window is.
    pub only_main: bool,
}

type Job = Box<dyn FnOnce(&mut input::Hands) + Send>;

/// Controls the mouse and keyboard, and inspects the UI.
///
/// Cloning is cheap; all clones share one worker thread, so input never interleaves.
#[derive(Debug, Clone)]
pub struct Desktop {
    jobs: Sender<Job>,
    kill: KillSwitch,
    scroller: Arc<scroll::Scroller>,
}

impl Desktop {
    /// Starts the worker. It calls `on_cue` right before its hands do something else, and must
    /// not be kept waiting by it. The `lookout` hears of whatever scrolls by itself.
    ///
    /// # Errors
    ///
    /// Returns [`ActuationError::Denied`] without the accessibility permission.
    pub fn open(
        kill: KillSwitch,
        manner: Manner,
        on_cue: impl Fn(Cue) + Send + 'static,
        lookout: Lookout,
    ) -> Result<Self, ActuationError> {
        if !has_permission() {
            return Err(ActuationError::Denied);
        }
        accessibility::limit_waits();
        let mut hands = input::Hands::new(kill.clone(), manner, Box::new(on_cue))?;
        let (jobs, queue) = channel::<Job>();
        thread::Builder::new()
            .name("dex-input".into())
            .spawn(move || {
                for job in queue {
                    job(&mut hands);
                }
            })
            .map_err(|error| ActuationError::Input(error.to_string()))?;
        Ok(Self { jobs, kill, scroller: Arc::new(scroll::Scroller::new(lookout)) })
    }

    /// Returns one whose worker is gone, for tests without a permission.
    #[cfg(test)]
    fn without_hands(lookout: Lookout) -> Self {
        let (jobs, _) = channel();
        let scroller = Arc::new(scroll::Scroller::new(lookout));
        Self { jobs, kill: KillSwitch::default(), scroller }
    }

    /// Turns to a display: the positions of what comes next are on that one. `None` stands for the
    /// one with the focused window. Returns which one it is.
    ///
    /// # Errors
    ///
    /// Returns [`ActuationError::Changed`] if there is no such display any more, and
    /// [`ActuationError::Closed`] if the worker is gone.
    pub async fn face(&self, on: Option<DisplayId>) -> Result<DisplayId, ActuationError> {
        self.run(move |hands| hands.face(on)).await?.map(|display| display.id)
    }

    /// Returns the display with the focused window, or `None` if the worker is gone.
    pub async fn at_work(&self) -> Option<DisplayId> {
        self.run(|hands| hands.at_work().id).await.ok()
    }

    /// Carries out an action on `target`, which is what [`Self::target_of`] returned when the
    /// action was approved, unless `generation` has been cancelled. A command returns what it
    /// printed; it runs beside everything else, never touches the mouse or the keyboard, and is
    /// locked in unless the user has seen it.
    ///
    /// # Errors
    ///
    /// Returns [`ActuationError::Changed`] if it would hit something else by now,
    /// [`ActuationError::Cancelled`] or [`ActuationError::TakenOver`] if the user intervened,
    /// all of them even halfway through typing, or [`ActuationError::Input`] if the operating
    /// system refused.
    pub async fn perform(
        &self,
        action: Action,
        target: Option<Target>,
        consent: Consent,
        generation: Generation,
    ) -> Result<Option<Output>, ActuationError> {
        if scroll::disturbs(&action) {
            self.scroller.stop();
        }
        if let Action::AutoScroll { to } = action {
            return scroll::change(self, to, generation).await.map(|()| None);
        }
        if let Action::RunCommand { command } = action {
            return commands::run(command, consent, &self.kill, generation).await.map(Some);
        }
        if let Action::PlayVideo { search } = action {
            return video::play(self, &search, generation).await.map(|()| None);
        }
        self.run(move |hands| hands.perform(&action, target.as_ref(), generation)).await??;
        Ok(None)
    }

    /// Returns all of the text of the page or document in front, also what is scrolled out of sight,
    /// or `None` if the application does not hand it out. Nothing on the screen changes.
    pub async fn read(&self) -> Option<Text> {
        // Not where the hands work, because a long page takes a while.
        tokio::task::spawn_blocking(page::read).await.ok().flatten()
    }

    /// Returns the address of the web page in front, if there is one.
    pub async fn address(&self) -> Option<String> {
        self.run(|_| page::address()).await.ok().flatten()
    }

    /// Returns the identifier of the application in front, if it has one.
    pub async fn front(&self) -> Option<String> {
        self.run(|_| apps::front()).await.ok().flatten()
    }

    /// Returns the UI element or application `action` would affect, or `None` if that is unclear.
    ///
    /// # Errors
    ///
    /// Returns [`ActuationError::NoApp`] or [`ActuationError::NoProgram`] if there is nothing of
    /// that name, and [`ActuationError::Closed`] if the worker is gone.
    pub async fn target_of(&self, action: &Action) -> Result<Option<Target>, ActuationError> {
        let action = action.clone();
        self.run(move |hands| match action {
            Action::Click { at, .. } => {
                let (x, y) = hands.locate(at);
                Ok(accessibility::element_at(x, y))
            }
            Action::Type { .. } | Action::Hotkey { .. } => Ok(accessibility::focused()),
            Action::OpenApp { name } => Ok(Some(hands.apps().find(&name)?.target())),
            Action::QuitApp { name } => Ok(Some(hands.apps().find_running(&name)?.target())),
            Action::RunCommand { command } => commands::check(&command).map(|()| None),
            _ => Ok(None),
        })
        .await?
    }

    /// Returns the names of the installed applications. Only reads them again if one was added
    /// or removed.
    pub async fn apps(&self) -> Vec<String> {
        self.run(|hands| hands.apps().names()).await.unwrap_or_default()
    }

    /// Describes the frontmost application and its visible controls, and what else is open.
    pub async fn context(&self) -> DesktopContext {
        self.run(|hands| DesktopContext {
            browser: hands.apps().default_browser(),
            ..accessibility::context(hands.at_work())
        })
        .await
        .unwrap_or_default()
    }

    /// Tells the hands that somebody has begun to speak, and that this ends whatever scrolls. If they
    /// only want it in another way, it goes on from there.
    pub fn interrupt(&self) {
        self.scroller.interrupt();
    }

    /// Tells the hands that the user wants what was interrupted to be over.
    pub fn forget(&self) {
        self.scroller.forget();
    }

    async fn run<T: Send + 'static>(
        &self,
        job: impl FnOnce(&mut input::Hands) -> T + Send + 'static,
    ) -> Result<T, ActuationError> {
        let (reply, answer) = oneshot::channel();
        self.jobs
            .send(Box::new(move |hands| {
                // The caller may have stopped waiting.
                let _ = reply.send(job(hands));
            }))
            .map_err(|_| ActuationError::Closed)?;
        answer.await.map_err(|_| ActuationError::Closed)
    }
}
