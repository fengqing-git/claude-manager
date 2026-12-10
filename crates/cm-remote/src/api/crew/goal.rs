//! Goals: each one 駕駛員 conversation with its branch and its tasks.

use std::fmt;

use cm_chat_proto::{ChatRef, InstanceId, Timestamp};
use serde::{Deserialize, Serialize};

use super::inbox::CrewAsk;
use super::project::CrewFolder;
use super::words::{
    CrewActor, CrewGoalDelayReason, CrewGoalNeed, CrewGoalState, CrewGoalWaitReason,
    CrewGoalWaitWhy, CrewHandoverCause, CrewLandingProblem, CrewLandingState, CrewShortage,
};
use super::worker::CrewWorkerName;
use crate::api::lenient::or_unknown;
use crate::redact::Length;

/// One goal, whole, and its event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewGoal {
    pub id: String,
    pub project: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub folder: CrewFolder,
    #[serde(default, deserialize_with = "or_unknown")]
    pub state: CrewGoalState,
    /// With `waiting`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<CrewGoalWaiting>,
    /// What the goal itself waits for the person to do; its tasks' needs are in `counts`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub need: Option<CrewGoalNeed>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead: Option<CrewWorkerName>,
    /// What an answer of its lead waits for just now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delay: Option<CrewGoalDelay>,
    /// What the person said to it that is in no conversation yet, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub waiting_messages: Vec<CrewWaitingMessage>,
    /// The person stopped it, and news of its tasks waits until they speak, open it or start
    /// something in it.
    #[serde(default)]
    pub news_waits: bool,
    /// Its 駕駛員's conversation, for `chat.open`: the running one, else the last one's record.
    /// Absent while there is none. Speak to 駕駛員 with `crew.sendGoal` only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chat: Option<ChatRef>,
    /// The conversation in `chat` runs now; otherwise it is read from its record.
    #[serde(default)]
    pub is_chat_live: bool,
    /// A menu of Claude Code's own has held the terminal since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub menu_since: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lead_changes: Vec<CrewLeadChange>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub landing: Option<CrewLanding>,
    #[serde(default)]
    pub counts: CrewCounts,
    #[serde(default)]
    pub is_archived: bool,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    /// `crew2`: what it asks the person without blocking its 駕駛員, oldest first; at most
    /// [`MAX_CREW_ASKS`](crate::api::limits::MAX_CREW_ASKS). Answer with `crew.answerAsk`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asks: Vec<CrewAsk>,
    /// `crew2`: a question card has waited in its 駕駛員's conversation since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card_since: Option<Timestamp>,
    /// `crew2`: its conversation's record, once that is large enough to say so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub record: Option<CrewRecordSize>,
}

/// How large the record of a goal's conversation is. Claude Code reads all of it as it takes the
/// conversation up again: past `limit` 駕駛員 goes on in a new one, and the earlier record is kept;
/// the person may have that happen sooner (`crew.openGoalAnew`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewRecordSize {
    #[serde(default)]
    pub bytes: u64,
    #[serde(default)]
    pub limit: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewGoalWaiting {
    #[serde(default, deserialize_with = "or_unknown")]
    pub reason: CrewGoalWaitReason,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker: Option<CrewWorkerName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<Timestamp>,
    /// In plain words, when the reason alone does not say; without paths or addresses. English:
    /// shown only when `why` is none this version words.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// What `detail` says, for the phone to word; an older computer says none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<CrewGoalWaitWhy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub short: Option<CrewShortage>,
    /// What the person would have to give a lead that could take it then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wider: Option<CrewWiderFolder>,
}

/// A shared folder around the project's, which an account gets only from the person
/// (`crew.giveFolder`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewWiderFolder {
    pub folder: CrewFolder,
    pub account: InstanceId,
    /// The account's name.
    #[serde(default)]
    pub name: String,
}

/// A message of the person's that waits for a lead to take the goal up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewWaitingMessage {
    /// The key it was sent with; `first` for the goal's first message.
    pub key: String,
    /// Its start.
    #[serde(default)]
    pub text: String,
    /// How many pictures it has.
    #[serde(default)]
    pub images: u32,
    pub at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewGoalDelay {
    #[serde(default, deserialize_with = "or_unknown")]
    pub reason: CrewGoalDelayReason,
    pub since: Timestamp,
    /// The lead that starts, or with `handover` the one it leaves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker: Option<CrewWorkerName>,
    /// With `handover`: why, as the nearest an older phone knows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<CrewHandoverCause>,
    /// `crew2`: why, as the computer has it (`record_too_large` and `started_anew` too).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actual_cause: Option<CrewHandoverCause>,
}

