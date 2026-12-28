//! Events on the internal bus, and the messages exchanged with the agent.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::action::{Action, ActionId};
use crate::command::Output;
use crate::geometry::{DisplayId, Point, Rect};
use crate::kill::Generation;
use crate::reading::{Sheet, Text};
use crate::safety::Reason;
use crate::scroll::Motion;
use crate::settings::Appearance;

/// What the agent is doing, shown by the notch.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AgentState {
    /// Waiting for the user.
    #[default]
    Idle,
    /// The user is speaking.
    Listening,
    /// Waiting for the model.
    Thinking,
    /// The agent is replying.
    Speaking,
}

/// Who a caption belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum Speaker {
    /// The person at the computer.
    User,
    /// Dex.
    Agent,
}

/// A piece of live transcript.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Caption {
    /// Who is speaking.
    pub speaker: Speaker,
    /// Text to append to this speaker's current line.
    pub delta: String,
    /// The line is complete; the next caption starts a new one.
    pub done: bool,
}

/// Where an action is in its life.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ActionStatus {
    /// Waiting for the user to approve or reject it.
    AwaitingApproval {
        /// Why the gate asked.
        reason: Reason,
    },
    /// Allowed, and happening right now.
    Running,
    /// Finished successfully.
    Done,
    /// Refused by the safety gate or by the user.
    Denied {
        /// Explanation for the user and the model.
        message: String,
        /// Whether Dex asked the user, who then knows about it.
        #[serde(default)]
        asked: bool,
    },
    /// Stopped by the kill switch or by the user speaking.
    Cancelled,
    /// The operating system refused it.
    Failed {
        /// Explanation for the user and the model.
        message: String,
    },
}

/// An action and what became of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct ActionRecord {
    /// Identifier chosen by the agent.
    pub id: ActionId,
    /// The action itself.
    pub action: Action,
    /// Human-readable summary that never contains typed text.
    pub summary: String,
    /// Latest status.
    pub status: ActionStatus,
}

/// What Dex's hands are doing right now, so that the overlay can make it visible.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Cue {
    /// The pointer sets off, and arrives after `millis`.
    Glide {
        /// Where it is.
        from: Point,
        /// Where it goes.
        to: Point,
        /// How long that takes.
        millis: u32,
    },
    /// A mouse button goes down where the pointer is.
    Press,
    /// Text goes into a field. Never says which text.
    Typing {
        /// The field, if its place is known.
        area: Option<Rect>,
    },
    /// The hands are still again.
    Rest,
}

/// What small talk does to Dex, which shows in its face. It asks for nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum Feeling {
    /// "Thank you."
    Thanked,
    /// "Cool", "good job".
    Praised,
    /// "Love you."
    Loved,
    /// "Hello", "good morning".
    Greeted,
    /// "You're so cute."
    Flattered,
    /// "Good boy", "sorry".
    Petted,
    /// "Haha."
    Amused,
    /// "Yay", "congratulations".
    Cheered,
    /// "Bad Dex."
    Scolded,
    /// "Good night", "see you later".
    Dismissed,
    /// "Boo!"
    Spooked,
    /// "Let's dance."
    Danced,
}

impl Feeling {
    /// Returns whether the words for it can be the answer to a question: "Great" is a yes, and
    /// "hello" may be what Dex should write. Nobody answers with thanks.
    #[must_use]
    pub const fn can_answer(self) -> bool {
        !matches!(self, Self::Thanked | Self::Loved)
    }
}

