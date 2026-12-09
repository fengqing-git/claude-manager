//! One day of a project on one page (`crew.digest`, the computer's 「今日」): what was merged and
//! returned, what works and waits now, what waits for the person, and how each worker's usage
//! stands.

use cm_chat_proto::Timestamp;
use serde::{Deserialize, Serialize};

use super::inbox::CrewInboxItem;
use super::words::{CrewClosedHow, words};
use super::worker::{CrewQuota, CrewWorkerRef};
use crate::api::lenient::or_unknown;

words! {
    CrewDay { Today, Yesterday, }
}

/// `crew.digest`: in pages, as `crew.overview`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewDigestQuery {
    pub project: String,
    #[serde(deserialize_with = "super::words::known")]
    pub day: CrewDay,
    /// The `next` of the page before; without it, the first page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

/// One page: what each list holds is added to what the pages before held, at most
/// [`MAX_CREW_DIGEST_ENTRIES`](crate::api::limits::MAX_CREW_DIGEST_ENTRIES) in each.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewDigest {
    pub project: String,
    #[serde(default, deserialize_with = "or_unknown")]
    pub day: CrewDay,
    /// The day's bounds on the computer's clock.
    pub from: Timestamp,
    pub to: Timestamp,
    /// Merged that day.
    #[serde(default)]
    pub merged: Vec<CrewDigestEntry>,
    /// Rejected by a hand-in, or discarded, that day.
    #[serde(default)]
    pub returned: Vec<CrewDigestEntry>,
    /// Under way now; today only.
    #[serde(default)]
    pub working: Vec<CrewDigestEntry>,
    /// Waiting now; today only.
    #[serde(default)]
    pub waiting: Vec<CrewDigestEntry>,
    /// What waits for the person now.
    #[serde(default)]
    pub boss: Vec<CrewInboxItem>,
    /// Every worker of the project.
    #[serde(default)]
    pub quota: Vec<CrewDigestQuota>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewDigestEntry {
    pub task: String,
    pub goal: String,
    #[serde(default)]
    pub title: String,
    #[serde(default, rename = "ref", skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
    #[serde(default)]
    pub member_name: String,
    /// When it was merged or returned, or since when it works or waits.
    pub at: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub how: Option<CrewClosedHow>,
    /// Why it was returned, in plain words, without paths or addresses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewDigestQuota {
    #[serde(default, deserialize_with = "or_unknown")]
    pub worker: CrewWorkerRef,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub windows: Vec<CrewQuota>,
    /// Nearly full: it starts nothing new until its window resets or the person says to start
    /// anyway (`crew.endRest`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub holds_new_starts: bool,
}
