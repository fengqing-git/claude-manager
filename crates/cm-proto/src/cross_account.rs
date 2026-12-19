//! Agreeing that between accounts of one organization the app goes on with a conversation
//! another of them started, as Claude Code offers, instead of asking (`docs/cross-account.md`).

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Parameters of `crossAccount.setConsent`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetCrossAccountConsent {
    /// The organization's id as Claude Code records it.
    pub organization: Uuid,
    /// `false` takes the consent back; it counts at once.
    pub agreed: bool,
}
