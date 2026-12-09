//! When a sub-session may start without a card. `person_asked` is only the model's word, and a
//! conversation's own messages may come from the daemon (a sub-session's report, whose words a
//! sub-session wrote) or from elsewhere (a schedule, another session), so the daemon keeps its
//! own count: each message the person sent in a conversation lets one start of that message's
//! turn go without a card. Any other message lets none, and a turn's end takes back what was not
//! used. Conversations are named by their host.

use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Duration;

use cm_chat_proto::REPORT_HEAD;
use tokio::time::Instant;

/// How long a delivery the daemon made waits to be heard back as the conversation's message.
const RELAY: Duration = Duration::from_secs(30);

#[derive(Debug, Default)]
pub(super) struct Consent {
    /// Conversations whose current turn the person started, and that have not used it yet.
    granted: HashSet<String>,
    /// When the daemon handed each conversation a message of its own not heard back yet.
    relays: HashMap<String, VecDeque<Instant>>,
}

impl Consent {
    fn pending(&mut self, host: &str, now: Instant) -> &mut VecDeque<Instant> {
        let relays = self.relays.entry(host.to_owned()).or_default();
        relays.retain(|at| now.saturating_duration_since(*at) < RELAY);
        relays
    }

    /// The daemon is about to hand the conversation a message that is not the person's.
    pub(super) fn expect_relayed(&mut self, host: &str, now: Instant) {
        self.pending(host, now).push_back(now);
    }

    /// That message did not go in after all.
    pub(super) fn drop_relayed(&mut self, host: &str) {
        if let Some(relays) = self.relays.get_mut(host) {
            relays.pop_back();
        }
    }

    /// A message reached the conversation: the person's unless it was nobody's (`is_automatic`,
    /// as Claude Code said where it came from) or the daemon typed it in on another's behalf.
    pub(super) fn note_prompt(&mut self, host: &str, text: &str, is_automatic: bool, now: Instant) {
        let mut is_person = !is_automatic;
        if is_person && self.pending(host, now).pop_front().is_some() {
            is_person = false;
        }
        // The daemon's own words read the same however they came back.
        if text.trim_start().starts_with(REPORT_HEAD) {
            is_person = false;
        }
        if is_person {
            self.granted.insert(host.to_owned());
        } else {
            self.granted.remove(host);
        }
    }

    /// The turn ended: what the person's message allowed goes with it.
    pub(super) fn note_turn_end(&mut self, host: &str) {
        self.granted.remove(host);
    }

    /// Takes the one start without a card the person's message allows; false when there is none.
    pub(super) fn take(&mut self, host: &str) -> bool {
        self.granted.remove(host)
    }

    pub(super) fn forget(&mut self, host: &str) {
        self.granted.remove(host);
        self.relays.remove(host);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: &str = "h1";

    #[test]
    fn goes_once_for_each_message_the_person_sent_and_no_more() {
        let mut consent = Consent::default();
        let now = Instant::now();
        assert!(!consent.take(HOST));
        consent.note_prompt(HOST, "split this up", false, now);
        assert!(consent.take(HOST));
        assert!(!consent.take(HOST), "one start for one message");
        consent.note_prompt(HOST, "and this", false, now);
        assert!(consent.take(HOST));
    }

    #[test]
    fn is_taken_back_when_the_turn_ends_unused() {
        let mut consent = Consent::default();
        consent.note_prompt(HOST, "go", false, Instant::now());
        consent.note_turn_end(HOST);
        assert!(!consent.take(HOST));
    }

    #[test]
    fn never_comes_from_a_message_the_daemon_passed_on_or_from_elsewhere() {
        let mut consent = Consent::default();
        let now = Instant::now();
        consent.note_prompt(HOST, "go", false, now);
        consent.expect_relayed(HOST, now);
        consent.note_prompt(HOST, "a parent's message", false, now);
        assert!(
            !consent.take(HOST),
            "the relayed message took back what was left"
        );
        consent.note_prompt(HOST, "a schedule", true, now);
        assert!(!consent.take(HOST));
        consent.note_prompt(
            HOST,
            &format!("{REPORT_HEAD}\n\n\"A\" (id x) …"),
            false,
            now,
        );
        assert!(!consent.take(HOST), "a report is never the person's");
    }

    #[test]
    fn comes_from_the_person_again_once_a_delivery_that_did_not_go_in_is_let_go() {
        let mut consent = Consent::default();
        let now = Instant::now();
        consent.expect_relayed(HOST, now);
        consent.drop_relayed(HOST);
        consent.note_prompt(HOST, "go", false, now);
        assert!(consent.take(HOST));
    }

    #[test]
    fn forgets_a_delivery_that_never_came_back() {
        let mut consent = Consent::default();
        let now = Instant::now();
        consent.expect_relayed(HOST, now);
        consent.note_prompt(HOST, "go", false, now + RELAY + Duration::from_secs(1));
        assert!(consent.take(HOST));
    }

    #[test]
    fn is_the_conversations_own() {
        let mut consent = Consent::default();
        consent.note_prompt(HOST, "go", false, Instant::now());
        assert!(!consent.take("h2"));
        assert!(consent.take(HOST));
    }
}
