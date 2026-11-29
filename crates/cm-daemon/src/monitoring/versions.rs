//! The Claude Code version in monitored seats' Linux (`docs/monitoring.md`), as the account
//! last read it beside the sign-in: it goes in `claude` with a report, at the cadence of the
//! seats' plans (`plans.rs`): when it changed since the server took it, and again at least
//! every [`RESEND`] while the seat's Linux runs. A version the server would not keep is never
//! sent, and a seat without one sends nothing. A server from before `claude` refuses reports
//! with it; then none go until the next sign-in (`sending.rs`), and those not taken stay due.

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;
use tokio::time::Instant;

use super::plans::{Known, RESEND};

/// The longest version the server keeps.
const MAX_VERSION: usize = 48;

/// One entry of `claude`: exactly the seat and its version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct WireVersion {
    pub(crate) email: String,
    pub(crate) version: String,
}

/// What the server took last.
#[derive(Default)]
pub(crate) struct Versions {
    taken: HashMap<String, (String, Instant)>,
}

impl Versions {
    /// The entries for a request now, by seat address: versions that changed since the
    /// server took them, and those of running seats it took [`RESEND`] ago or more. Seats
    /// that are gone are forgotten, so they go at once if they come back.
    pub(crate) fn due(
        &mut self,
        known: &BTreeMap<String, Known>,
        now: Instant,
    ) -> Vec<WireVersion> {
        self.taken.retain(|email, _| known.contains_key(email));
        known
            .iter()
            .filter_map(|(email, known)| {
                let version = known
                    .version
                    .as_deref()
                    .filter(|version| is_valid(version))?;
                let is_due = self.taken.get(email).is_none_or(|(taken, at)| {
                    taken != version || (known.is_up && now >= *at + RESEND)
                });
                is_due.then(|| WireVersion {
                    email: email.clone(),
                    version: version.to_owned(),
                })
            })
            .collect()
    }

    /// The server took these entries.
    pub(crate) fn taken(&mut self, versions: &[WireVersion], now: Instant) {
        for entry in versions {
            self.taken
                .insert(entry.email.clone(), (entry.version.clone(), now));
        }
    }
}

