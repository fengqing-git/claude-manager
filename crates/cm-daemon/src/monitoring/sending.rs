//! When to send the outbox, and what the server's answer means for the events sent.
//!
//! The server drops a bad event on its own and counts it, so a refusal of the whole request
//! (`invalid_request`: the device header, too much in it; `not_found`) says nothing about the
//! events: they stay queued and the request is tried again less and less often, said once in
//! the log until the server takes one again.
//!
//! A server from before usage readings refuses any request that has them (its body takes no
//! unknown field, and it says only `invalid_request`, not which field). So when a request
//! with readings is refused, the next one goes without them: if the server takes that one,
//! it doesn't take readings, and none are sent again until the next sign-in (or start of the
//! daemon), said once in the log; if it refuses that one too, the readings weren't the
//! problem and go along again. The events keep flowing either way.
//!
//! Claude Code versions (`claude`, `versions.rs`) came later and fall back the same way, but
//! only on `invalid_request`: when a request with them is refused, the next one goes without
//! them, and if the server takes that one, none go again until the next sign-in. The versions
//! it didn't take stay due. One of the two is tried at a time, so a refusal says which.
//!
//! So do the refusals' categories (`session.refused`), the newest, on `invalid_request`: the next
//! request is the same with the category left out of them, and if the server takes that one, none
//! go until the next sign-in. Such a server knows no refusals either and drops those events alone,
//! so nothing waits behind them.

use std::time::Duration;

use cm_proto::{ApiError, ErrorCode};
use tokio::time::Instant;

use super::event::{Answer, Batch};

/// The longest wait between tries while the server refuses the requests.
const MAX_REFUSED_WAIT: Duration = Duration::from_secs(15 * 60);

#[derive(Default)]
pub(crate) struct Sending {
    is_sending: bool,
    last_sent: Option<Instant>,
    /// While the server refuses the requests: when to try again, and how long the wait was.
    refused: Option<(Instant, Duration)>,
    /// The refusals were said in the log.
    is_warned: bool,
    usage: Field,
    claude: Field,
    category: Field,
}

/// How much of each kind a request carried.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Carried {
    pub(crate) events: usize,
    pub(crate) readings: usize,
    pub(crate) versions: usize,
    /// Of the events, those that have a category unless it is left out.
    pub(crate) refusals: usize,
}

impl Carried {
    pub(crate) fn of(batch: &Batch) -> Self {
        Self {
            events: batch.ids.len(),
            readings: batch.usage.len(),
            versions: batch.claude.len(),
            refusals: batch.refusals,
        }
    }
}

/// Whether the server takes a field some servers are older than.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Field {
    #[default]
    Sent,
    /// A request with it was refused; one without it tells why.
    Trying,
    /// The server doesn't take it (it is older than the field).
    Refused,
}

impl Sending {
    /// Whether to send now, events waiting or a heartbeat due; one request at a time.
    pub(crate) fn is_due(
        &self,
        now: Instant,
        has_events: bool,
        is_tracking: bool,
        heartbeat: Duration,
    ) -> bool {
        if self.is_sending || self.refused.is_some_and(|(until, _)| now < until) {
            return false;
        }
        has_events || (is_tracking && self.last_sent.is_none_or(|sent| now >= sent + heartbeat))
    }

    /// Whether the next request carries the usage readings waiting.
    pub(crate) fn sends_usage(&self) -> bool {
        self.usage == Field::Sent && self.claude != Field::Trying
    }

    /// Whether the next request carries the Claude Code versions due.
    pub(crate) fn sends_claude(&self) -> bool {
        self.claude == Field::Sent && self.usage != Field::Trying
    }

    /// Whether the refusals in the next request say their category.
    pub(crate) fn sends_category(&self) -> bool {
        self.category == Field::Sent && self.usage != Field::Trying && self.claude != Field::Trying
    }

    pub(crate) fn begin(&mut self) {
        self.is_sending = true;
    }

