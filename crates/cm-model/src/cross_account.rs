//! Continuing a conversation another account of the same organization started, without the
//! person choosing each time (`docs/cross-account.md`): the organizations they agreed for.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Far more organizations than one person belongs to.
pub const MAX_CROSS_ACCOUNT_CONSENTS: usize = 100;

/// Between accounts of `organization`, the app copies a conversation to the account that goes
/// on with it, as Claude Code offers, instead of leaving the choice to the person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CrossAccountConsent {
    /// The organization's id as Claude Code records it (`organizationUuid`).
    pub organization: Uuid,
    pub agreed_at: Timestamp,
}
