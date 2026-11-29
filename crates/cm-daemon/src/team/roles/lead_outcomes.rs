//! What `create_tasks` and `delegate` answer for each task, in the order 監工 gave them
//! (`docs/team-dispatch.md`〈工具〉): `placed` or `borrowed` with why, `do_it_yourself` with no
//! task, or `needs_owner` with what its suggestion card asks. A card's question names the
//! role or kind it needs, never an account or agent outside the team.

use cm_proto::{
    TaskPlatform, TeamFallbackStep, TeamPlacement, TeamSuggestion, TeamSuggestionAction,
    TeamSuggestionState, WorkKind,
};
use serde_json::{Value, json};

use crate::team::roles::create::Handed;
use crate::team::roles::duty;
use crate::team::tools::view::{self, Names, kind_word};

/// How 監工 passes on what waits for the user.
const TELL: &str = "Tell the user in one sentence, naming the task by its title (never its \
    number); do not hand it out again or poll for it";

/// The answer for the task at `at` (from 0) of the call, from where it stands now.
pub(super) fn row(at: usize, handed: &Handed, names: &Names) -> Value {
    let (job, card) = match handed {
        Handed::Lead { placement, after } => return lead_row(at, placement, after, names),
        Handed::Queued { job, card } => (job, card),
    };
    let mut row = view::row(job, names);
    row["job"] = json!(job.id);
    if let Some(object) = row.as_object_mut() {
        object.remove("placement");
    }
    let Some(placement) = job
        .place
        .as_ref()
        .and_then(|place| place.placement.as_ref())
    else {
        row["outcome"] = json!("placed");
        return row;
    };
    match placement.step {
        TeamFallbackStep::NeedsOwner => {
            row["outcome"] = json!("needs_owner");
            let platform = job
                .place
                .as_ref()
                .and_then(|place| place.work.as_ref())
                .and_then(|work| work.platform);
            row["ask"] = json!(waiting(placement, card.as_deref(), platform, names));
            if let Some(card) = card.as_deref()
                && card.state != TeamSuggestionState::Dismissed
            {
                row["suggestion"] = json!(card.id);
            }
        }
        TeamFallbackStep::Borrowed => {
            row["outcome"] = json!("borrowed");
            row["reason"] = json!(view::placement_reason(placement, names));
        }
        _ => {
            row["outcome"] = json!("placed");
            row["reason"] = json!(view::placement_reason(placement, names));
        }
    }
    row
}

/// 監工 does the task itself, once what it depends on is accepted.
fn lead_row(at: usize, placement: &TeamPlacement, after: &[String], names: &Names) -> Value {
    let what = placement
        .kind
        .map_or_else(|| "this work".to_owned(), kind_word);
    let mut row = json!({"outcome": "do_it_yourself", "task": at + 1});
    if after.is_empty() {
        row["reason"] = json!(format!(
            "it is small and low risk, and no member can take {what}: do it yourself now, then \
             report to the user as usual"
        ));
    } else {
        let after: Vec<String> = after
            .iter()
            .map(|task| {
                if task.starts_with('#') {
                    task.clone()
                } else {
                    names.get(task)
                }
            })
            .collect();
        row["reason"] = json!(format!(
            "it is small and low risk, and no member can take {what}: do it yourself once {} \
             are accepted, then report to the user as usual",
            after.join(", ")
        ));
        row["after"] = json!(after);
    }
    row
}

/// What a task waiting for the user waits on, for 監工 to pass on.
fn waiting(
    placement: &TeamPlacement,
    card: Option<&TeamSuggestion>,
    platform: Option<TaskPlatform>,
    names: &Names,
) -> String {
    let role = placement
        .role
        .as_deref()
        .map_or_else(|| "its role".to_owned(), |role| names.role(role));
    match card {
        None => format!(
            "no member can take it, and Claude Manager could not make the card that asks the \
             user; it waits for a member in {role}. {TELL}"
        ),
        Some(card) if card.state == TeamSuggestionState::Dismissed => "no member can take \
            it, and the user declined adding one for this earlier; it waits until the user \
            changes the team. Do not ask the user again; tell them in one sentence that it \
            waits, naming the task by its title (never its number), and do not hand it out \
            again or poll for it"
            .to_owned(),
        Some(card) => format!(
            "{}. {TELL}",
            asked(&card.action, card.kind, platform, names)
        ),
    }
}

