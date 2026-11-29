//! Why a task of a team went where it did (`TeamPlacement`), as 監工 reads it: one line of
//! English with the step of the fallback chain and, once it has one, why its member. Only
//! names, kinds and numbers: nothing a member wrote.

use cm_proto::{TeamFallbackStep, TeamPlacement, TeamPlacementFactor, WorkKind};

use super::Names;
use crate::team::stream;

/// A kind of work as the tools say it: `algorithm`, `ui_design`.
pub(in crate::team) fn kind_word(kind: WorkKind) -> String {
    crate::teams::convert::word(&kind)
}

/// Why a task of a team went where it did, in one line of English: the step of the fallback
/// chain, then why its member, once it has one. Only names, kinds and numbers.
pub(in crate::team) fn placement_reason(placement: &TeamPlacement, names: &Names) -> String {
    let role = placement
        .role
        .as_deref()
        .map_or_else(|| "its role".to_owned(), |role| names.role(role));
    let what = placement
        .kind
        .map_or_else(|| "its work".to_owned(), kind_word);
    let worker = placement
        .worker
        .as_ref()
        .map_or("a member", |worker| worker.name.as_str());
    let mut reason = match placement.step {
        TeamFallbackStep::Named if placement.worker.is_some() => {
            format!("{role}: {worker}, as named")
        }
        TeamFallbackStep::Named => format!("{role}: the role named for it"),
        TeamFallbackStep::Role => format!("{role}: role covers {what}"),
        TeamFallbackStep::RelatedRole => {
            format!("{role}: no role with members covers {what}; this one does related work")
        }
        TeamFallbackStep::Borrowed => {
            format!("borrowed {worker} from {role}: no role with members covers {what}")
        }
        TeamFallbackStep::Lead => {
            format!("small and low risk, and no member can take {what}: the lead does it")
        }
        TeamFallbackStep::NeedsOwner => format!(
            "waits in {role} for the user to act on a suggestion card: no member can take {what}"
        ),
        TeamFallbackStep::Owner if placement.is_pinned => {
            format!("placed by the user in {role}, pinned to {worker}")
        }
        TeamFallbackStep::Owner => format!("placed by the user in {role}"),
    };
    if let Some(from) = &placement.from_role {
        reason.push_str(&format!(
            " ({} has no member who can take it)",
            names.role(from)
        ));
    }
    let factors: Vec<String> = placement
        .factors
        .iter()
        .map(|found| factor(found, names))
        .collect();
    if !factors.is_empty() && placement.step != TeamFallbackStep::Borrowed {
        reason.push_str(&format!("; {worker}: {}", factors.join(", ")));
    } else if !factors.is_empty() {
        reason.push_str(&format!("; {}", factors.join(", ")));
    }
    reason
}

fn factor(factor: &TeamPlacementFactor, names: &Names) -> String {
    use crate::teams::convert::word;
    match factor {
        TeamPlacementFactor::Strength { kind } => format!("strong at {}", kind_word(*kind)),
        TeamPlacementFactor::Record {
            kind,
            first_pass_percent,
            tasks,
        } => format!(
            "{first_pass_percent}% of its {tasks} {} tasks passed the first review",
            kind_word(*kind)
        ),
        TeamPlacementFactor::Headroom {
            percent,
            is_estimate: true,
        } => format!("about {percent}% usage left"),
        TeamPlacementFactor::Headroom { percent, .. } => format!("{percent}% usage left"),
        TeamPlacementFactor::Cost { tier, preference } => format!(
            "{} cost suits the team's {} preference",
            word(tier),
            word(preference)
        ),
        TeamPlacementFactor::Continuity { job } => match names.title(job) {
            Some(title) => format!("did \"{}\"", stream::clean(title, 80)),
            None => "did an earlier task it builds on".into(),
        },
        TeamPlacementFactor::OwnerOrder => "first in the user's order".into(),
        TeamPlacementFactor::OnlyChoice => "the only member who can take it".into(),
        TeamPlacementFactor::Engine { engine } => format!("the task asked for {}", word(engine)),
        TeamPlacementFactor::Platform { platform } => format!("builds for {}", word(platform)),
        TeamPlacementFactor::LightLoad => "little running now".into(),
    }
}
