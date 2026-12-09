//! What the computer shows beside a conversation, as a phone reads and follows it: `chat.panel`
//! whole, `chat.watchPanel` for the parts that change, `chat.panelRefresh` to have one read
//! again. It all needs view.

use std::fmt;

use cm_chat_proto::ChatRef;
use serde::{Deserialize, Serialize};

use super::panel_parts::{
    PanelAnnouncements, PanelCardInput, PanelCommand, PanelContext, PanelEngine, PanelMcpServer,
    PanelModes, PanelOutcome, PanelPlanItem, PanelTask, PanelUltracode, PanelUsage,
};
use crate::redact::Length;

/// `chat.panel`: the panel of a conversation the phone may view, whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetChatPanel {
    pub chat: ChatRef,
}

/// What the computer's app shows beside a conversation: its plan, usage and context, MCP
/// servers, slash commands, the suggested next message, announcements, background tasks, fast
/// mode and the output style, Ultracode, whose sign-in it works with, and what the waiting
/// permission cards were given. At most a body
/// ([`MAX_BODY_BYTES`](crate::api::limits::MAX_BODY_BYTES)): the computer leaves the oldest
/// finished tasks and the card inputs out first, and says so with `isCut`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatPanel {
    pub chat: ChatRef,
    /// Counts up with each change; a `panel` event of a lower one is older than this.
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub plan: Vec<PanelPlanItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub usage: Option<PanelUsage>,
    /// Good until the next turn changes what the context holds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context: Option<PanelContext>,
    /// How the MCP servers last stood; absent until Claude Code has said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp_servers: Option<Vec<PanelMcpServer>>,
    #[serde(default)]
    pub commands: Vec<PanelCommand>,
    /// Claude Code's guess at the next message, on one line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub announcements: Option<PanelAnnouncements>,
    /// Oldest first.
    #[serde(default)]
    pub tasks: Vec<PanelTask>,
    #[serde(default)]
    pub modes: PanelModes,
    #[serde(default)]
    pub ultracode: PanelUltracode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<PanelEngine>,
    /// Of the permission cards still waiting, oldest first.
    #[serde(default)]
    pub cards: Vec<PanelCardInput>,
    /// Of the newest `chat.setting` and `chat.stopTask` requests, oldest first.
    #[serde(default)]
    pub outcomes: Vec<PanelOutcome>,
    /// Characters streamed in the running request, for an estimate of its tokens.
    #[serde(default)]
    pub stream_chars: u32,
    /// `/clear` ran and the conversation that goes on has no session id yet.
    #[serde(default)]
    pub is_clearing: bool,
    /// Something was left out to fit a body.
    #[serde(default)]
    pub is_cut: bool,
}

impl ChatPanel {
    /// An empty panel of `chat`, as before anything is known of it.
    pub fn empty(chat: ChatRef) -> Self {
        Self {
            chat,
            revision: 0,
            plan: Vec::new(),
            usage: None,
            context: None,
            mcp_servers: None,
            commands: Vec::new(),
            suggestion: None,
            announcements: None,
            tasks: Vec::new(),
            modes: PanelModes::default(),
            ultracode: PanelUltracode::default(),
            engine: None,
            cards: Vec::new(),
            outcomes: Vec::new(),
            stream_chars: 0,
            is_clearing: false,
            is_cut: false,
        }
    }

    /// Takes in one event of `chat.watchPanel`. False when the phone must read `chat.panel`
    /// again: the event says so, or it is of a part this version does not know. An event of
    /// another conversation, or older than what the panel holds, changes nothing.
    pub fn apply(&mut self, changes: PanelChanges) -> bool {
        if changes.chat != self.chat || changes.revision <= self.revision {
            return true;
        }
        for part in changes.parts {
            match part {
                PanelPart::Plan { plan } => self.plan = plan,
                PanelPart::Usage { usage } => self.usage = usage,
                PanelPart::Context { context } => self.context = context,
                PanelPart::Mcp { servers } => self.mcp_servers = servers,
                PanelPart::Commands { commands } => self.commands = commands,
                PanelPart::Suggestion { suggestion } => self.suggestion = suggestion,
                PanelPart::Announcements { announcements } => self.announcements = announcements,
                PanelPart::Tasks { tasks } => self.tasks = tasks,
                PanelPart::Modes { modes } => self.modes = modes,
                PanelPart::Ultracode { ultracode } => self.ultracode = ultracode,
                PanelPart::Engine { engine } => self.engine = engine,
                PanelPart::Cards { cards } => self.cards = cards,
                PanelPart::Outcomes { outcomes } => self.outcomes = outcomes,
                PanelPart::Activity {
                    stream_chars,
                    is_clearing,
                } => {
                    self.stream_chars = stream_chars;
                    self.is_clearing = is_clearing;
                }
                PanelPart::Reload | PanelPart::Unknown => return false,
            }
        }
        self.revision = changes.revision;
        true
    }
}

