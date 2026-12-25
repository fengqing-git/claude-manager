//! `POST /v1/push` (the server's api.md §4.18): one sealed notification for one phone. The
//! server passes the payload on as it is; neither it nor this side's logs see what it says.

use std::fmt;

use cm_remote::DeviceId;
use serde::Serialize;

/// How long the push services keep trying, by kind (remote.md, 通知).
pub(crate) const NEEDS_YOU_TTL: u32 = 6 * 60 * 60;
pub(crate) const FINISHED_TTL: u32 = 60 * 60;
pub(crate) const FAILED_TTL: u32 = 6 * 60 * 60;
pub(crate) const WITHDRAW_TTL: u32 = 60 * 60;
/// A usage limit's notification lasts as long as a 5-hour window could.
pub(crate) const QUOTA_TTL: u32 = 6 * 60 * 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum PushKind {
    Alert,
    /// Takes down the notification with the same collapse id.
    Dismiss,
}

/// One push, as the server takes it.
#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OutgoingPush {
    pub(crate) device: String,
    pub(crate) kind: PushKind,
    pub(crate) collapse_id: String,
    /// Sealed with the phone's push key.
    pub(crate) payload: String,
    pub(crate) ttl_seconds: u32,
}

impl OutgoingPush {
    pub(crate) fn new(
        device: DeviceId,
        kind: PushKind,
        collapse_id: String,
        payload: String,
        ttl_seconds: u32,
    ) -> Self {
        Self {
            device: device.to_string(),
            kind,
            collapse_id,
            payload,
            ttl_seconds,
        }
    }
}

/// Leaves out the payload and the collapse id.
impl fmt::Debug for OutgoingPush {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("OutgoingPush")
            .field("kind", &self.kind)
            .field("ttl_seconds", &self.ttl_seconds)
            .finish_non_exhaustive()
    }
}

/// Why the server did not take a push.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PushRefusal {
    /// The phone has no push token, or signed out: nothing more until it says its
    /// preferences again.
    NotRegistered,
    /// The phone is no longer the member's.
    Gone,
    /// The server has no push service for it.
    Unavailable,
    /// The service failed or timed out: the phone may have it all the same.
    Failed,
    RateLimited,
    /// It never went out: there was no connection to the server.
    Unreachable,
    /// Anything else, such as no answer: the phone may have it all the same.
    Other,
}

impl PushRefusal {
    /// From the server's error code.
    pub(crate) fn of(code: Option<&str>) -> Self {
        match code {
            Some("push_not_registered") => Self::NotRegistered,
            Some("not_found") => Self::Gone,
            Some("push_unavailable") => Self::Unavailable,
            Some("push_failed") => Self::Failed,
            Some("rate_limited") => Self::RateLimited,
            _ => Self::Other,
        }
    }

    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::NotRegistered => "push_not_registered",
            Self::Gone => "not_found",
            Self::Unavailable => "push_unavailable",
            Self::Failed => "push_failed",
            Self::RateLimited => "rate_limited",
            Self::Unreachable => "unreachable",
            Self::Other => "other",
        }
    }

    /// Whether the phone takes none, whatever is sent.
    pub(crate) fn takes_none(self) -> bool {
        matches!(self, Self::NotRegistered | Self::Gone | Self::Unavailable)
    }

    /// Whether the phone may have it although the server did not say so.
    pub(crate) fn may_have_come(self) -> bool {
        matches!(self, Self::Failed | Self::Other)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_body_is_what_the_server_takes_and_debug_says_nothing() {
        let push = OutgoingPush::new(
            DeviceId::from_bytes([1; 16]),
            PushKind::Dismiss,
            "c.tag".to_owned(),
            "sealed".to_owned(),
            WITHDRAW_TTL,
        );
        let body = serde_json::to_value(&push).unwrap();
        assert_eq!(body["kind"], "dismiss");
        assert_eq!(body["collapseId"], "c.tag");
        assert_eq!(body["ttlSeconds"], 3600);
        assert_eq!(body["device"], DeviceId::from_bytes([1; 16]).to_string());
        let shown = format!("{push:?}");
        assert!(!shown.contains("sealed") && !shown.contains("tag"));
        assert_eq!(
            PushRefusal::of(Some("push_not_registered")),
            PushRefusal::NotRegistered
        );
        assert_eq!(PushRefusal::of(None), PushRefusal::Other);
    }
}
