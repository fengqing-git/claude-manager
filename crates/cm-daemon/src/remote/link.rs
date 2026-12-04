//! What the relay connection does after each outcome: the close codes and upgrade refusals of
//! the server's `docs/api.md` §4.18 turned into the next step, and the state the settings show.

use std::time::Duration;

use cm_proto::{RemoteLink, RemoteLinkReason, RemoteLinkState};
use jiff::Timestamp;
use tokio::time::Instant;

use super::relay::ConnectError;
use super::relay::backoff::random_up_to;

/// After a program error the relay named (ours or its own), and after its member limit.
pub(crate) const PROGRAM_ERROR_WAIT: Duration = Duration::from_secs(5 * 60);
/// While the server has phone remote control off and does not say how long.
const PHONE_REMOTE_OFF_WAIT: Duration = Duration::from_secs(60 * 60);

/// What to do once a socket closed or could not open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Next {
    /// Exponential back-off.
    Backoff,
    /// At once, with a fresh access token (the one used was refused).
    RenewNow,
    /// At once with the same token.
    Now,
    /// After a wait the server asked for, or a longer one; the reason says which.
    After(Duration, RemoteLinkReason),
    /// Paused until `remote.reconnect`.
    Replaced,
}

impl Next {
    /// Why the link waits, as the settings say while it is `retrying`.
    pub(crate) fn reason(self) -> Option<RemoteLinkReason> {
        match self {
            Self::Backoff | Self::RenewNow => Some(RemoteLinkReason::Unreachable),
            Self::Now => Some(RemoteLinkReason::ServerBusy),
            Self::After(_, reason) => Some(reason),
            Self::Replaced => None,
        }
    }
}

pub(crate) fn after_close(code: Option<u16>) -> Next {
    match code {
        Some(1012) => Next::After(
            Duration::from_millis(1000 + random_up_to(4000)),
            RemoteLinkReason::ServerBusy,
        ),
        Some(4001) => Next::Replaced,
        Some(4002) => Next::RenewNow,
        // An older server closes with this when its subscription check fails; this app has
        // none, so it waits and tries again.
        Some(4003) => Next::After(PROGRAM_ERROR_WAIT, RemoteLinkReason::Rejected),
        Some(4005) => Next::Now,
        Some(code @ (1003 | 1009 | 4008)) => {
            tracing::error!(
                code,
                "the relay closed the socket over a frame it does not take"
            );
            Next::After(PROGRAM_ERROR_WAIT, RemoteLinkReason::Rejected)
        }
        _ => Next::Backoff,
    }
}

/// `has_renewed`: this attempt already used a token renewed after a refusal.
pub(crate) fn after_refusal(error: &ConnectError, has_renewed: bool) -> Next {
    let ConnectError::Refused {
        status,
        code,
        retry_after,
    } = error
    else {
        // Nothing here is the relay's own no: a handshake cut short, as by its restart, included.
        return Next::Backoff;
    };
    match (status, code.as_deref()) {
        (401, Some("unauthorized")) if !has_renewed => Next::RenewNow,
        // Renewing with the token the server ended the session for makes it sign out here.
        (401, Some("session_revoked")) | (403, Some("user_banned")) if !has_renewed => {
            Next::RenewNow
        }
        // An older server's subscription check: wait and try again, as for 4003.
        (403, Some("subscription_expired")) => {
            Next::After(PROGRAM_ERROR_WAIT, RemoteLinkReason::Rejected)
        }
        (403, Some("relay_limit_reached")) => {
            Next::After(PROGRAM_ERROR_WAIT, RemoteLinkReason::DeviceLimit)
        }
        // The server switched phone remote control off for everyone; it says when to ask again.
        (503, Some("phone_remote_off")) => Next::After(
            retry_after
                .unwrap_or(PHONE_REMOTE_OFF_WAIT)
                .max(PROGRAM_ERROR_WAIT),
            RemoteLinkReason::PhoneRemoteOff,
        ),
        // With neither, it is something before the server that answers while that restarts.
        (429 | 503, code) if code.is_some() || retry_after.is_some() => Next::After(
            retry_after.unwrap_or(Duration::from_secs(30)),
            RemoteLinkReason::ServerBusy,
        ),
        (400, Some(_)) => Next::After(PROGRAM_ERROR_WAIT, RemoteLinkReason::Rejected),
        _ => Next::Backoff,
    }
}

