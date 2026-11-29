//! The Claude plan of monitored seats (`docs/monitoring.md`), as Claude Code records it
//! beside the sign-in and the account last read it: it goes in `plans` with a report when it
//! changed since the server took it, and again at least every [`RESEND`] while the seat's
//! Linux runs. Any request is complete without it. A seat whose CLI recorded no plan sends
//! nothing, which leaves the server's as it was.

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use cm_instance::ClaudePlan;
use cm_model::InstanceId;
use serde::Serialize;
use tokio::time::Instant;

use super::list;
use super::saved::{Linux, Seat};
use crate::daemon::Daemon;

/// How often a running seat's plan goes again although it did not change.
pub(crate) const RESEND: Duration = Duration::from_secs(10 * 60);

/// One entry of `plans`: the whole plan, a value left out being `null` to the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WirePlan {
    pub(crate) email: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) seat_tier: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) billing_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) rate_tier: Option<String>,
}

impl WirePlan {
    fn new(email: &str, plan: &ClaudePlan) -> Self {
        Self {
            email: email.to_owned(),
            name: plan.name.clone(),
            seat_tier: plan.seat_tier.clone(),
            billing_type: plan.billing_type.clone(),
            rate_tier: plan.rate_tier.clone(),
        }
    }

    fn plan(&self) -> ClaudePlan {
        ClaudePlan {
            name: self.name.clone(),
            seat_tier: self.seat_tier.clone(),
            billing_type: self.billing_type.clone(),
            rate_tier: self.rate_tier.clone(),
        }
    }
}

/// A seat's plan and Claude Code version as its account last read them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Known {
    pub(crate) plan: ClaudePlan,
    /// What `claude --version` said, unchecked (`versions.rs` checks it).
    pub(crate) version: Option<String>,
    /// Its Linux runs.
    pub(crate) is_up: bool,
}

/// What the server took last.
#[derive(Default)]
pub(crate) struct Plans {
    taken: HashMap<String, (ClaudePlan, Instant)>,
}

impl Plans {
    /// The entries for a request now, by seat address: the plans that changed since the
    /// server took them, and those of running seats it took [`RESEND`] ago or more. Seats
    /// that are gone are forgotten, so they go at once if they come back.
    pub(crate) fn due(&mut self, known: &BTreeMap<String, Known>, now: Instant) -> Vec<WirePlan> {
        self.taken.retain(|email, _| known.contains_key(email));
        known
            .iter()
            .filter(|(email, known)| {
                !known.plan.is_empty()
                    && self.taken.get(*email).is_none_or(|(plan, at)| {
                        *plan != known.plan || (known.is_up && now >= *at + RESEND)
                    })
            })
            .map(|(email, known)| WirePlan::new(email, &known.plan))
            .collect()
    }

    /// The server took these entries.
    pub(crate) fn taken(&mut self, plans: &[WirePlan], now: Instant) {
        for plan in plans {
            self.taken.insert(plan.email.clone(), (plan.plan(), now));
        }
    }
}