/// Something that happened, for any loop or window that cares.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export)]
pub enum Event {
    /// A session started or ended.
    Session {
        /// Whether Dex is now watching and listening.
        active: bool,
    },
    /// The agent changed state.
    State {
        /// The new state.
        state: AgentState,
    },
    /// Live transcript.
    Caption(Caption),
    /// An action changed status.
    Action(ActionRecord),
    /// Dex's hands began to do something else.
    Hands {
        /// What they do.
        cue: Cue,
    },
    /// Dex goes on with another display, and draws there from now on.
    Display {
        /// Which one.
        id: DisplayId,
    },
    /// The model's server asked for a pause, and Dex goes on after it.
    Waiting {
        /// Who asked for it.
        service: String,
        /// Length of the pause.
        seconds: u32,
    },
    /// The model has answered once.
    Used {
        /// What that cost, there and back, or `None` if its server does not say.
        tokens: Option<u32>,
    },
    /// What the user has said so far. The next one replaces it.
    Hearing {
        /// The words up to now.
        text: String,
    },
    /// Whether Dex takes the next words for a request even without its name.
    FollowUp {
        /// It does.
        open: bool,
    },
    /// Tasks that wait until the current one is done.
    Queue {
        /// What the user asked for, the next one first.
        tasks: Vec<String>,
    },
    /// The user said something kind.
    Feeling {
        /// What it does to Dex.
        feeling: Feeling,
    },
    /// Something began to scroll by itself, or does it in another way.
    Scrolls {
        /// What goes on. `None` if nothing does any more.
        motion: Option<Motion>,
    },
    /// Whether Dex listens to what the Mac plays, which it only does when the user asks for it.
    Sound {
        /// It does.
        on: bool,
    },
    /// Something for the user to read in the box.
    Sheet {
        /// What is new of it.
        part: Sheet,
    },
    /// The agent asks whether the box has an answer to this, which would save the model.
    Lookup {
        /// Which question it is.
        id: ActionId,
        /// What the user said.
        text: String,
    },
    /// The user started speaking over the agent.
    BargeIn,
    /// The kill switch fired.
    Killed,
    /// The user chose another look.
    Appearance(Appearance),
    /// Something went wrong that the user should know about.
    Problem {
        /// What happened and what to do about it.
        message: String,
    },
}

/// What is open on the desktop, so the agent knows what it is looking at.
///
/// The agent decides how much of it a model gets to know.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DesktopContext {
    /// Name of the frontmost application.
    pub app: Option<String>,
    /// Title of its focused window.
    pub window: Option<String>,
    /// Controls the user can see, with their positions.
    pub controls: Vec<Control>,
    /// Applications with an icon in the Dock that are open, the newest last. Neither the one in
    /// front nor Dex.
    #[serde(default)]
    pub running: Vec<String>,
    /// The application that opens websites.
    #[serde(default)]
    pub browser: Option<String>,
    /// The display with the focused window. All positions are on it.
    #[serde(default)]
    pub display: Option<DisplayId>,
    /// Another application is sending sound to the speakers.
    #[serde(default)]
    pub is_playing: bool,
}

/// One on-screen control from the accessibility tree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Control {
    /// Accessibility role, such as `AXButton`.
    pub role: String,
    /// Visible name.
    pub label: String,
    /// Centre of the control.
    pub center: crate::geometry::Point,
}

/// Something the agent wants to know from the desktop. Nothing changes there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Query {
    /// What the box makes of a text, such as a sum or an amount of money. If it has an answer, the
    /// box also shows it.
    Answer {
        /// What the user said.
        text: String,
    },
    /// Everything there is to read in the page or document in front, also what is out of sight.
    Page,
    /// Whether the agent can hear what the Mac plays. If it can, that begins right away and goes on
    /// until [`AgentMessage::HeardEnough`]. Only for a user who has asked for it.
    Sound {
        /// The stamp of the request. If it is stale by the time the user has allowed it, nobody
        /// wants it any more.
        generation: Generation,
    },
}

/// What the desktop has found out about a [`Query`].
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Finding {
    /// Nothing, or not in time.
    #[default]
    Nothing,
    /// The box shows an answer.
    Answer {
        /// What Dex says to it.
        say: String,
    },
    /// All of the text.
    Page {
        /// The text, which anybody can have written.
        text: Text,
    },
    /// The agent hears what the Mac plays from now on.
    Sound,
    /// It can't be done.
    Refused {
        /// Why, and what the user can do about it.
        message: String,
    },
}

/// What Dex can do on a desktop, and what the user lets it do.
///
/// All of this only helps the agent. What is allowed is up to the desktop.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Abilities {
    /// The names of the installed applications. The agent needs them to understand simple requests
    /// without its model, which never gets this list.
    pub apps: Vec<String>,
    /// The user lets Dex run commands. This keeps the model from trying in vain.
    pub commands: bool,
    /// The user wants no questions: Dex has full control. The model must not ask any either.
    pub free: bool,
    /// There is a box that can work something out: see [`Query::Answer`].
    pub answers: bool,
}

/// Which words are meant for Dex.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Attention {
    /// All of them.
    #[default]
    Everything,
    /// Those that follow its name. Until it falls, nothing stops and nothing shows. A few need no
    /// name, if they can only be about what Dex does meanwhile.
    Name,
    /// The same, but without exceptions: something else plays that can say those words as well.
    OnlyName,
    /// All of them, because Dex just did something and the user may have more to say. Falls back
    /// to [`Self::Name`] while others are talking as well.
    FollowUp,
}