    /// The answer to the request under way, which carried `carried`; whether that can go. A
    /// refusal waits `first_wait` before the next try, then twice as long each time.
    pub(crate) fn answered(
        &mut self,
        result: &Result<Answer, ApiError>,
        carried: Carried,
        now: Instant,
        first_wait: Duration,
    ) -> bool {
        self.is_sending = false;
        let Carried {
            events: count,
            readings,
            versions,
            refusals,
        } = carried;
        match result {
            Ok(answer) => {
                let usage = answer.usage.as_ref();
                tracing::debug!(
                    sent = count,
                    accepted = answer.accepted,
                    dropped = answer.dropped,
                    readings,
                    readings_accepted = usage.map(|usage| usage.accepted),
                    readings_dropped = usage.map(|usage| usage.dropped),
                    versions,
                    "sent monitoring events"
                );
                if self.category == Field::Trying && refusals > 0 {
                    self.category = Field::Refused;
                    tracing::warn!(
                        "the account server takes no refusals by Claude's safeguards (it is older than them); sending the reports without their categories until the next sign-in"
                    );
                }
                if self.claude == Field::Trying {
                    self.claude = Field::Refused;
                    tracing::warn!(
                        "the account server takes no Claude Code versions (it is older than them); sending the reports without them until the next sign-in"
                    );
                }
                if self.usage == Field::Trying {
                    self.usage = Field::Refused;
                    tracing::warn!(
                        "the account server takes no usage readings (it is older than them); sending the events without them until the next sign-in"
                    );
                }
                self.refused = None;
                if std::mem::take(&mut self.is_warned) {
                    tracing::info!("the server takes the monitoring reports again");
                }
                self.last_sent = Some(now);
                true
            }
            Err(error) if is_refusal(error) => {
                let wait = self
                    .refused
                    .map_or(first_wait, |(_, wait)| (wait * 2).min(MAX_REFUSED_WAIT));
                self.refused = Some((now + wait, wait));
                if refusals > 0 && self.sends_category() && error.code == ErrorCode::InvalidRequest
                {
                    self.category = Field::Trying;
                    tracing::debug!(code = %error.code, count, refusals, "the server refused a monitoring report with refusals' categories; trying without them");
                    return false;
                }
                // Refused without the categories too: they alone weren't the problem.
                if self.category == Field::Trying {
                    self.category = Field::Sent;
                }
                if versions > 0
                    && self.claude == Field::Sent
                    && error.code == ErrorCode::InvalidRequest
                {
                    self.claude = Field::Trying;
                    tracing::debug!(code = %error.code, count, versions, "the server refused a monitoring report with Claude Code versions; trying without them");
                    return false;
                }
                if readings > 0 && self.usage == Field::Sent {
                    self.usage = Field::Trying;
                    tracing::debug!(code = %error.code, count, readings, "the server refused a monitoring report with usage readings; trying without them");
                    return false;
                }
                // Refused without them too: they weren't the problem.
                for field in [&mut self.usage, &mut self.claude] {
                    if *field == Field::Trying {
                        *field = Field::Sent;
                    }
                }
                if std::mem::replace(&mut self.is_warned, true) {
                    tracing::debug!(code = %error.code, count, ?wait, "the server still refuses the monitoring report");
                } else {
                    tracing::warn!(code = %error.code, count, "the server refused the monitoring report; keeping its events and trying again less often");
                }
                false
            }
            Err(error) => {
                tracing::debug!(code = %error.code, "could not send monitoring events; trying again");
                false
            }
        }
    }

    /// A new sign-in starts over, sending readings, versions and categories again.
    pub(crate) fn reset(&mut self) {
        self.last_sent = None;
        self.refused = None;
        self.is_warned = false;
        self.usage = Field::Sent;
        self.claude = Field::Sent;
        self.category = Field::Sent;
    }
}