impl fmt::Debug for ChatPanel {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ChatPanel")
            .field("chat", &self.chat)
            .field("revision", &self.revision)
            .field("plan", &self.plan.len())
            .field("commands", &self.commands.len())
            .field("tasks", &self.tasks)
            .field("cards", &self.cards.len())
            .field("is_cut", &self.is_cut)
            .finish_non_exhaustive()
    }
}

/// `chat.watchPanel`: follow one conversation's panel from now on. One stream a session: asking
/// again, after a gap or for another conversation, keeps the subscription and follows the one
/// asked for; read `chat.panel` then. Changes go out at most once a second
/// ([`PANEL_EVENT_INTERVAL`](crate::api::limits::PANEL_EVENT_INTERVAL)), merged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WatchChatPanel {
    pub chat: ChatRef,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnwatchChatPanel {}

/// One event of `chat.watchPanel`: the parts that changed together, each whole, bringing the
/// panel to `revision`. At most [`PANEL_EVENT_BYTES`](crate::api::limits::PANEL_EVENT_BYTES):
/// what would not fit goes out as `reload`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PanelChanges {
    pub chat: ChatRef,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub parts: Vec<PanelPart>,
}

impl fmt::Debug for PanelChanges {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PanelChanges")
            .field("chat", &self.chat)
            .field("revision", &self.revision)
            .field("parts", &self.parts)
            .finish()
    }
}

/// One part of the panel, whole.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(
    tag = "part",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum PanelPart {
    Plan {
        #[serde(default)]
        plan: Vec<PanelPlanItem>,
    },
    Usage {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        usage: Option<PanelUsage>,
    },
    Context {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        context: Option<PanelContext>,
    },
    Mcp {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        servers: Option<Vec<PanelMcpServer>>,
    },
    Commands {
        #[serde(default)]
        commands: Vec<PanelCommand>,
    },
    Suggestion {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        suggestion: Option<String>,
    },
    Announcements {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        announcements: Option<PanelAnnouncements>,
    },
    Tasks {
        #[serde(default)]
        tasks: Vec<PanelTask>,
    },
    Modes {
        #[serde(default)]
        modes: PanelModes,
    },
    Ultracode {
        #[serde(default)]
        ultracode: PanelUltracode,
    },
    Engine {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        engine: Option<PanelEngine>,
    },
    Cards {
        #[serde(default)]
        cards: Vec<PanelCardInput>,
    },
    Outcomes {
        #[serde(default)]
        outcomes: Vec<PanelOutcome>,
    },
    /// `streamChars` and `isClearing`.
    Activity {
        #[serde(default)]
        stream_chars: u32,
        #[serde(default)]
        is_clearing: bool,
    },
    /// Too much changed to say, or the phone fell behind: read `chat.panel` again.
    Reload,
    #[default]
    #[serde(other)]
    Unknown,
}

impl fmt::Debug for PanelPart {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Plan { .. } => "Plan",
            Self::Usage { .. } => "Usage",
            Self::Context { .. } => "Context",
            Self::Mcp { .. } => "Mcp",
            Self::Commands { .. } => "Commands",
            Self::Suggestion { suggestion } => {
                let length = suggestion.as_ref().map(|text| Length(text.len()));
                return formatter.debug_tuple("Suggestion").field(&length).finish();
            }
            Self::Announcements { .. } => "Announcements",
            Self::Tasks { .. } => "Tasks",
            Self::Modes { .. } => "Modes",
            Self::Ultracode { .. } => "Ultracode",
            Self::Engine { .. } => "Engine",
            Self::Cards { .. } => "Cards",
            Self::Outcomes { .. } => "Outcomes",
            Self::Activity { .. } => "Activity",
            Self::Reload => "Reload",
            Self::Unknown => "Unknown",
        };
        formatter.write_str(name)
    }
}

/// `chat.panelRefresh`: have the conversation say one part of its panel again, as the
/// computer's app does when it shows that part. The new part comes on `chat.watchPanel`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RefreshChatPanel {
    pub chat: ChatRef,
    pub part: PanelRefreshPart,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PanelRefreshPart {
    Usage,
    Context,
    Mcp,
    Commands,
    Modes,
}
