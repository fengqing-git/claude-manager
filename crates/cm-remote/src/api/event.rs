use std::fmt;

use cm_chat_proto::{ChatEventBatch, InstanceId};
use serde::{Deserialize, Serialize};

use super::accounts::AccountsEvent;
use super::capability::PhoneCapabilities;
use super::chat::PanelChanges;
use super::codec::{self, EncodeError};
use super::computer::Account;
use super::crew::{CrewChange, CrewTaskEvents};
use super::list::ListChanges;
use super::listed::PhoneListEntry;
use super::terminal::TerminalEvent;
use crate::channel::{Body, SubscriptionId};

/// The stream every session has from its start, without asking.
pub const SESSION_STREAM: SubscriptionId = SubscriptionId(0);

/// The answer to `computer.watch`, also when it is sent again after a gap: events of
/// `subscription` follow from `sequence`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Watching {
    pub subscription: u64,
    pub sequence: u64,
}

impl Watching {
    pub fn subscription_id(&self) -> SubscriptionId {
        SubscriptionId(self.subscription)
    }
}

/// Events of the [`SESSION_STREAM`]. Each stands on its own, so a gap there needs no resync.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SessionEvent {
    /// The computer's last word before it ends the session.
    Parting { reason: PartingReason },
    /// The person at the computer changed this phone's switches; they apply at once.
    CapabilitiesChanged { capabilities: PhoneCapabilities },
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PartingReason {
    /// The computer is going to sleep.
    Asleep,
    /// Its person turned remote control off.
    RemoteOff,
    /// Its member account is signing out, which ends every pairing.
    SigningOut,
    /// This phone was removed from the computer, or asked to be forgotten.
    Removed,
    #[serde(other)]
    Unknown,
}

/// Events of the stream `computer.watch` opens. Each holds the whole of what changed.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ComputerEvent {
    Renamed {
        name: String,
    },
    /// An account was added or changed; a start's progress comes this way.
    AccountChanged {
        account: Account,
    },
    AccountRemoved {
        account: InstanceId,
    },
    /// An open conversation's entry in `chat.list`, whole.
    ChatListChanged {
        entry: PhoneListEntry,
    },
    /// Recent conversations changed: read the first page of `chat.list` again.
    RecentChanged,
    #[default]
    #[serde(other)]
    Unknown,
}

/// What a stream carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StreamKind {
    Session,
    Computer,
    /// `chat.open`'s: the chat contract's `chat.events` batches.
    Chat,
    /// `accounts.watch`'s.
    Accounts,
    /// `crew.watch`'s.
    Crew,
    /// `crew.followTask`'s.
    CrewTask,
    /// `list.watch`'s.
    List,
    /// `chat.watchPanel`'s.
    Panel,
    /// `chatTerminal.open`'s: one terminal's.
    ChatTerminal,
}

/// Its `Debug` output names only the stream, but for the session's own events.
#[derive(Clone, PartialEq, Eq)]
pub enum ApiEvent {
    Session(SessionEvent),
    Computer(ComputerEvent),
    Chat(ChatEventBatch),
    Accounts(AccountsEvent),
    Crew(CrewChange),
    CrewTask(CrewTaskEvents),
    List(ListChanges),
    Panel(PanelChanges),
    ChatTerminal(TerminalEvent),
}

impl fmt::Debug for ApiEvent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Session(event) => formatter.debug_tuple("Session").field(event).finish(),
            Self::Computer(_) => formatter.write_str("Computer(..)"),
            Self::Chat(_) => formatter.write_str("Chat(..)"),
            Self::Accounts(_) => formatter.write_str("Accounts(..)"),
            Self::Crew(_) => formatter.write_str("Crew(..)"),
            Self::CrewTask(_) => formatter.write_str("CrewTask(..)"),
            Self::List(_) => formatter.write_str("List(..)"),
            Self::Panel(_) => formatter.write_str("Panel(..)"),
            Self::ChatTerminal(_) => formatter.write_str("ChatTerminal(..)"),
        }
    }
}

impl ApiEvent {
    pub fn kind(&self) -> StreamKind {
        match self {
            Self::Session(_) => StreamKind::Session,
            Self::Computer(_) => StreamKind::Computer,
            Self::Chat(_) => StreamKind::Chat,
            Self::Accounts(_) => StreamKind::Accounts,
            Self::Crew(_) => StreamKind::Crew,
            Self::CrewTask(_) => StreamKind::CrewTask,
            Self::List(_) => StreamKind::List,
            Self::Panel(_) => StreamKind::Panel,
            Self::ChatTerminal(_) => StreamKind::ChatTerminal,
        }
    }

    pub fn encode(&self) -> Result<Body, EncodeError> {
        match self {
            Self::Session(event) => codec::encode(event),
            Self::Computer(event) => codec::encode(event),
            Self::Chat(batch) => codec::encode(batch),
            Self::Accounts(event) => codec::encode(event),
            Self::Crew(change) => codec::encode(change),
            Self::CrewTask(batch) => codec::encode(batch),
            Self::List(changes) => codec::encode(changes),
            Self::Panel(changes) => codec::encode(changes),
            Self::ChatTerminal(event) => codec::encode(event),
        }
    }

    /// Reads an event as the phone does: a kind it does not know becomes `Unknown`.
    pub fn decode(kind: StreamKind, body: &[u8]) -> Result<Self, serde_json::Error> {
        Ok(match kind {
            StreamKind::Session => Self::Session(serde_json::from_slice(body)?),
            StreamKind::Computer => Self::Computer(serde_json::from_slice(body)?),
            StreamKind::Chat => Self::Chat(serde_json::from_slice(body)?),
            StreamKind::Accounts => Self::Accounts(serde_json::from_slice(body)?),
            StreamKind::Crew => Self::Crew(serde_json::from_slice(body)?),
            StreamKind::CrewTask => Self::CrewTask(serde_json::from_slice(body)?),
            StreamKind::List => Self::List(serde_json::from_slice(body)?),
            StreamKind::Panel => Self::Panel(serde_json::from_slice(body)?),
            StreamKind::ChatTerminal => Self::ChatTerminal(serde_json::from_slice(body)?),
        })
    }
}
