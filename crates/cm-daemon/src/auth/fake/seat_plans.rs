//! `plans` in `POST /v1/monitoring/events`, as the backend takes them (`docs/api.md` §4.14):
//! each seat's Claude plan as the CLI records it. `plans` must be an array of no more
//! entries than `present`, or the whole request is refused; each entry is checked alone and
//! a bad one is skipped. An entry is taken for an address in that request's `present` that
//! is listed and bound to the caller (the first entry per mailbox), and replaces its plan:
//! a value left out is `null`.

use std::collections::HashSet;

use serde::Deserialize;
use serde_json::Value;

use super::failure::Failure;
use super::session::{Caller, checked_email};
use super::state::{State, normalize_email};

const MAX_EMAIL_INPUT: usize = 320;
const MAX_NAME: usize = 64;
const MAX_SEAT_TIER: usize = 32;
const MAX_BILLING_TYPE: usize = 32;
const MAX_RATE_TIER: usize = 32;

/// A seat's plan as the fake keeps it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FakeSeatPlan {
    pub name: Option<String>,
    pub seat_tier: Option<String>,
    pub billing_type: Option<String>,
    pub rate_tier: Option<String>,
    /// How many reports it was taken from.
    pub seen: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Incoming {
    email: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    seat_tier: Option<String>,
    #[serde(default)]
    billing_type: Option<String>,
    #[serde(default)]
    rate_tier: Option<String>,
}

/// The rule on the list as a whole.
pub(super) fn check(plans: &[Value], present: &[String]) -> Result<(), Failure> {
    if plans.len() > present.len() {
        return Err(Failure::invalid(
            "the request body does not have the expected fields and types",
        ));
    }
    Ok(())
}

/// Takes the valid entries for seats the caller reports.
pub(super) fn take(state: &mut State, caller: &Caller, present: &[String], plans: &[Value]) {
    let present: HashSet<String> = present.iter().map(|email| normalize_email(email)).collect();
    let monitoring = &mut state.monitoring;
    let mut done = HashSet::new();
    for (email, mut plan) in plans.iter().filter_map(parse) {
        let is_taken = present.contains(&email)
            && monitoring.mailboxes.contains(&email)
            && monitoring.bound.get(&email) == Some(&caller.user_id)
            && done.insert(email.clone());
        if !is_taken {
            continue;
        }
        plan.seen = monitoring.plans.get(&email).map_or(0, |plan| plan.seen) + 1;
        monitoring.plans.insert(email, plan);
    }
}

fn parse(value: &Value) -> Option<(String, FakeSeatPlan)> {
    let incoming = Incoming::deserialize(value).ok()?;
    if incoming.email.len() > MAX_EMAIL_INPUT {
        return None;
    }
    let plan = FakeSeatPlan {
        name: text(incoming.name, MAX_NAME).ok()?,
        seat_tier: text(incoming.seat_tier, MAX_SEAT_TIER).ok()?,
        billing_type: text(incoming.billing_type, MAX_BILLING_TYPE).ok()?,
        rate_tier: text(incoming.rate_tier, MAX_RATE_TIER).ok()?,
        seen: 0,
    };
    Some((checked_email(&incoming.email).ok()?, plan))
}

/// Without control or disguising characters, trimmed; empty is `None`, too long is invalid.
fn text(value: Option<String>, most: usize) -> Result<Option<String>, ()> {
    let Some(value) = value else {
        return Ok(None);
    };
    let kept: String = value
        .chars()
        .filter(|&character| {
            !character.is_control()
                && !matches!(
                    character,
                    '\u{200B}'..='\u{200F}'
                        | '\u{2028}'..='\u{202E}'
                        | '\u{2060}'..='\u{2069}'
                        | '\u{FEFF}'
                )
        })
        .collect();
    let kept = kept.trim();
    if kept.is_empty() {
        return Ok(None);
    }
    if kept.chars().count() > most {
        return Err(());
    }
    Ok(Some(kept.to_owned()))
}

impl super::FakeAccountServer {
    /// The plan the seat last reported, if any.
    pub fn seat_plan(&self, email: &str) -> Option<FakeSeatPlan> {
        self.lock()
            .monitoring
            .plans
            .get(&normalize_email(email))
            .cloned()
    }
}
