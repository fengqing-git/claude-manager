//! `chat.list` and the computer's `chatListChanged` as a phone reads them: the chat contract's
//! entry, whole and unchanged, and beside its fields one of this contract's own, `askedBy`, as a
//! row of `list.get` has it. A phone that does not know the field reads the entry as before.

use cm_chat_proto::ChatListEntry;
use serde::{Deserialize, Serialize};

use super::lenient::or_unknown;
use super::list::AskedBy;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneListEntry {
    #[serde(flatten)]
    pub listed: ChatListEntry,
    /// Who asks what its `need` says; none without one, nor from a computer that does not say.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "or_unknown"
    )]
    pub asked_by: Option<AskedBy>,
}

/// The chat contract's [`ChatListPage`](cm_chat_proto::ChatListPage), of these entries.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneListPage {
    /// All open conversations, never paged: the only ones that can need the person.
    #[serde(default)]
    pub live: Vec<PhoneListEntry>,
    /// By `updatedAt`, newest first.
    #[serde(default)]
    pub recent: Vec<PhoneListEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<String>,
}
