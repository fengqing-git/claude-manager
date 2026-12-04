//! Projects with their member cards and handbook, and what changes them. A folder is named by
//! the computer's own id alone, as in `folder.list`: no request carries a path.

use std::fmt;

use cm_chat_proto::{EngineId, ImageType, InstanceId, Timestamp};
use serde::{Deserialize, Serialize};

use super::words::{CrewActor, CrewColor, CrewIcon};
use super::worker::CrewWorkerRef;
use crate::api::lenient::or_unknown;
use crate::redact::Length;

/// A folder of the computer. The phone names it back by `id` alone: never by a path.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewFolder {
    /// 1–64 of `[A-Za-z0-9_-]`, the computer's own name for it.
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// Where it is, to show: `~/Developer`.
    #[serde(default)]
    pub location: String,
}

/// One project, whole: what every change of it answers, and its event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewProject {
    pub id: String,
    /// The person's own name for it; without one it is called after its first folder, else after
    /// `from_account`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The account whose old 協作 it came from, and that account's name while it is there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_account: Option<InstanceId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_account_name: Option<String>,
    /// Goals start in the first.
    #[serde(default)]
    pub folders: Vec<CrewFolder>,
    /// In the person's order, leads first.
    #[serde(default)]
    pub members: Vec<CrewMember>,
    #[serde(default)]
    pub capacities: Vec<CrewCapacity>,
    /// 合併前問我: 監工 asks before it lands a goal on the work branch.
    #[serde(default)]
    pub ask_before_landing: bool,
    /// When 監工 last changed the handbook, until the person writes it again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handbook_changed_at: Option<Timestamp>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// One member card: a duty and who does it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewMember {
    pub id: String,
    /// The duty, such as 前端; unique in the project regardless of case.
    #[serde(default)]
    pub name: String,
    #[serde(default, deserialize_with = "or_unknown")]
    pub avatar: CrewAvatar,
    #[serde(default, deserialize_with = "or_unknown")]
    pub worker: CrewWorkerRef,
    /// The account's or agent's own name.
    #[serde(default)]
    pub worker_name: String,
    #[serde(default)]
    pub is_lead: bool,
    /// `None`: the worker's own default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<String>,
    /// Tasks (for a lead: goals) at once.
    #[serde(default)]
    pub seats: u32,
    /// What 監工 should know about it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// An account: whose sign-in it works with; `None` follows the account's setting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<EngineId>,
    /// The person holds it: it starts nothing.
    #[serde(default)]
    pub is_held: bool,
}

/// How a member looks.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CrewAvatar {
    Icon {
        #[serde(default, deserialize_with = "or_unknown")]
        icon: CrewIcon,
        #[serde(default, deserialize_with = "or_unknown")]
        color: CrewColor,
    },
    /// One or two characters.
    Text {
        #[serde(default)]
        text: String,
        #[serde(default, deserialize_with = "or_unknown")]
        color: CrewColor,
    },
    /// A picture: `crew.memberImage` fetches it once per version.
    Image {
        #[serde(default)]
        version: String,
    },
    /// A kind a newer computer added.
    #[default]
    #[serde(other)]
    Unknown,
}

impl CrewAvatar {
    /// Whether this version knows all of it.
    pub(crate) fn is_known(&self) -> bool {
        match self {
            Self::Icon { icon, color } => {
                *icon != CrewIcon::Unknown && *color != CrewColor::Unknown
            }
            Self::Text { color, .. } => *color != CrewColor::Unknown,
            Self::Image { .. } => true,
            Self::Unknown => false,
        }
    }
}

/// How many tasks that need one scarce thing run at once (「建置 3」).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewCapacity {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub limit: u32,
}

/// A [`CrewCapacity`] as a phone writes it, read strictly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewCrewCapacity {
    pub name: String,
    pub limit: u32,
}

/// A member card as a lineup says it. A phone writes one as [`NewCrewMember`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewMemberDraft {
    #[serde(default)]
    pub name: String,
    #[serde(default, deserialize_with = "or_unknown")]
    pub worker: CrewWorkerRef,
    /// Absent: an icon that fits the name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<CrewAvatar>,
    #[serde(default)]
    pub is_lead: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<String>,
    /// Absent: 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seats: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub engine: Option<EngineId>,
}

/// A member card as a phone writes it, read strictly. Build it from a [`CrewMemberDraft`] with
/// `from`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewCrewMember {
    pub name: String,
    #[serde(deserialize_with = "super::strict::worker")]
    pub worker: CrewWorkerRef,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "super::strict::avatar"
    )]
    pub avatar: Option<CrewAvatar>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_lead: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tier: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seats: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "super::words::known_if_given"
    )]
    pub engine: Option<EngineId>,
}

