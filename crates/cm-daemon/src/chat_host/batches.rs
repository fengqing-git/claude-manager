//! Which hosts one answer of `chatHost.list` gives. An answer is one frame, and the ended hosts
//! kept may together be more than a frame holds: they come in batches, the most recently created
//! first, and an answer that left some out says where to go on (`ChatHost::next`).

use std::fmt;
use std::sync::Arc;

use cm_proto::chat::limits::encoded_len;
use cm_proto::{ApiError, ChatHost, MAX_CHAT_HOSTS, MAX_CHAT_RECORD_BYTES, MAX_FRAME_LEN};
use jiff::Timestamp;

use super::host::Host;
use super::limits;
use super::registry::listed_view;
use crate::chat::plugin_chats::MAX_PLUGIN_HOSTS;

/// Most JSON the hosts of one answer take together, half of what a frame holds.
pub(super) const MAX_ANSWER_BYTES: usize = 8 * 1024 * 1024;
/// Room for what a host says beside its `record`: its folder's path, every byte of it escaped at
/// worst, its two programs and the phones at its terminal.
const BESIDE_RECORD_BYTES: usize = 32 * 1024;
// Live hosts all go in the first answer, the person's and plugins', and an ended one with them.
const _: () = assert!(
    (MAX_CHAT_HOSTS + MAX_PLUGIN_HOSTS + 1) * (MAX_CHAT_RECORD_BYTES + BESIDE_RECORD_BYTES)
        < MAX_FRAME_LEN
);

/// Where a host stands among the ended ones: when it was made, then its id. Neither ever changes,
/// so none is skipped for what happens between two answers, and a place is good even once its
/// host is gone.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Place {
    created_at: Timestamp,
    id: String,
}

impl Place {
    fn of(host: &Host) -> Self {
        Self {
            created_at: host.created_at,
            id: host.id.clone(),
        }
    }

    /// The place an earlier answer said as `next`.
    pub(super) fn parse(said: &str) -> Result<Self, ApiError> {
        let place = said.split_once('@').and_then(|(id, created_at)| {
            let created_at = created_at.parse::<Timestamp>().ok()?;
            limits::is_id(id).then(|| Self {
                created_at,
                id: id.to_owned(),
            })
        });
        place.ok_or_else(|| {
            ApiError::invalid_request("after is the next of an earlier answer")
                .with_param("field", "after")
        })
    }
}

impl fmt::Display for Place {
    /// `<id>@<time>`, the time to its last nanosecond.
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}@{}", self.id, self.created_at)
    }
}

/// One answer out of `hosts`, oldest first as they are: the one that goes on after `after`, or
/// the first. The first gives every live host, whatever they take. Ended ones follow, the newest
/// first, for as long as all of them stay within `limit` bytes; one always goes, so that asking
/// on comes to an end.
pub(super) fn answer(hosts: &[Arc<Host>], after: Option<&Place>, limit: usize) -> Vec<ChatHost> {
    // Looked at once, so that a host that ends right now is among the ones or the others.
    let (ended, mut live): (Vec<_>, Vec<_>) =
        hosts.iter().partition(|host| host.lock().ended.is_some());
    if after.is_some() {
        live.clear();
    }
    let ended = ended
        .into_iter()
        .rev()
        .filter(|host| after.is_none_or(|after| Place::of(host) < *after));

    let always = live.len() + 1;
    let mut given: Vec<(Place, ChatHost)> = Vec::new();
    let mut bytes = 0_usize;
    for host in live.into_iter().chain(ended) {
        let view = listed_view(host);
        // With the comma after it.
        let size = encoded_len(&view).map_or(usize::MAX, |len| len + 1);
        bytes = bytes.saturating_add(size);
        if given.len() >= always && bytes > limit {
            if let Some((place, last)) = given.last_mut() {
                last.next = Some(place.to_string());
            }
            break;
        }
        given.push((Place::of(host), view));
    }
    given.sort_by(|a, b| a.0.cmp(&b.0));
    given.into_iter().map(|(_, view)| view).collect()
}

#[cfg(test)]
#[path = "batches_tests.rs"]
mod tests;
