//! Following a task live: what the helper does and says while it works (`team.transcript`,
//! the `team.jobEvents` event) and messages the user sends it meanwhile (`team.addImage`,
//! `team.steer`). See `docs/delegation.md`.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::team::TeamJob;

/// Most events one `team.transcript` answer holds.
pub const MAX_TRANSCRIPT_PAGE: u32 = 1000;
/// Most images one message to a helper carries.
pub const MAX_STEER_IMAGES: usize = 5;
/// Largest image accepted by `team.addImage`, as given.
pub const MAX_STEER_IMAGE_BYTES: usize = 8 * 1024 * 1024;

/// Parameters of `team.transcript`. Without `after` or `before`, the latest events.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TeamTranscriptQuery {
    pub job: String,
    /// Events whose `seq` is greater, oldest first: what came since the client last heard.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional, type = "number"))]
    pub after: Option<u64>,
    /// The latest events whose `seq` is smaller: the page above what the client shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional, type = "number"))]
    pub before: Option<u64>,
    /// At most this many events; 400 by default, at most [`MAX_TRANSCRIPT_PAGE`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub limit: Option<u32>,
}

/// Result of `team.transcript`: a run of events in `seq` order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamTranscript {
    pub job: String,
    pub events: Vec<TeamJobEvent>,
    /// The `seq` the next event will get.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub next: u64,
    /// The oldest `seq` still kept; the ones before it were dropped to stay within the limit.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub first: u64,
    /// Kept events come before the first one here.
    pub has_earlier: bool,
    /// Events come after the last one here (the answer reached its size): ask with `after`.
    pub has_later: bool,
    pub input: TeamInput,
}

/// How a message from the user reaches the helper.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamInput {
    /// While it works, the helper reads messages as they come (Claude Code reading
    /// stream-json); otherwise a message waits for the run to end, or interrupts it.
    pub is_live: bool,
    /// A message can start another run once this one ended: the helper has a conversation to
    /// continue (or runs the task again) and the worktree is still there.
    pub can_continue: bool,
}

/// The `team.jobEvents` event: what a running task added to its transcript, at most a few
/// times a second. When `events` does not start right after the last `seq` the client has
/// (it fell behind, or the batch was too large to send), `team.transcript` with `after`
/// fills the gap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamJobEvents {
    pub job: String,
    pub events: Vec<TeamJobEvent>,
    /// The `seq` the next event will get.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub next: u64,
    pub input: TeamInput,
}

/// One thing that happened while a task ran, numbered from 1 for the whole task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamJobEvent {
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub seq: u64,
    pub at: Timestamp,
    pub item: TeamJobItem,
}

/// What a transcript event says. Every source (Claude Code's stream-json, Codex's, Gemini
/// CLI's and Antigravity CLI's events, a plain program's output) is read into these, with
/// tool names as Claude Code gives them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TeamJobItem {
    /// A run began: the helper's program started, or said which model and conversation.
    Started {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        session: Option<String>,
    },
    /// A message to the helper: the task, a reply, a message sent while it worked.
    Message {
        from: TeamSpeaker,
        text: String,
        #[serde(default)]
        images: Vec<TeamImage>,
        /// Names the message for the `delivery` events that follow it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        id: Option<String>,
    },
    /// What a message from the user reached.
    Delivery {
        id: String,
        state: TeamDeliveryState,
        /// Why it failed, in plain words.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        reason: Option<String>,
    },
    /// The helper's words, in Markdown. Pieces of one streamed message share `group`.
    Text {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        group: Option<String>,
        /// The tool call of the subagent that said it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        parent: Option<String>,
    },
    Thinking {
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        parent: Option<String>,
    },
    /// A tool call, by Claude Code's name for the tool (`Bash`, `Edit`, `mcp__x__y`), with
    /// its input as Claude Code's would be. Long strings in it are cut short.
    Tool {
        id: String,
        name: String,
        #[cfg_attr(feature = "ts", ts(type = "unknown"))]
        input: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        parent: Option<String>,
    },
    /// What a tool call gave back, cut to its start and end when long.
    ToolResult {
        id: String,
        output: String,
        #[serde(rename = "isError")]
        is_error: bool,
        /// Images it returned, which the transcript does not keep.
        #[serde(default, skip_serializing_if = "is_zero")]
        #[cfg_attr(feature = "ts", ts(as = "Option<u32>", optional))]
        images: u32,
    },
    /// The helper's task list as it now stands.
    Todos { items: Vec<TeamTodo> },
    /// Lines a program printed that are not events: all of a plain program's output.
    Output {
        stream: TeamOutputStream,
        text: String,
    },
    /// Something the helper's program reported on the side, such as a warning or an error.
    Notice {
        text: String,
        #[serde(rename = "isError")]
        is_error: bool,
    },
    /// A run's turn ended with the helper's last words.
    Finished {
        #[serde(rename = "isError")]
        is_error: bool,
        text: String,
        #[serde(
            rename = "durationMs",
            default,
            skip_serializing_if = "Option::is_none"
        )]
        #[cfg_attr(feature = "ts", ts(optional, type = "number"))]
        duration_ms: Option<u64>,
        #[serde(
            rename = "inputTokens",
            default,
            skip_serializing_if = "Option::is_none"
        )]
        #[cfg_attr(feature = "ts", ts(optional, type = "number"))]
        input_tokens: Option<u64>,
        #[serde(
            rename = "outputTokens",
            default,
            skip_serializing_if = "Option::is_none"
        )]
        #[cfg_attr(feature = "ts", ts(optional, type = "number"))]
        output_tokens: Option<u64>,
    },
}

