//! What a conversation asks of the world after an input, as data: nothing here is performed.

use cm_chat_proto::{CannotSend, ChatCommandResult, ChatEvent, PermissionModeId, RequestError};

use super::Conversation;
use crate::wire::{BridgeCommand, Ready};

/// A timer's id, good until it goes off once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TimerId(pub u64);

#[derive(Debug)]
pub enum Request {
    /// One command line to the bridge.
    Bridge(BridgeCommand),
    /// Bytes to type into the terminal, as the person would.
    Type(String),
    /// Feed back [`super::Input::Timer`] with `timer` after this long.
    StartTimer { timer: TimerId, after_ms: u64 },
    /// Send the bridge the image `chat.addImage` stored under `image`, under that id:
    /// `{"type":"image","id":image,"ext":…,"data":…}`. Its `image_saved` or `image_failed` follows.
    SaveImage { image: String },
    /// The bridge is ready: start `claude` with what it said.
    StartClaude(Ready),
    /// Start `claude` again on the same conversation in `mode`: full access only comes with a
    /// launch.
    Relaunch { mode: PermissionModeId },
    /// The chat cannot follow this bridge: close it, and leave `claude` to its terminal.
    CloseBridge,
}

/// Why a viewer's command was turned away. Nothing in the conversation changed.
#[derive(Debug, thiserror::Error)]
pub enum CommandRefused {
    #[error(transparent)]
    Invalid(#[from] RequestError),
    #[error("the command is for another conversation")]
    OtherChat,
    #[error("the conversation has ended")]
    Ended,
    /// The CLI has not said `hello` yet: there is nothing to switch.
    #[error("the session is not ready yet")]
    NotReady,
    /// `busy`, with the reason a `send` would not be taken now.
    #[error("a send cannot be taken now")]
    Busy(CannotSend),
    /// Switches of the model, the effort and into or out of full access wait for an idle CLI.
    #[error("a turn is running")]
    Working,
    #[error("a switch of the same kind is under way")]
    Switching,
    #[error("there is no such card")]
    NoCard,
    #[error("the answer does not fit the card")]
    AnswerMismatch,
    #[error("the card can be answered on the desktop only")]
    DesktopOnly,
    #[error("there is no such message in the queue")]
    NoEntry,
    #[error("the session does not offer that")]
    NotOffered,
    /// No running background task of that id that the CLI knows by its own.
    #[error("there is no such task to stop")]
    NoTask,
    /// No menu of the CLI's own is known to hold the terminal's keys.
    #[error("no menu holds the terminal")]
    NoMenu,
    /// The mode is no longer the one the command was checked against.
    #[error("the mode changed since the command was checked")]
    ModeChanged,
    /// The card asks something else than it did when the answer was checked.
    #[error("the card changed since the answer was checked")]
    CardChanged,
    /// Nobody answered the card while the plugin's hook could wait: it moved to the terminal,
    /// where the CLI asks it now.
    #[error("the card moved to the terminal")]
    Expired,
}

pub type CommandOutcome = Result<ChatCommandResult, CommandRefused>;

/// What one input led to.
#[derive(Debug, Default)]
pub struct Effects {
    /// Appended to the log, numbered: what every viewer of this conversation is to get.
    pub events: Vec<ChatEvent>,
    pub requests: Vec<Request>,
    /// The answer to a [`super::Input::Command`].
    pub reply: Option<CommandOutcome>,
    /// The same `claude` went on as another conversation (`/clear`), whose log holds what
    /// happened since: inputs go to it from now on. This one's log ended with `Cleared`.
    pub successor: Option<Box<Conversation>>,
}

impl Effects {
    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
            && self.requests.is_empty()
            && self.reply.is_none()
            && self.successor.is_none()
    }
}
