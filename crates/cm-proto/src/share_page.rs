//! Static pages the Claude in an account's Linux published to the share server with the
//! built-in `cm-pages` tool, as the signed-in person manages them (`docs/share-pages.md`).

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// One published page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SharePage {
    /// The server's id for it.
    pub id: String,
    /// The link to share, such as `https://cmc.moe/k3v9q2m7x1ab`.
    pub url: String,
    pub title: String,
    /// Turned off by the person or their Claude; the link shows that it was turned off.
    pub enabled: bool,
    /// Staff turned it off; only they can turn it back on.
    pub locked: bool,
    pub status: SharePageStatus,
    /// When the link stops working by itself; `None` for never.
    pub expires_at: Option<Timestamp>,
    pub created_at: Timestamp,
    /// When its content or title last changed.
    pub updated_at: Timestamp,
    /// Bytes its files take on the server.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub bytes: u64,
    pub files: u32,
    /// The name of the account whose Claude published it, when known.
    pub account: Option<String>,
}

/// What a visitor of the link sees.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum SharePageStatus {
    /// The page.
    Active,
    /// A note that the page was turned off.
    Disabled,
    /// A note that the link expired.
    Expired,
}

/// `sharePage.list`: every page of the signed-in person, newest change first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SharePages {
    pub pages: Vec<SharePage>,
    pub usage: SharePageUsage,
}

/// How much of their allowance the person's pages take.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SharePageUsage {
    pub pages: u32,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub bytes: u64,
    /// The most all their pages may take together (50 MB unless staff changed it).
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub quota_bytes: u64,
    pub max_pages: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SharePageTarget {
    pub id: String,
}

/// `sharePage.setEnabled`: turns the link off (kept, showing that it was turned off) or on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetSharePageEnabled {
    pub id: String,
    pub enabled: bool,
}

/// `sharePage.setExpiry`: when the link stops working by itself; `null` for never. A time
/// in the past is refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetSharePageExpiry {
    pub id: String,
    pub expires_at: Option<Timestamp>,
}