/// The goal moved from one lead to the next.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewLeadChange {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<CrewWorkerName>,
    #[serde(default)]
    pub to: CrewWorkerName,
    /// As the nearest an older phone knows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cause: Option<CrewHandoverCause>,
    /// `crew2`: as the computer has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actual_cause: Option<CrewHandoverCause>,
    /// The new lead could not take up the conversation and started a new one from a brief.
    #[serde(default)]
    pub context_lost: bool,
    pub at: Timestamp,
}

/// How a goal's branch gets to the branch its folder is on.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewLanding {
    #[serde(default, deserialize_with = "or_unknown")]
    pub state: CrewLandingState,
    /// The work branch.
    #[serde(default)]
    pub into: String,
    /// Commits of the goal's branch the work branch lacks.
    #[serde(default)]
    pub ahead: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<CrewActor>,
    /// With `blocked`: why, and the files in the way (relative to the repository, at most 20).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<CrewLandingProblem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
}

/// A goal's tasks by what they need.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewCounts {
    /// Wait for the person.
    #[serde(default)]
    pub needs_you: u32,
    #[serde(default)]
    pub working: u32,
    #[serde(default)]
    pub waiting: u32,
    /// `stopped`, or `done` and not merged or closed yet: 駕駛員's to handle.
    #[serde(default)]
    pub for_lead: u32,
    #[serde(default)]
    pub closed: u32,
    /// `crew3`: what finished work came to ([`CrewTaskResult`](super::CrewTaskResult)):
    /// `landed` and `unmerged` are closed ones, `unlanded` open ones that are done or handed in,
    /// and closed ones merged into the goal's branch only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub landed: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unlanded: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unmerged: Option<u32>,
}

/// `crew.goals`: a project's goals, newest first, archived ones too.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewGoalsQuery {
    pub project: String,
    /// Only those archived, or only those not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_archived: Option<bool>,
    /// The `next` of the page before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// At most [`CREW_GOALS_PAGE`](crate::api::limits::CREW_GOALS_PAGE), the default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewGoalPage {
    #[serde(default)]
    pub goals: Vec<CrewGoal>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

/// `crew.goal`: one goal as it is now, such as the one a notification names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetCrewGoal {
    pub goal: String,
}

/// `crew.startGoal`. `text` may be empty with pictures. The same `key` again answers as the
/// first time. `Debug` leaves the text out.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StartCrewGoal {
    pub key: String,
    pub project: String,
    pub text: String,
    /// Ids from `crew.finishImage`, added for the project.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
    /// One of the project's folders, by its id; absent: the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// The lead card to run it; absent: the first that can.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead: Option<String>,
}

impl fmt::Debug for StartCrewGoal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StartCrewGoal")
            .field("project", &self.project)
            .field("text", &Length(self.text.len()))
            .field("images", &self.images.len())
            .finish_non_exhaustive()
    }
}

/// `crew.openGoal`: take it up again now (a lead starts for what waits), as when the person
/// opens it at the computer. Only looking at a goal needs no call of this.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenCrewGoal {
    pub goal: String,
}

/// `crew.sendGoal`: a message for the goal's 駕駛員, whether its conversation runs or not. `text`
/// may be empty with pictures. The same `key` again does nothing. `Debug` leaves the text out.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SendCrewGoal {
    pub goal: String,
    pub key: String,
    pub text: String,
    /// Ids from `crew.finishImage`, added for the goal.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<String>,
}

impl fmt::Debug for SendCrewGoal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SendCrewGoal")
            .field("goal", &self.goal)
            .field("text", &Length(self.text.len()))
            .field("images", &self.images.len())
            .finish_non_exhaustive()
    }
}

/// `crew.updateGoal`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateCrewGoal {
    pub goal: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Archiving ends its conversation after the turn under way; its tasks go on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_archived: Option<bool>,
}

/// `crew.stopGoal`: interrupts 駕駛員 and stops every task of the goal that works or waits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StopCrewGoal {
    pub goal: String,
}

/// `crew.landGoal`: the goal's branch goes into the work branch; nothing is pushed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LandCrewGoal {
    pub goal: String,
}