/// A message from the desktop to the agent (`context` data channel).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientMessage {
    /// The user typed a request.
    Text {
        /// What they typed.
        text: String,
        /// Stamp for every action this request leads to.
        generation: Generation,
    },
    /// Someone started speaking.
    SpeechStarted {
        /// Stamp for every action this request leads to.
        generation: Generation,
        /// Whether that is meant for Dex. If it is, stop talking immediately.
        #[serde(default)]
        attention: Attention,
    },
    /// They have not said anything for a moment, and may be done.
    SpeechPaused,
    /// They were not, and go on.
    SpeechResumed,
    /// The user stopped speaking. The audio since [`Self::SpeechStarted`] is one request.
    SpeechEnded,
    /// The desktop changed.
    Context(DesktopContext),
    /// What can be done on this desktop. Sent at the start and whenever it changes.
    Abilities(Abilities),
    /// An action reached a final status.
    ActionResult {
        /// Which action.
        id: ActionId,
        /// What became of it.
        status: ActionStatus,
        /// What a command printed. Nobody but the model gets it.
        #[serde(default)]
        output: Option<Output>,
    },
    /// Something began to scroll by itself, or does it in another way. While it does, a word is
    /// enough to change it.
    Scrolls {
        /// What goes on. `None` if nothing does any more.
        motion: Option<Motion>,
    },
    /// What came of a [`AgentMessage::Query`].
    Found {
        /// Which one.
        id: ActionId,
        /// What it is.
        finding: Finding,
    },
    /// The desktop has stopped, as [`AgentMessage::Stop`] asked. What the user said after that may
    /// have the old stamp, and needs this one.
    Stopped {
        /// Stamp for everything after the stop.
        generation: Generation,
        /// What to do instead.
        then: Option<String>,
    },
    /// The user hit the kill switch. Abandon the current turn.
    Cancel,
}

/// A message from the agent to the desktop (`actions` and `transcript` data channels).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AgentMessage {
    /// The agent changed state.
    State {
        /// The new state.
        state: AgentState,
    },
    /// Live transcript.
    Caption(Caption),
    /// A command to run.
    Act {
        /// Identifier to use in [`ClientMessage::ActionResult`].
        id: ActionId,
        /// What to do.
        action: Action,
        /// The model had read what a command printed before it chose this. That text can say
        /// anything, so the desktop asks the user first, whatever the action is.
        #[serde(default)]
        after_output: bool,
        /// The stamp of the request behind it. The desktop drops the action if that
        /// request has been cancelled.
        generation: Generation,
        /// The display that the positions in the action are on: the one the model looked at.
        /// `None` if it looked at none, and then it is the one with the focused window.
        #[serde(default)]
        display: Option<DisplayId>,
    },
    /// A question to the desktop.
    Query {
        /// Identifier to use in [`ClientMessage::Found`].
        id: ActionId,
        /// What the agent wants to know.
        query: Query,
    },
    /// The agent need not hear any more of what the Mac plays.
    HeardEnough {
        /// The [`Query::Sound`] that this was for. Another one can have begun meanwhile.
        id: ActionId,
    },
    /// Something for the user to read, apart from what Dex says.
    Sheet {
        /// What is new of it.
        part: Sheet,
    },
    /// What the user has said so far.
    Hearing {
        /// The words up to now.
        text: String,
    },
    /// Tasks that wait until the current one is done. Sent whenever that changes.
    Queue {
        /// What the user asked for, the next one first.
        tasks: Vec<String>,
    },
    /// The user said something kind, and nothing else.
    Feeling {
        /// What it does to Dex.
        feeling: Feeling,
    },
    /// The user said to stop. The agent has dropped everything, and so must the desktop.
    Stop {
        /// What they want instead. Comes back with a new stamp, in [`ClientMessage::Stopped`].
        then: Option<String>,
        /// Stamp of the request to stop.
        generation: Generation,
    },
    /// The model's server asked for a pause, and the agent goes on after it.
    Waiting {
        /// Who asked for it.
        service: String,
        /// Length of the pause.
        seconds: u32,
    },
    /// The model has answered once.
    Used {
        /// See [`Event::Used`].
        tokens: Option<u32>,
    },
    /// The agent could not continue.
    Problem {
        /// What happened and what to do about it.
        message: String,
    },
}