/// The link's state as `remote.status` reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LinkView {
    pub(crate) state: RemoteLinkState,
    pub(crate) since: Timestamp,
    pub(crate) retry: Option<(Instant, Timestamp)>,
    pub(crate) reason: Option<RemoteLinkReason>,
}

impl LinkView {
    pub(crate) fn new(state: RemoteLinkState) -> Self {
        Self {
            state,
            since: Timestamp::now(),
            retry: None,
            reason: None,
        }
    }

    /// Moves to `state`; `since` changes only with the state. A reason shows only with
    /// `idle` and `retrying`.
    pub(crate) fn set(
        &mut self,
        state: RemoteLinkState,
        retry_at: Option<Instant>,
        reason: Option<RemoteLinkReason>,
    ) {
        if self.state != state {
            self.state = state;
            self.since = Timestamp::now();
        }
        self.reason =
            reason.filter(|_| matches!(state, RemoteLinkState::Idle | RemoteLinkState::Retrying));
        self.retry = retry_at.map(|at| {
            let wait = at.saturating_duration_since(Instant::now());
            let wall = Timestamp::now()
                .checked_add(jiff::SignedDuration::try_from(wait).unwrap_or_default())
                .unwrap_or_else(|_| Timestamp::now());
            (at, wall)
        });
    }