impl From<CrewMemberDraft> for NewCrewMember {
    fn from(draft: CrewMemberDraft) -> Self {
        Self {
            name: draft.name,
            worker: draft.worker,
            avatar: draft.avatar.filter(CrewAvatar::is_known),
            is_lead: draft.is_lead,
            model: draft.model,
            effort: draft.effort,
            tier: draft.tier,
            seats: draft.seats,
            note: draft.note,
            engine: draft.engine.filter(|engine| *engine != EngineId::Unknown),
        }
    }
}

/// `crew.folders`: the folders a project may have.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListCrewFolders {}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewFolders {
    /// At most [`MAX_FOLDERS`](crate::api::limits::MAX_FOLDERS).
    #[serde(default)]
    pub folders: Vec<CrewFolder>,
}

/// `crew.createProject`. The same `key` again answers as the first time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CreateCrewProject {
    pub key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// [`CrewFolder::id`]s from `crew.folders`.
    pub folders: Vec<String>,
    /// The account of the first lead card.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead: Option<InstanceId>,
}

/// `crew.updateProject`: what is given replaces what the project had; an empty `name` clears it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateCrewProject {
    pub project: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// [`CrewFolder::id`]s, from `crew.folders` or the project's own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folders: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capacities: Option<Vec<NewCrewCapacity>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask_before_landing: Option<bool>,
}

/// `crew.deleteProject`: its goals, tasks and lineups go; folders and branches stay. The phone
/// asks the person first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeleteCrewProject {
    pub project: String,
}

/// `crew.addMember`. The same `key` again answers as the first time.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddCrewMember {
    pub key: String,
    pub project: String,
    pub member: NewCrewMember,
}

/// `crew.updateMember`: the card as `member` says, whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateCrewMember {
    pub project: String,
    pub id: String,
    pub member: NewCrewMember,
}

/// `crew.removeMember`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RemoveCrewMember {
    pub project: String,
    pub member: String,
}

/// `crew.moveMember`: a card goes before `before`, or last; leads stay ahead of the others.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MoveCrewMember {
    pub project: String,
    pub member: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
}

/// `crew.holdMember`. Holding needs the switch to send; letting it go on, full access too.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct HoldCrewMember {
    pub project: String,
    pub member: String,
    pub is_held: bool,
}

/// `crew.setMemberImage`: a whole upload begun for this member (`crew.beginImage`), every part
/// of it sent; without `upload` the picture is taken off.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetCrewMemberImage {
    pub project: String,
    pub member: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upload: Option<String>,
    /// The square to keep, in the picture's own pixels; absent: the largest centered one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<CrewCrop>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewCrop {
    pub x: u32,
    pub y: u32,
    pub size: u32,
}

/// `crew.memberImage`: a member's picture, small, unless the phone already has its version. The
/// answer is [`AccountAvatar`](crate::api::AccountAvatar).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewMemberImageQuery {
    pub project: String,
    pub member: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

/// `crew.handbook`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GetCrewHandbook {
    pub project: String,
}

/// What 監工 should know each time it takes a goal of the project up. `Debug` leaves the text
/// out.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewHandbook {
    pub project: String,
    #[serde(default)]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<CrewActor>,
    /// What it said before leads changed it, until the person writes it: the way back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
}

impl fmt::Debug for CrewHandbook {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CrewHandbook")
            .field("project", &self.project)
            .field("text", &Length(self.text.len()))
            .finish_non_exhaustive()
    }
}

/// `crew.setHandbook`. `Debug` leaves the text out.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetCrewHandbook {
    pub project: String,
    pub text: String,
}

impl fmt::Debug for SetCrewHandbook {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SetCrewHandbook")
            .field("project", &self.project)
            .field("text", &Length(self.text.len()))
            .finish()
    }
}

/// `crew.giveFolder`: lets an account that is a member of the project change the whole shared
/// folder around the project's ([`CrewWiderFolder`](super::CrewWiderFolder)), as the phone
/// showed the person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GiveCrewFolder {
    pub project: String,
    /// [`CrewFolder::id`] of the wider folder.
    pub folder: String,
    pub account: InstanceId,
}

/// Whose picture an upload is.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum CrewImageFor {
    /// For the first message of a goal the project gets.
    Project { project: String },
    /// For a message to a goal.
    Goal { goal: String },
    /// For a message to a task.
    Task { task: String },
    /// A member card's picture: `crew.setMemberImage` takes the upload itself.
    Member { project: String, member: String },
}

/// `crew.beginImage`: an image for 協作, up to
/// [`MAX_IMAGE_BYTES`](crate::api::limits::MAX_IMAGE_BYTES). Its parts go up with `image.part`,
/// and `image.cancel` gives it up, as any upload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BeginCrewImage {
    #[serde(rename = "for")]
    pub owner: CrewImageFor,
    pub media_type: ImageType,
    pub bytes: u32,
}

/// `crew.finishImage`: every part is there; the id goes with the next message to the owner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FinishCrewImage {
    pub upload: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewImageAdded {
    /// Good for 30 minutes, for one message.
    pub id: String,
}
