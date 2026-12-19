//! Claude Code's question whether to go on with a conversation another account started, when
//! the app leaves it to the person (`docs/cross-account.md`).

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Claude Code asks in its terminal whether to copy the conversation to the account it is
/// signed in as, and the app did not answer for the person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DesktopAccountDialog {
    /// Whom the conversation belongs to, as Claude Code names them, such as
    /// `alice@example.com (Acme)`; absent when it named nobody.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub started_as: Option<String>,
    /// Whom Claude Code is signed in as, as it names them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub signed_in_as: Option<String>,
    pub reason: AccountDialogReason,
    /// The organization of both accounts, for agreeing in Settings; only with `notAgreed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub organization: Option<Uuid>,
}

/// Why the app left Claude Code's question to the person.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum AccountDialogReason {
    /// Both accounts are of one organization, and the person has not agreed for it.
    NotAgreed,
    /// The accounts are of different organizations: the app never answers for them.
    OtherOrganization,
    /// The app began to answer, and the screen went otherwise than it knows: it stopped there.
    Stopped,
    /// The app could not tell whose the conversation is, or did not know the screen. Older
    /// viewers read reasons added later as this.
    #[serde(other)]
    Unknown,
}