/// What a card asks the person, naming what is missing, never who: the kind of work, and where
/// it must work when the task says (`docs/team-dispatch.md`〈遞補與建議卡〉).
fn asked(
    action: &TeamSuggestionAction,
    kind: Option<WorkKind>,
    platform: Option<TaskPlatform>,
    names: &Names,
) -> String {
    let what = kind.map_or_else(|| "this work".to_owned(), kind_word);
    let what = match platform {
        None | Some(TaskPlatform::Any) => what,
        Some(TaskPlatform::LinuxAndMac) => format!("{what} on linux or mac"),
        Some(platform) => format!("{what} on {}", crate::teams::convert::word(&platform)),
    };
    match action {
        TeamSuggestionAction::AddMember { role, .. } => format!(
            "needs a member who can do {what} in {}: a card asks the user to add one",
            names.role(role)
        ),
        TeamSuggestionAction::AddRole { preset, .. } => format!(
            "needs a {} role for {what}, which the team does not have: a card asks the user to \
             add it",
            duty::preset(*preset).0
        ),
        TeamSuggestionAction::AddKind { role, .. } => format!(
            "no role with members takes {what}: a card asks the user to let {} take it",
            names.role(role)
        ),
        TeamSuggestionAction::AllowBorrowing => format!(
            "needs a member who can do {what}: a card asks the user to let other roles lend one"
        ),
        TeamSuggestionAction::OpenLineup { role } => format!(
            "nobody on this computer can do {what}: a card asks the user to add someone{}",
            role.as_deref()
                .map(|role| format!(" to {}", names.role(role)))
                .unwrap_or_default()
        ),
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::{TeamMemberName, TeamMemberRef, TeamRolePreset};
    use jiff::Timestamp;

    use super::*;

    fn card(action: TeamSuggestionAction, state: TeamSuggestionState) -> TeamSuggestion {
        TeamSuggestion {
            id: "sabc12".into(),
            team: "gabc12".into(),
            goal: None,
            kind: Some(WorkKind::Algorithm),
            jobs: vec!["t0001".into()],
            action,
            state,
            created_at: Timestamp::UNIX_EPOCH,
            decided_at: None,
        }
    }

    fn waits_in(role: &str) -> TeamPlacement {
        TeamPlacement {
            step: TeamFallbackStep::NeedsOwner,
            role: Some(role.into()),
            from_role: None,
            kind: Some(WorkKind::Algorithm),
            worker: None,
            factors: Vec::new(),
            is_pinned: false,
            suggestion: Some("sabc12".into()),
            at: Timestamp::UNIX_EPOCH,
        }
    }

    #[test]
    fn a_cards_question_names_what_is_missing_not_who() {
        let names = Names::default();
        let outside = TeamMemberName {
            worker: TeamMemberRef::Agent("a1cx".into()),
            name: "Codex outside".into(),
        };
        let open = |action| card(action, TeamSuggestionState::Open);
        let member = open(TeamSuggestionAction::AddMember {
            role: "coding".into(),
            worker: outside.clone(),
        });
        let text = waiting(&waits_in("coding"), Some(&member), None, &names);
        assert!(
            text.starts_with("needs a member who can do algorithm in coding"),
            "{text}"
        );
        assert!(!text.contains("Codex outside"), "{text}");
        assert!(text.contains("naming the task by its title"), "{text}");
        let role = open(TeamSuggestionAction::AddRole {
            preset: TeamRolePreset::Coding,
            worker: Some(outside),
        });
        let text = waiting(&waits_in("coding"), Some(&role), None, &names);
        assert!(text.contains("needs a Coding role"), "{text}");
        assert!(!text.contains("Codex outside"), "{text}");
        for action in [
            TeamSuggestionAction::AddKind {
                role: "testing".into(),
                kind: WorkKind::Algorithm,
            },
            TeamSuggestionAction::AllowBorrowing,
            TeamSuggestionAction::OpenLineup { role: None },
        ] {
            let text = waiting(&waits_in("coding"), Some(&open(action)), None, &names);
            assert!(text.contains("algorithm"), "{text}");
        }
    }

    #[test]
    fn a_cards_question_names_the_platform_the_task_needs() {
        let names = Names::default();
        let borrow = card(
            TeamSuggestionAction::AllowBorrowing,
            TeamSuggestionState::Open,
        );
        let said = |platform| waiting(&waits_in("coding"), Some(&borrow), platform, &names);
        assert!(
            said(Some(TaskPlatform::Mac)).starts_with("needs a member who can do algorithm on mac"),
            "{}",
            said(Some(TaskPlatform::Mac))
        );
        assert!(
            said(Some(TaskPlatform::LinuxAndMac))
                .starts_with("needs a member who can do algorithm on linux or mac")
        );
        assert!(said(Some(TaskPlatform::Any)).starts_with("needs a member who can do algorithm:"));
        assert_eq!(said(None), said(Some(TaskPlatform::Any)));
    }

    #[test]
    fn a_declined_card_or_none_at_all_is_said_plainly() {
        let names = Names::default();
        let declined = card(
            TeamSuggestionAction::AllowBorrowing,
            TeamSuggestionState::Dismissed,
        );
        let text = waiting(&waits_in("docs"), Some(&declined), None, &names);
        assert!(text.contains("the user declined"), "{text}");
        assert!(text.contains("Do not ask the user again"), "{text}");
        assert!(!text.contains("card asks"), "{text}");
        let text = waiting(&waits_in("docs"), None, None, &names);
        assert!(
            text.contains(
                "could not make the card that asks the user; it waits for a member \
                 in docs"
            ),
            "{text}"
        );
    }

    #[test]
    fn work_the_lead_does_after_other_tasks_says_which() {
        let names = Names::default();
        let placement = TeamPlacement {
            step: TeamFallbackStep::Lead,
            role: None,
            from_role: None,
            kind: Some(WorkKind::Chores),
            worker: None,
            factors: Vec::new(),
            is_pinned: false,
            suggestion: None,
            at: Timestamp::UNIX_EPOCH,
        };
        let row = lead_row(2, &placement, &["#1".into(), "t0007".into()], &names);
        assert_eq!(row["outcome"], "do_it_yourself");
        assert_eq!(row["task"], 3);
        assert_eq!(row["after"], json!(["#1", "t0007"]));
        assert!(
            row["reason"]
                .as_str()
                .unwrap()
                .contains("do it yourself once #1, t0007 are accepted"),
            "{row}"
        );
        let now = lead_row(0, &placement, &[], &names);
        assert!(now.get("after").is_none());
        assert!(
            now["reason"]
                .as_str()
                .unwrap()
                .contains("do it yourself now")
        );
    }
}
