//! What an agent on the computer did and said on a task, as far as a phone is shown it: the same
//! as of a chat's tools and thinking, a tool's one line and whether it went well, never what it
//! was given or gave back, nor what the agent thought.

use cm_chat_proto::{Timestamp, ToolCategory};
use serde::{Deserialize, Serialize};

use super::task::CrewText;
use super::words::{CrewDeliveryState, CrewOutputStream, CrewTodoStatus, CrewTranscriptSpeaker};
use crate::api::lenient::or_unknown;
use crate::channel::SubscriptionId;

/// `crew.transcript`. Without `after` or `before`, the latest events.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewTranscriptQuery {
    pub task: String,
    /// Events whose `seq` is greater, oldest first: what came since the phone last heard.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
    /// The latest events whose `seq` is smaller: the page above what the phone shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<u64>,
    /// At most [`CREW_TRANSCRIPT_PAGE`](crate::api::limits::CREW_TRANSCRIPT_PAGE), the default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// A run of events in `seq` order, as many as fit. Numbers may be missing between them: what a
/// phone is not shown. `next` and `after`/`before` count all.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewTranscript {
    pub task: String,
    #[serde(default)]
    pub events: Vec<CrewTranscriptEvent>,
    /// The page covers these numbers, from the first to before the last: ask `before` the first
    /// for the page above, `after` the last less one for the page below.
    #[serde(default)]
    pub from: u64,
    #[serde(default)]
    pub to: u64,
    /// The `seq` the next event will get.
    #[serde(default)]
    pub next: u64,
    /// Kept events come before this page.
    #[serde(default)]
    pub has_earlier: bool,
    /// Events come after this page: ask with `after`.
    #[serde(default)]
    pub has_later: bool,
}

/// `crew.followTask`: the task's new events as they come, until `crew.unfollowTask`. Asking
/// again, as after a gap, keeps the subscription: then read `crew.transcript` with `after`. At
/// most [`MAX_FOLLOWED_TASKS`](crate::api::limits::MAX_FOLLOWED_TASKS) at once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FollowCrewTask {
    pub task: String,
}

/// `crew.unfollowTask`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UnfollowCrewTask {
    pub task: String,
}

/// What a task added to its transcript. When `from` is not where the phone stands (it fell
/// behind, or the batch was too large and went out empty), `crew.transcript` with `after` fills
/// the gap.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewTaskEvents {
    pub task: String,
    #[serde(default)]
    pub events: Vec<CrewTranscriptEvent>,
    /// The batch covers these numbers, from the first to before the last.
    #[serde(default)]
    pub from: u64,
    #[serde(default)]
    pub to: u64,
}

impl CrewTaskEvents {
    /// The batch without its events, for a phone to fetch.
    pub(crate) fn emptied(&self) -> Self {
        Self {
            task: self.task.clone(),
            events: Vec::new(),
            from: self.to,
            to: self.to,
        }
    }
}

/// One thing that happened while a task ran, numbered from 1 for the whole task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewTranscriptEvent {
    pub seq: u64,
    pub at: Timestamp,
    #[serde(default, deserialize_with = "or_unknown")]
    pub item: CrewTranscriptItem,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum CrewTranscriptItem {
    /// A run began.
    Started {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        model: Option<String>,
    },
    /// A message to the agent.
    Message {
        #[serde(default, deserialize_with = "or_unknown")]
        from: CrewTranscriptSpeaker,
        #[serde(default)]
        text: CrewText,
        /// How many images it has.
        #[serde(default)]
        images: u32,
        /// Names the message for the `delivery` events that follow it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<String>,
    },
    /// What a message from the person reached.
    Delivery {
        #[serde(default)]
        id: String,
        #[serde(default, deserialize_with = "or_unknown")]
        state: CrewDeliveryState,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    /// The agent's words, in Markdown. Pieces of one streamed message share `group`.
    Text {
        #[serde(default)]
        text: CrewText,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        group: Option<String>,
        /// The tool call of the subagent that said it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent: Option<String>,
    },
    /// It thought for a while.
    Thinking {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent: Option<String>,
    },
    /// A tool call, by Claude Code's name for the tool.
    Tool {
        #[serde(default)]
        id: String,
        #[serde(default)]
        name: String,
        #[serde(default = "unknown_category")]
        category: ToolCategory,
        /// What it acts on in one line: a command, a file name, a host.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        target: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent: Option<String>,
    },
    /// A tool call ended.
    ToolResult {
        #[serde(default)]
        id: String,
        #[serde(default)]
        is_error: bool,
    },
    /// The agent's task list as it now stands.
    Todos {
        #[serde(default)]
        items: Vec<CrewTodo>,
    },
    /// Lines a program printed that are not events: all of a plain program's output.
    Output {
        #[serde(default, deserialize_with = "or_unknown")]
        stream: CrewOutputStream,
        #[serde(default)]
        text: CrewText,
    },
    /// Something its program reported on the side, such as a warning or an error.
    Notice {
        #[serde(default)]
        text: CrewText,
        #[serde(default)]
        is_error: bool,
    },
    /// A run's turn ended with the agent's last words.
    Finished {
        #[serde(default)]
        is_error: bool,
        #[serde(default)]
        text: CrewText,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        duration_ms: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        input_tokens: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        output_tokens: Option<u64>,
    },
    /// A kind a newer computer added.
    #[default]
    #[serde(other)]
    Unknown,
}

fn unknown_category() -> ToolCategory {
    ToolCategory::Unknown
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewTodo {
    #[serde(default)]
    pub content: String,
    #[serde(default, deserialize_with = "or_unknown")]
    pub status: CrewTodoStatus,
    /// What it says while the item is under way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active_form: Option<String>,
}

/// The answer to `crew.followTask`: events of `subscription` follow from `sequence`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewFollowing {
    pub subscription: u64,
    pub sequence: u64,
}

impl CrewFollowing {
    pub fn subscription_id(&self) -> SubscriptionId {
        SubscriptionId(self.subscription)
    }
}
