//! Pictures for 協作: of a member card, and those that go with a message.

use cm_chat_proto::ImageType;
use serde::{Deserialize, Serialize};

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