/// Whether the server keeps `version` as it is:
/// `^\d{1,4}\.\d{1,4}\.\d{1,6}([-+.][0-9A-Za-z.-]{1,32})?$`, at most 48 characters, with
/// ASCII digits only.
pub(crate) fn is_valid(version: &str) -> bool {
    fn digits(text: &str, most: usize) -> bool {
        (1..=most).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_digit())
    }
    if version.len() > MAX_VERSION {
        return false;
    }
    let mut parts = version.splitn(3, '.');
    let (Some(major), Some(minor), Some(rest)) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    let end = rest
        .find(|character: char| !character.is_ascii_digit())
        .unwrap_or(rest.len());
    let (patch, suffix) = rest.split_at(end);
    let is_suffix = suffix.is_empty()
        || suffix.strip_prefix(['-', '+', '.']).is_some_and(|tail| {
            (1..=32).contains(&tail.len())
                && tail
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'-')
        });
    digits(major, 4) && digits(minor, 4) && digits(patch, 6) && is_suffix
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use cm_instance::ClaudePlan;

    use super::*;

    const SEAT: &str = "seat@example.com";

    fn seats(entries: &[(&str, Option<&str>, bool)]) -> BTreeMap<String, Known> {
        entries
            .iter()
            .map(|(email, version, is_up)| {
                (
                    (*email).to_owned(),
                    Known {
                        plan: ClaudePlan::default(),
                        version: version.map(str::to_owned),
                        is_up: *is_up,
                    },
                )
            })
            .collect()
    }

    fn sent(entries: &[WireVersion]) -> Vec<(&str, &str)> {
        entries
            .iter()
            .map(|entry| (entry.email.as_str(), entry.version.as_str()))
            .collect()
    }

    #[test]
    fn accepts_only_versions_the_server_keeps() {
        for valid in [
            "2.1.327",
            "0.0.0",
            "9999.9999.999999",
            "2.1.327-beta.1",
            "2.1.327+build-7",
            "2.1.327.4",
            &format!("2.1.327-{}", "a".repeat(32)),
            &format!("9999.9999.99999-{}", "a".repeat(32)),
        ] {
            assert!(is_valid(valid), "{valid}");
        }
        for invalid in [
            "",
            "2.1",
            "2.1.",
            ".1.327",
            "2..327",
            "v2.1.327",
            " 2.1.327",
            "2.1.327 ",
            "2.1.327 (Claude Code)",
            "12345.1.1",
            "1.12345.1",
            "1.1.1234567",
            "2.1.327-",
            "2.1.327_x",
            "2.1.327-a b",
            "２.1.327",
            "2.1.٣٢٧",
            &format!("2.1.327-{}", "a".repeat(33)),
            &format!("9999.9999.999999-{}", "a".repeat(32)),
        ] {
            assert!(!is_valid(invalid), "{invalid:?}");
        }
    }

    #[test]
    fn an_entry_is_exactly_the_seat_and_its_version() {
        let entry = WireVersion {
            email: SEAT.into(),
            version: "2.1.327".into(),
        };
        assert_eq!(
            serde_json::to_value(&entry).unwrap(),
            serde_json::json!({"email": SEAT, "version": "2.1.327"})
        );
    }

    #[test]
    fn a_version_goes_once_then_on_change_and_every_ten_minutes_while_running() {
        let mut versions = Versions::default();
        let start = Instant::now();
        let known = seats(&[(SEAT, Some("2.1.327"), true)]);
        let first = versions.due(&known, start);
        assert_eq!(sent(&first), [(SEAT, "2.1.327")]);
        assert_eq!(
            sent(&versions.due(&known, start)),
            [(SEAT, "2.1.327")],
            "until the server takes it"
        );
        versions.taken(&first, start);
        assert!(versions.due(&known, start).is_empty());
        let almost = start + RESEND - Duration::from_secs(1);
        assert!(versions.due(&known, almost).is_empty());
        assert_eq!(
            sent(&versions.due(&known, start + RESEND)),
            [(SEAT, "2.1.327")]
        );

        let updated = seats(&[(SEAT, Some("2.1.330"), true)]);
        let entries = versions.due(&updated, start + Duration::from_secs(5));
        assert_eq!(sent(&entries), [(SEAT, "2.1.330")]);
        versions.taken(&entries, start + Duration::from_secs(5));
        assert!(
            versions
                .due(&updated, start + Duration::from_secs(6))
                .is_empty()
        );
    }

    #[test]
    fn a_stopped_seat_sends_only_a_change() {
        let mut versions = Versions::default();
        let start = Instant::now();
        let stopped = seats(&[(SEAT, Some("2.1.327"), false)]);
        let first = versions.due(&stopped, start);
        versions.taken(&first, start);
        assert!(versions.due(&stopped, start + RESEND * 3).is_empty());
        let updated = seats(&[(SEAT, Some("2.1.328"), false)]);
        assert_eq!(
            sent(&versions.due(&updated, start + RESEND)),
            [(SEAT, "2.1.328")]
        );
    }

    #[test]
    fn an_unknown_or_invalid_version_is_never_sent() {
        let mut versions = Versions::default();
        let start = Instant::now();
        let known = seats(&[
            (SEAT, Some("2.1.327"), true),
            ("unread@example.com", None, true),
            ("odd@example.com", Some("2.1.327 (Claude Code)"), true),
            (
                "long@example.com",
                Some(&format!("9999.9999.999999-{}", "a".repeat(32))),
                true,
            ),
        ]);
        let first = versions.due(&known, start);
        assert_eq!(sent(&first), [(SEAT, "2.1.327")]);
        versions.taken(&first, start);
        assert!(versions.due(&BTreeMap::new(), start).is_empty());
        assert_eq!(
            sent(&versions.due(&known, start + Duration::from_secs(1))),
            [(SEAT, "2.1.327")],
            "a seat that was gone goes at once"
        );
    }
}
