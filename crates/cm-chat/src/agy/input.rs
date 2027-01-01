//! What a conversation with `agy` is made of and fed with.

use cm_chat_proto::{ChatRef, ModelChoice, PermissionModeId, WorktreeChange};
use serde_json::Value;

use super::kept::AgySaid;
use crate::conversation::{
    OwnCard, PersonMessages, TimerId, ViewerCommand, ViewerDesktopCommand, WaitingMessage,
    WantedSwitch,
};

#[derive(Debug, Clone)]
pub struct AgyConfig {
    /// For a new or forked one, the stand-in the daemon made.
    pub chat: ChatRef,
    pub epoch: String,
    /// The tab's folder, as Linux names it.
    pub cwd: String,
    pub title: String,
    pub start: AgyStart,
    /// None for the mode every action is asked about in. `agy` is always told one: left to itself
    /// it may begin in one that asks nobody.
    pub mode: Option<PermissionModeId>,
    /// A `value` of its `model` option, such as `gemini-4-neon`.
    pub model: Option<String>,
    pub effort: Option<String>,
    pub person: PersonMessages,
    /// What the account's `agy` offered last, until this conversation's own tells.
    pub models: Vec<ModelChoice>,
    /// `mcpServers`, as ACP spells them: given each time the conversation is opened.
    pub servers: Vec<Value>,
    /// The names of those whose tools are there from the start, instead of once the model looks.
    pub eager_servers: Vec<String>,
    /// Goes along once, when the conversation is made: `agy` keeps it with that.
    pub instructions: Option<String>,
    /// This app's version, for `clientInfo`.
    pub app_version: String,
    /// What was kept of the conversation ([`super::AgyEffects::said`]), oldest first; for a fork,
    /// that of the one it is made from.
    pub said: Vec<AgySaid>,
}

/// A message that waits, whole, as the daemon keeps it for the next engine of its conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgyWaiting {
    pub message: WaitingMessage,
    /// The program was given it, and nobody heard an answer. It goes again only where the
    /// conversation's past does not have it.
    pub is_handed: bool,
    /// How often it went and the program was gone before anybody heard a word: it does not go
    /// for ever by itself.
    pub in_vain: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgyStart {
    New,
    Resume {
        session: String,
    },
    /// `agy` named it, and nobody heard a word of it: taken up like any other, and begun anew
    /// where it kept nothing of it.
    Unheard {
        session: String,
    },
    /// Up to, and without, the message whose `reference` is `before`; the whole of it without one.
    Fork {
        session: String,
        before: Option<String>,
    },
}

#[derive(Debug, Clone)]
pub enum AgyInput {
    /// One line of the program's standard output, read as JSON: its number, from 1 for each
    /// program. One that was read already changes nothing.
    Line {
        line: u64,
        value: Value,
    },
    Command(ViewerCommand),
    /// A `send` that goes into the turn that runs, for the model's next step.
    NextStep(ViewerCommand),
    Desktop(ViewerDesktopCommand),
    SwitchWhenIdle(WantedSwitch),
    Timer(TimerId),
    Fact(AgyFact),
    /// The daemon asks the person something itself, or says how that card stands now.
    OwnCard(OwnCard),
}

#[derive(Debug, Clone)]
pub enum AgyFact {
    /// A fresh `agy acp` runs, and nobody has said anything to it: the engine opens the
    /// conversation over it. Also after one that broke.
    RelayOpened,
    /// It ended, or was ended while nothing ran, and another one is started later: until then what
    /// is sent waits.
    RelayLost,
    /// The same, and it was given none of the lines since the conversation was last at rest:
    /// another program, such as one in a terminal, went on with that meanwhile. What this one was
    /// to be given goes to the next, behind what was said there.
    WrittenBeside,
    /// It ended, and no other one will be started for this engine.
    RelayExited,
    /// Somebody else is signed in since the program began, or with another key. The turn that runs
    /// goes on, and is given no more messages: they wait for the next one, which is for another
    /// program.
    AnotherSignIn,
    /// Before `RelayOpened`: another list of `mcpServers`, for this program and those after it.
    Servers(Vec<Value>),
    /// Before `RelayOpened`: whether the person switched this app's own plugin off, or the project
    /// leaves it out. Its tools are gone then, and nothing keeps the model from changing files
    /// while it plans.
    PluginOff(bool),
    AccountStopping,
    /// The conversation is being ended: the engine stops what runs, then asks `Close`.
    Closing,
    Title(String),
    /// Before `RelayOpened`: the conversation is in a worktree, whose row goes first.
    StartedInWorktree {
        path: String,
        change: WorktreeChange,
        name: String,
        branch: Option<String>,
    },
    /// An image of [`super::AgyRequest::SendWithImages`] cannot be read: nothing of it was
    /// written. In one word, as the relay says it: `gone`, `size`, `content`, `storage`.
    ImageFailed {
        image: String,
        reason: String,
    },
}