/// The plan and version each seat's account last read, by seat address: only a read made
/// while Linux was signed in to that seat counts. Two accounts on one seat give the first
/// one's.
pub(crate) fn known(
    daemon: &Daemon,
    seats: &BTreeMap<InstanceId, Seat>,
) -> BTreeMap<String, Known> {
    let mut known: BTreeMap<String, Known> = BTreeMap::new();
    for (id, seat) in seats {
        let Some(signed_in) = daemon.instances.get(*id).and_then(|handle| {
            handle
                .account()
                .and_then(|account| account.last_signed_in())
        }) else {
            continue;
        };
        if list::normalize(&signed_in.email) != seat.email {
            continue;
        }
        let is_up = seat.linux == Linux::Up;
        known
            .entry(seat.email.clone())
            .and_modify(|known| known.is_up |= is_up)
            .or_insert(Known {
                plan: signed_in.plan,
                version: signed_in.claude_version,
                is_up,
            });
    }
    known
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEAT: &str = "seat@example.com";

    fn team(tier: &str) -> ClaudePlan {
        ClaudePlan {
            name: Some("Team".into()),
            seat_tier: Some(tier.into()),
            billing_type: None,
            rate_tier: None,
        }
    }

    fn seats(entries: &[(&str, ClaudePlan, bool)]) -> BTreeMap<String, Known> {
        entries
            .iter()
            .map(|(email, plan, is_up)| {
                (
                    (*email).to_owned(),
                    Known {
                        plan: plan.clone(),
                        version: None,
                        is_up: *is_up,
                    },
                )
            })
            .collect()
    }

    fn emails(plans: &[WirePlan]) -> Vec<&str> {
        plans.iter().map(|plan| plan.email.as_str()).collect()
    }

    #[test]
    fn an_entry_is_the_whole_plan_without_the_values_the_cli_lacks() {
        let entry = WirePlan::new(SEAT, &team("team_premium"));
        assert_eq!(
            serde_json::to_value(&entry).unwrap(),
            serde_json::json!({"email": SEAT, "name": "Team", "seatTier": "team_premium"})
        );
        let full = ClaudePlan {
            billing_type: Some("stripe_subscription".into()),
            rate_tier: Some("default_claude_max_5x".into()),
            ..team("team_standard")
        };
        assert_eq!(
            serde_json::to_value(WirePlan::new(SEAT, &full)).unwrap(),
            serde_json::json!({
                "email": SEAT,
                "name": "Team",
                "seatTier": "team_standard",
                "billingType": "stripe_subscription",
                "rateTier": "default_claude_max_5x",
            })
        );
        let only_tier = ClaudePlan {
            rate_tier: Some("default_claude_max_20x".into()),
            ..ClaudePlan::default()
        };
        assert!(!only_tier.is_empty());
        assert_eq!(
            serde_json::to_value(WirePlan::new(SEAT, &only_tier)).unwrap(),
            serde_json::json!({"email": SEAT, "rateTier": "default_claude_max_20x"})
        );
    }

    #[test]
    fn a_plan_goes_once_then_on_change_and_every_ten_minutes_while_running() {
        let mut plans = Plans::default();
        let start = Instant::now();
        let known = seats(&[(SEAT, team("team_standard"), true)]);
        let first = plans.due(&known, start);
        assert_eq!(emails(&first), [SEAT]);

        // Until the server takes it, it is due again.
        assert_eq!(emails(&plans.due(&known, start)), [SEAT]);
        plans.taken(&first, start);
        assert!(plans.due(&known, start).is_empty());
        let almost = start + RESEND - Duration::from_secs(1);
        assert!(plans.due(&known, almost).is_empty());
        assert_eq!(emails(&plans.due(&known, start + RESEND)), [SEAT]);

        let changed = seats(&[(SEAT, team("team_premium"), true)]);
        let entries = plans.due(&changed, start + Duration::from_secs(5));
        assert_eq!(entries[0].seat_tier.as_deref(), Some("team_premium"));
        plans.taken(&entries, start + Duration::from_secs(5));
        assert!(
            plans
                .due(&changed, start + Duration::from_secs(6))
                .is_empty()
        );

        let retiered = ClaudePlan {
            rate_tier: Some("default_claude_max_20x".into()),
            ..team("team_premium")
        };
        let entries = plans.due(
            &seats(&[(SEAT, retiered, true)]),
            start + Duration::from_secs(7),
        );
        assert_eq!(
            entries[0].rate_tier.as_deref(),
            Some("default_claude_max_20x"),
            "a new usage tier is a change"
        );
    }

    #[test]
    fn a_stopped_seat_sends_only_a_change() {
        let mut plans = Plans::default();
        let start = Instant::now();
        let stopped = seats(&[(SEAT, team("team_standard"), false)]);
        let first = plans.due(&stopped, start);
        assert_eq!(emails(&first), [SEAT], "never sent yet");
        plans.taken(&first, start);
        assert!(plans.due(&stopped, start + RESEND * 3).is_empty());
        let changed = seats(&[(SEAT, team("team_premium"), false)]);
        assert_eq!(emails(&plans.due(&changed, start + RESEND)), [SEAT]);
    }

    #[test]
    fn seats_without_a_plan_send_nothing_and_gone_seats_start_over() {
        let mut plans = Plans::default();
        let start = Instant::now();
        let both = seats(&[
            (SEAT, team("team_standard"), true),
            ("old-cli@example.com", ClaudePlan::default(), true),
        ]);
        let first = plans.due(&both, start);
        assert_eq!(emails(&first), [SEAT]);
        plans.taken(&first, start);

        assert!(plans.due(&BTreeMap::new(), start).is_empty());
        assert_eq!(
            emails(&plans.due(&both, start + Duration::from_secs(1))),
            [SEAT],
            "a seat that was gone goes at once"
        );
    }
}