    pub(crate) fn to_proto(self) -> RemoteLink {
        RemoteLink {
            state: self.state,
            retry_at: self.retry.map(|(_, wall)| wall),
            since: self.since,
            reason: self.reason,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(status: u16, code: &str, retry_after: Option<u64>) -> ConnectError {
        ConnectError::Refused {
            status,
            code: Some(code.to_owned()),
            retry_after: retry_after.map(Duration::from_secs),
        }
    }

    #[test]
    fn close_codes_lead_where_the_server_says() {
        assert_eq!(after_close(Some(4001)), Next::Replaced);
        assert_eq!(after_close(Some(4002)), Next::RenewNow);
        assert_eq!(
            after_close(Some(4003)),
            Next::After(PROGRAM_ERROR_WAIT, RemoteLinkReason::Rejected)
        );
        assert_eq!(after_close(Some(4005)), Next::Now);
        for code in [1003, 1009, 4008] {
            assert_eq!(
                after_close(Some(code)),
                Next::After(PROGRAM_ERROR_WAIT, RemoteLinkReason::Rejected)
            );
        }
        for code in [None, Some(1000), Some(1011), Some(4000), Some(4009)] {
            assert_eq!(after_close(code), Next::Backoff);
        }
        let Next::After(wait, RemoteLinkReason::ServerBusy) = after_close(Some(1012)) else {
            panic!("a restart waits");
        };
        assert!((Duration::from_secs(1)..=Duration::from_secs(5)).contains(&wait));
    }

    #[test]
    fn upgrade_refusals_lead_where_the_server_says() {
        assert_eq!(
            after_refusal(&refused(401, "unauthorized", None), false),
            Next::RenewNow
        );
        assert_eq!(
            after_refusal(&refused(401, "unauthorized", None), true),
            Next::Backoff
        );
        assert_eq!(
            after_refusal(&refused(401, "session_revoked", None), false),
            Next::RenewNow
        );
        assert_eq!(
            after_refusal(&refused(403, "user_banned", None), false),
            Next::RenewNow
        );
        assert_eq!(
            after_refusal(&refused(403, "subscription_expired", None), false),
            Next::After(PROGRAM_ERROR_WAIT, RemoteLinkReason::Rejected)
        );
        assert_eq!(
            after_refusal(&refused(403, "relay_limit_reached", None), false),
            Next::After(PROGRAM_ERROR_WAIT, RemoteLinkReason::DeviceLimit)
        );
        assert_eq!(
            after_refusal(&refused(429, "rate_limited", Some(42)), false),
            Next::After(Duration::from_secs(42), RemoteLinkReason::ServerBusy)
        );
        assert_eq!(
            after_refusal(&refused(503, "relay_unavailable", Some(30)), false),
            Next::After(Duration::from_secs(30), RemoteLinkReason::ServerBusy)
        );
        // The server's switch is off: it waits as long as the server says, never briefly.
        assert_eq!(
            after_refusal(&refused(503, "phone_remote_off", Some(3600)), false),
            Next::After(Duration::from_secs(3600), RemoteLinkReason::PhoneRemoteOff)
        );
        assert_eq!(
            after_refusal(&refused(503, "phone_remote_off", Some(1)), false),
            Next::After(PROGRAM_ERROR_WAIT, RemoteLinkReason::PhoneRemoteOff)
        );
        assert_eq!(
            after_refusal(&refused(503, "phone_remote_off", None), false),
            Next::After(PHONE_REMOTE_OFF_WAIT, RemoteLinkReason::PhoneRemoteOff)
        );
        assert_eq!(
            after_refusal(&refused(400, "invalid_request", None), false),
            Next::After(PROGRAM_ERROR_WAIT, RemoteLinkReason::Rejected)
        );
        assert_eq!(
            after_refusal(&refused(500, "internal", None), false),
            Next::Backoff
        );
    }

    #[test]
    fn what_the_server_did_not_say_backs_off_as_a_lost_connection_does() {
        use tokio_tungstenite::tungstenite::Error as WsError;
        use tokio_tungstenite::tungstenite::error::ProtocolError;

        let unreachable = ConnectError::Unreachable(std::io::ErrorKind::TimedOut.into());
        assert_eq!(after_refusal(&unreachable, true), Next::Backoff);
        for error in [
            WsError::Protocol(ProtocolError::HandshakeIncomplete),
            WsError::Protocol(ProtocolError::MissingUpgradeWebSocketHeader),
            WsError::ConnectionClosed,
            WsError::AttackAttempt,
        ] {
            let error = ConnectError::Protocol(error);
            assert_eq!(after_refusal(&error, true), Next::Backoff, "{error:?}");
        }
        for status in [400, 403, 429, 502, 503, 504] {
            let error = ConnectError::Refused {
                status,
                code: None,
                retry_after: None,
            };
            assert_eq!(after_refusal(&error, true), Next::Backoff, "{status}");
        }
    }

    #[test]
    fn every_wait_says_why_and_only_idle_or_retrying_shows_it() {
        assert_eq!(Next::Backoff.reason(), Some(RemoteLinkReason::Unreachable));
        assert_eq!(Next::RenewNow.reason(), Some(RemoteLinkReason::Unreachable));
        assert_eq!(Next::Now.reason(), Some(RemoteLinkReason::ServerBusy));
        assert_eq!(Next::Replaced.reason(), None);

        let mut view = LinkView::new(RemoteLinkState::Off);
        view.set(
            RemoteLinkState::Retrying,
            None,
            Some(RemoteLinkReason::DeviceLimit),
        );
        let since = view.since;
        assert_eq!(view.to_proto().reason, Some(RemoteLinkReason::DeviceLimit));
        view.set(
            RemoteLinkState::Retrying,
            None,
            Some(RemoteLinkReason::ServerBusy),
        );
        assert_eq!(view.since, since, "the same state keeps its start");
        view.set(
            RemoteLinkState::Connected,
            None,
            Some(RemoteLinkReason::Unreachable),
        );
        assert_eq!(view.to_proto().reason, None);
    }
}
