//! What keeps an account's agent from a conversation, as a phone is told it, for the providers
//! without a block of their own ([`CodexBlock`](crate::CodexBlock) is Codex's).

use serde::{Deserialize, Serialize};

use crate::id::InstanceId;
use crate::provider::Provider;

/// Why no conversation with the account's `provider` starts until the person does something at the
/// computer. Only a phone given what [`Capability::of`](crate::Capability::of) says is told it. The
/// provider's own words stay on the computer: they may name the person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderBlock {
    pub account: InstanceId,
    pub provider: Provider,
    #[serde(default, deserialize_with = "crate::lenient::or_unknown")]
    pub problem: ProviderTrouble,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ProviderTrouble {
    /// The account does not have it, or it is not installed in its Linux, or could not be.
    NotInstalled,
    SignedOut,
    /// The sign-in is over: it needs a new one.
    SignInEnded,
    KeyRefused,
    QuotaReached,
    /// The provider switched it off for whoever is signed in.
    Suspended,
    SettingsBroken,
    /// The person has not said yet that it may work in this folder, which only the computer asks.
    FolderNotTrusted,
    /// Its program does not start, or stopped answering.
    Failed,
    #[default]
    #[serde(other)]
    Unknown,
}