fn is_refusal(error: &ApiError) -> bool {
    matches!(error.code, ErrorCode::InvalidRequest | ErrorCode::NotFound)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEARTBEAT: Duration = Duration::from_secs(60);
    const WAIT: Duration = Duration::from_secs(10);

    fn refused() -> Result<Answer, ApiError> {
        Err(ApiError::new(
            ErrorCode::InvalidRequest,
            "X-CM-Device is not the device of this session",
        ))
    }

    fn delivered() -> Result<Answer, ApiError> {
        Ok(Answer {
            accepted: 1,
            dropped: 0,
            usage: None,
        })
    }

    fn carried(events: usize, readings: usize, versions: usize) -> Carried {
        Carried {
            events,
            readings,
            versions,
            refusals: 0,
        }
    }

    #[test]
    fn a_refused_request_keeps_its_events_and_backs_off() {
        let mut sending = Sending::default();
        let start = Instant::now();
        assert!(sending.is_due(start, true, true, HEARTBEAT));
        sending.begin();
        assert!(
            !sending.is_due(start, true, true, HEARTBEAT),
            "one at a time"
        );
        assert!(
            !sending.answered(&refused(), carried(3, 0, 0), start, WAIT),
            "kept"
        );
        assert!(!sending.is_due(start + WAIT / 2, true, true, HEARTBEAT));
        assert!(sending.is_due(start + WAIT, true, true, HEARTBEAT));
        sending.begin();
        assert!(!sending.answered(&refused(), carried(3, 0, 0), start + WAIT, WAIT));
        assert!(
            !sending.is_due(start + WAIT * 2, true, true, HEARTBEAT),
            "twice as long"
        );
        assert!(sending.is_due(start + WAIT * 3, true, true, HEARTBEAT));
        let mut at = start + WAIT * 3;
        for _ in 0..20 {
            sending.begin();
            sending.answered(&refused(), carried(3, 0, 0), at, WAIT);
            at += MAX_REFUSED_WAIT;
            assert!(sending.is_due(at, true, true, HEARTBEAT), "capped");
        }
        sending.begin();
        assert!(
            sending.answered(&delivered(), carried(3, 0, 0), at, WAIT),
            "delivered"
        );
        assert!(sending.is_due(at, true, true, HEARTBEAT), "no more waiting");
    }

    #[test]
    fn other_failures_keep_the_events_and_try_at_the_next_turn() {
        let mut sending = Sending::default();
        let start = Instant::now();
        sending.begin();
        let failed = Err(ApiError::new(ErrorCode::RateLimited, "slow down"));
        assert!(!sending.answered(&failed, carried(3, 0, 0), start, WAIT));
        assert!(sending.is_due(start, true, true, HEARTBEAT));
    }

    #[test]
    fn a_server_that_refuses_usage_readings_gets_the_events_without_them() {
        let mut sending = Sending::default();
        let start = Instant::now();
        assert!(sending.sends_usage());
        sending.begin();
        assert!(
            !sending.answered(&refused(), carried(3, 5, 0), start, WAIT),
            "kept"
        );
        assert!(!sending.sends_usage(), "the next one goes without them");
        assert!(
            !sending.is_due(start, true, true, HEARTBEAT),
            "after the wait"
        );
        assert!(sending.is_due(start + WAIT, true, true, HEARTBEAT));
        sending.begin();
        assert!(sending.answered(&delivered(), carried(3, 0, 0), start + WAIT, WAIT));
        assert!(!sending.sends_usage(), "the server takes none");
        assert!(
            sending.is_due(start + WAIT, true, true, HEARTBEAT),
            "no waiting"
        );
        for _ in 0..3 {
            sending.begin();
            assert!(sending.answered(&delivered(), carried(3, 0, 0), start + WAIT, WAIT));
            assert!(!sending.sends_usage(), "until the next sign-in");
        }
        sending.reset();
        assert!(sending.sends_usage(), "a new sign-in tries again");
    }

    #[test]
    fn readings_go_along_again_when_the_request_without_them_is_refused_too() {
        let mut sending = Sending::default();
        let start = Instant::now();
        sending.begin();
        assert!(!sending.answered(&refused(), carried(3, 5, 0), start, WAIT));
        assert!(!sending.sends_usage());
        sending.begin();
        assert!(!sending.answered(&refused(), carried(3, 0, 0), start + WAIT, WAIT));
        assert!(sending.sends_usage(), "they weren't the problem");
        assert!(
            !sending.is_due(start + WAIT * 2, true, true, HEARTBEAT),
            "and the waits grow as for any refusal"
        );
        assert!(sending.is_due(start + WAIT * 3, true, true, HEARTBEAT));

        // A failure that isn't a refusal says nothing about them.
        let mut sending = Sending::default();
        sending.begin();
        assert!(!sending.answered(&refused(), carried(3, 5, 0), start, WAIT));
        sending.begin();
        let failed = Err(ApiError::new(ErrorCode::ServerUnreachable, "down"));
        assert!(!sending.answered(&failed, carried(3, 0, 0), start + WAIT, WAIT));
        assert!(!sending.sends_usage(), "still finding out");
        sending.begin();
        assert!(sending.answered(&delivered(), carried(3, 0, 0), start + WAIT, WAIT));
        assert!(!sending.sends_usage());

        // A refusal of a request without readings leaves them on.
        let mut sending = Sending::default();
        sending.begin();
        assert!(!sending.answered(&refused(), carried(3, 0, 0), start, WAIT));
        assert!(sending.sends_usage());
    }

    fn claude_refused() -> Result<Answer, ApiError> {
        Err(ApiError::new(
            ErrorCode::InvalidRequest,
            "the request body does not have the expected fields and types",
        ))
    }

    #[test]
    fn a_server_that_refuses_versions_gets_the_same_report_without_them() {
        let mut sending = Sending::default();
        let start = Instant::now();
        assert!(sending.sends_claude());
        sending.begin();
        assert!(
            !sending.answered(&claude_refused(), carried(3, 0, 2), start, WAIT),
            "the events stay queued and the versions stay due"
        );
        assert!(!sending.sends_claude(), "the retry goes without them");
        assert!(!sending.sends_usage(), "and without readings, which wait");
        assert!(!sending.is_due(start, true, true, HEARTBEAT));
        assert!(sending.is_due(start + WAIT, true, true, HEARTBEAT));
        sending.begin();
        assert!(sending.answered(&delivered(), carried(3, 0, 0), start + WAIT, WAIT));
        assert!(!sending.sends_claude(), "the server takes none");
        assert!(sending.sends_usage(), "readings still go");
        assert!(sending.is_due(start + WAIT, true, true, HEARTBEAT));
        for _ in 0..3 {
            sending.begin();
            assert!(sending.answered(&delivered(), carried(3, 1, 0), start + WAIT, WAIT));
            assert!(!sending.sends_claude(), "until the next sign-in");
        }
        sending.reset();
        assert!(sending.sends_claude(), "a new sign-in tries again");
    }

    #[test]
    fn a_refusal_without_versions_leaves_them_on() {
        let mut sending = Sending::default();
        let start = Instant::now();
        sending.begin();
        assert!(!sending.answered(&claude_refused(), carried(3, 0, 0), start, WAIT));
        assert!(sending.sends_claude(), "no retry without them");
        assert!(sending.sends_usage());
        sending.begin();
        assert!(!sending.answered(&claude_refused(), carried(3, 0, 0), start + WAIT, WAIT));
        assert!(sending.sends_claude());
        assert!(
            !sending.is_due(start + WAIT * 2, true, true, HEARTBEAT),
            "only the waits grow"
        );
        assert!(sending.is_due(start + WAIT * 3, true, true, HEARTBEAT));

        // Only the server's word on the request's shape drops them.
        for failed in [
            ApiError::new(ErrorCode::NotFound, "gone"),
            ApiError::new(ErrorCode::ServerUnreachable, "down"),
        ] {
            let mut sending = Sending::default();
            sending.begin();
            assert!(!sending.answered(&Err(failed), carried(3, 0, 2), start, WAIT));
            assert!(sending.sends_claude());
        }
    }

    #[test]
    fn versions_go_along_again_when_the_request_without_them_is_refused_too() {
        let mut sending = Sending::default();
        let start = Instant::now();
        sending.begin();
        assert!(!sending.answered(&claude_refused(), carried(3, 0, 2), start, WAIT));
        assert!(!sending.sends_claude());
        sending.begin();
        assert!(!sending.answered(&claude_refused(), carried(3, 0, 0), start + WAIT, WAIT));
        assert!(sending.sends_claude(), "they weren't the problem");
        assert!(!sending.is_due(start + WAIT * 2, true, true, HEARTBEAT));
        assert!(sending.is_due(start + WAIT * 3, true, true, HEARTBEAT));
    }

    #[test]
    fn versions_and_readings_are_tried_one_at_a_time() {
        // A server from before readings, so before versions too.
        let mut sending = Sending::default();
        let start = Instant::now();
        sending.begin();
        assert!(!sending.answered(&claude_refused(), carried(3, 5, 2), start, WAIT));
        assert!(!sending.sends_claude(), "the newer field first");
        assert!(!sending.sends_usage(), "and alone");
        sending.begin();
        assert!(sending.answered(&delivered(), carried(3, 0, 0), start + WAIT, WAIT));
        assert!(!sending.sends_claude());
        assert!(sending.sends_usage(), "readings weren't tried yet");
        sending.begin();
        assert!(!sending.answered(&claude_refused(), carried(3, 5, 0), start + WAIT, WAIT));
        assert!(!sending.sends_usage());
        assert!(!sending.sends_claude(), "versions stay off");
        sending.begin();
        assert!(sending.answered(&delivered(), carried(3, 0, 0), start + WAIT * 2, WAIT));
        assert!(!sending.sends_usage() && !sending.sends_claude());

        // While readings are being tried, versions wait.
        let mut sending = Sending::default();
        sending.begin();
        assert!(!sending.answered(&claude_refused(), carried(3, 5, 0), start, WAIT));
        assert!(!sending.sends_usage());
        assert!(!sending.sends_claude());
        sending.begin();
        assert!(!sending.answered(&claude_refused(), carried(3, 0, 0), start + WAIT, WAIT));
        assert!(sending.sends_usage() && sending.sends_claude());
    }

    #[test]
    fn versions_the_server_takes_keep_going() {
        let mut sending = Sending::default();
        let start = Instant::now();
        for at in 0..3 {
            sending.begin();
            assert!(sending.answered(&delivered(), carried(3, 1, 2), start + WAIT * at, WAIT));
            assert!(sending.sends_claude() && sending.sends_usage());
            assert!(sending.is_due(start + WAIT * at, true, true, HEARTBEAT));
        }
    }

    /// With one refusal among the events.
    fn with_refusal(readings: usize, versions: usize) -> Carried {
        Carried {
            refusals: 1,
            ..carried(3, readings, versions)
        }
    }

    #[test]
    fn a_server_that_refuses_categories_gets_the_same_report_without_them() {
        let mut sending = Sending::default();
        let start = Instant::now();
        assert!(sending.sends_category());
        sending.begin();
        assert!(!sending.answered(&refused(), with_refusal(5, 2), start, WAIT));
        assert!(!sending.sends_category(), "the newest field first");
        assert!(
            sending.sends_usage() && sending.sends_claude(),
            "and nothing else is left out"
        );
        assert!(sending.is_due(start + WAIT, true, true, HEARTBEAT));
        sending.begin();
        assert!(
            sending.answered(&delivered(), with_refusal(5, 2), start + WAIT, WAIT),
            "the refusal goes, dropped by itself"
        );
        assert!(
            sending.is_due(start + WAIT, true, true, HEARTBEAT),
            "no waiting"
        );
        sending.begin();
        assert!(sending.answered(&delivered(), with_refusal(0, 0), start + WAIT, WAIT));
        assert!(!sending.sends_category(), "until the next sign-in");
        assert!(sending.sends_usage() && sending.sends_claude());
        sending.reset();
        assert!(sending.sends_category(), "a new sign-in tries again");
    }

    #[test]
    fn categories_go_along_again_when_they_were_not_the_problem() {
        // Refused without them too.
        let mut sending = Sending::default();
        let start = Instant::now();
        sending.begin();
        assert!(!sending.answered(&refused(), with_refusal(0, 0), start, WAIT));
        assert!(!sending.sends_category());
        sending.begin();
        assert!(!sending.answered(&refused(), with_refusal(0, 0), start + WAIT, WAIT));
        assert!(sending.sends_category());
        assert!(!sending.is_due(start + WAIT * 2, true, true, HEARTBEAT));
        assert!(sending.is_due(start + WAIT * 3, true, true, HEARTBEAT));

        // A request without refusals says nothing about them, taken or not.
        let mut sending = Sending::default();
        sending.begin();
        assert!(!sending.answered(&refused(), carried(3, 0, 0), start, WAIT));
        assert!(sending.sends_category());
        sending.begin();
        assert!(!sending.answered(&refused(), with_refusal(0, 0), start, WAIT));
        sending.begin();
        assert!(sending.answered(&delivered(), carried(1, 0, 0), start, WAIT));
        assert!(!sending.sends_category(), "still finding out");
        sending.begin();
        assert!(sending.answered(&delivered(), with_refusal(0, 0), start, WAIT));
        assert!(!sending.sends_category());

        // Only the server's word on the request's shape leaves them out.
        for failed in [
            ApiError::new(ErrorCode::NotFound, "gone"),
            ApiError::new(ErrorCode::ServerUnreachable, "down"),
        ] {
            let mut sending = Sending::default();
            sending.begin();
            assert!(!sending.answered(&Err(failed), with_refusal(0, 0), start, WAIT));
            assert!(sending.sends_category());
        }
    }

    #[test]
    fn a_server_from_before_every_field_is_told_by_itself() {
        let mut sending = Sending::default();
        let start = Instant::now();
        let mut tries = 0;
        while [sending.claude, sending.usage, sending.category] != [Field::Refused; 3] {
            tries += 1;
            assert!(tries < 12, "never found out");
            let versions = if sending.sends_claude() { 2 } else { 0 };
            let readings = if sending.sends_usage() { 5 } else { 0 };
            let is_taken = versions == 0 && readings == 0 && !sending.sends_category();
            let answer = if is_taken { delivered() } else { refused() };
            sending.begin();
            let is_gone = sending.answered(&answer, with_refusal(readings, versions), start, WAIT);
            assert_eq!(is_gone, is_taken);
        }
    }

    #[test]
    fn heartbeats_go_out_while_a_seat_is_tracked() {
        let mut sending = Sending::default();
        let start = Instant::now();
        assert!(!sending.is_due(start, false, false, HEARTBEAT));
        assert!(sending.is_due(start, false, true, HEARTBEAT));
        sending.begin();
        sending.answered(&delivered(), carried(0, 0, 0), start, WAIT);
        assert!(!sending.is_due(start + HEARTBEAT / 2, false, true, HEARTBEAT));
        assert!(sending.is_due(start + HEARTBEAT, false, true, HEARTBEAT));
    }
}