fn is_zero(count: &u32) -> bool {
    *count == 0
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamSpeaker {
    /// The main account's Claude, through its team tools.
    Leader,
    /// The user, in the app.
    User,
    /// The helper, to the main account (its `message_main_account` tool).
    Helper,
    /// Claude Manager's automatic check (the project's 驗收指令), sending a task back; also
    /// Claude Manager itself handing out a task (integration, debugging, review) or accepting
    /// an integration task it verified.
    Check,
    /// The member of another engine that cross-reviewed the task, sending it back.
    Reviewer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamDeliveryState {
    /// Claude Manager holds it: until the helper's program starts, or until the run ends
    /// when the helper cannot read messages while it works.
    Queued,
    /// Written to the helper's program, which has not taken it yet.
    Sent,
    /// The helper took it.
    Delivered,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamOutputStream {
    Stdout,
    Stderr,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamTodo {
    pub content: String,
    pub status: TeamTodoStatus,
    /// What it says while the item is under way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub active_form: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamTodoStatus {
    Pending,
    InProgress,
    Completed,
}

/// An image in a message to the helper.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamImage {
    pub media_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub height: Option<u32>,
    /// A small PNG `data:` URL to show it with; `None` when it could not be made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub thumbnail: Option<String>,
}

/// Parameters of `team.addImage`: base64 of a PNG, JPEG, GIF or WebP image, at most
/// [`MAX_STEER_IMAGE_BYTES`] as given, for the next `team.steer` of that task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddTeamImage {
    pub job: String,
    pub data: String,
}

/// Result of `team.addImage`: the image, held for a while for `team.steer`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamImageAdded {
    pub id: String,
    pub image: TeamImage,
}

/// When a message reaches a helper that cannot read messages while it works.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamSteerWhen {
    /// Now: while it works when it reads messages, otherwise as the next run.
    #[default]
    Now,
    /// Once the run under way ends, as the next run.
    AfterRun,
    /// Pause the run when its current step ends, then continue with the message.
    Interrupt,
}

/// Parameters of `team.steer`: a message from the user to the helper, at any time. `message`
/// may be empty when there are images.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SteerTeamJob {
    pub job: String,
    pub message: String,
    /// Ids from `team.addImage` for this task.
    #[serde(default)]
    pub images: Vec<String>,
    #[serde(default)]
    pub when: TeamSteerWhen,
}

/// Result of `team.steer`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamSteered {
    /// The message's id in the transcript.
    pub id: String,
    pub state: TeamDeliveryState,
    pub job: TeamJob,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn events_read_as_tagged_items() {
        let event = TeamJobEvent {
            seq: 3,
            at: "2026-11-17T10:00:00Z".parse().unwrap(),
            item: TeamJobItem::ToolResult {
                id: "toolu_1".into(),
                output: "ok".into(),
                is_error: false,
                images: 0,
            },
        };
        let value = serde_json::to_value(&event).unwrap();
        assert_eq!(
            value,
            json!({"seq": 3, "at": "2026-11-17T10:00:00Z", "item": {"kind": "toolResult", "id": "toolu_1", "output": "ok", "isError": false}})
        );
        let back: TeamJobEvent = serde_json::from_value(value).unwrap();
        assert_eq!(back, event);
    }

    #[test]
    fn steering_defaults_to_now_without_images() {
        let steer: SteerTeamJob =
            serde_json::from_value(json!({"job": "t1", "message": "also fix the docs"})).unwrap();
        assert_eq!(steer.when, TeamSteerWhen::Now);
        assert!(steer.images.is_empty());
        let interrupt: SteerTeamJob = serde_json::from_value(
            json!({"job": "t1", "message": "", "images": ["i1"], "when": "interrupt"}),
        )
        .unwrap();
        assert_eq!(interrupt.when, TeamSteerWhen::Interrupt);
    }
}
