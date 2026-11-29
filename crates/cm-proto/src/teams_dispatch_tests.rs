use std::collections::HashSet;

use pretty_assertions::assert_eq;
use serde_json::json;

use super::*;
use crate::teams::TeamRolePreset;
use crate::teams_profiles::ProfileClass;
use crate::teams_suggestions::{TeamSuggestion, TeamSuggestionAction, TeamSuggestionState};
use crate::{TeamMemberRef, TeamNewTask, TeamRisk};

fn at() -> Timestamp {
    Timestamp::from_second(1_800_000_000).unwrap()
}

#[test]
fn every_kind_has_exactly_one_preset_role() {
    for kind in WorkKind::ALL {
        let covering: Vec<TeamRolePreset> = TeamRolePreset::ALL
            .into_iter()
            .filter(|preset| preset.default_kinds().contains(&kind))
            .collect();
        assert_eq!(covering.len(), 1, "{kind:?} is covered by {covering:?}");
    }
    assert!(TeamRolePreset::Lead.default_kinds().is_empty());
}

#[test]
fn related_kinds_are_other_kinds_each_once() {
    for kind in WorkKind::ALL {
        let related = kind.related();
        assert!(!related.is_empty(), "{kind:?} has no related kind");
        assert!(!related.contains(&kind), "{kind:?} is related to itself");
        let unique: HashSet<_> = related.iter().collect();
        assert_eq!(
            unique.len(),
            related.len(),
            "{kind:?} repeats a related kind"
        );
    }
    assert_eq!(WorkKind::Docs.related()[0], WorkKind::Chores);
}

#[test]
fn kinds_are_snake_case_on_the_wire() {
    assert_eq!(
        serde_json::to_value(WorkKind::LongContext).unwrap(),
        "long_context"
    );
    assert_eq!(
        serde_json::to_value(WorkKind::UiDesign).unwrap(),
        "ui_design"
    );
    assert_eq!(
        serde_json::to_value(TaskPlatform::LinuxAndMac).unwrap(),
        "linux_and_mac"
    );
    assert_eq!(
        serde_json::to_value(CrossReview::RiskyOrLarge).unwrap(),
        "risky_or_large"
    );
}

#[test]
fn models_fall_in_their_family_and_unknown_claude_is_opus() {
    let claude = |model: Option<&str>| ProfileClass::of(WorkerEngine::Claude, model);
    assert_eq!(claude(Some("claude-sonnet-5")), ProfileClass::ClaudeSonnet);
    assert_eq!(claude(Some("haiku")), ProfileClass::ClaudeHaiku);
    assert_eq!(claude(Some("fable")), ProfileClass::ClaudeOpus);
    assert_eq!(claude(Some("claude-opus-4-8")), ProfileClass::ClaudeOpus);
    assert_eq!(claude(None), ProfileClass::ClaudeOpus);
    assert_eq!(
        ProfileClass::of(WorkerEngine::Codex, Some("gpt-5.5")),
        ProfileClass::Codex
    );
    assert_eq!(
        ProfileClass::of(WorkerEngine::Other, None),
        ProfileClass::General
    );
    assert!(ProfileClass::General.strengths().is_empty());
    assert_eq!(
        WorkerEngine::of(crate::TeamWorkerKind::ClaudeCode),
        WorkerEngine::Claude
    );
}

#[test]
fn a_policy_left_out_is_the_owners_defaults() {
    let policy: TeamDispatchPolicy = serde_json::from_value(json!({})).unwrap();
    assert_eq!(policy, TeamDispatchPolicy::default());
    assert_eq!(policy.cost, CostPreference::Balanced);
    assert!(policy.allow_borrowing && policy.lead_does_small);
    assert_eq!(policy.cross_review, CrossReview::RiskyOrLarge);
    assert_eq!(policy.lead_max_minutes, 10);
    assert_eq!(
        serde_json::to_value(policy).unwrap(),
        json!({
            "cost": "balanced",
            "allowBorrowing": true,
            "crossReview": "risky_or_large",
            "leadDoesSmall": true,
            "leadMaxMinutes": 10,
        })
    );
}

#[test]
fn a_team_from_an_older_daemon_reads_with_default_dispatch() {
    let wire = json!({
        "id": "g7k2ab",
        "folders": [],
        "rules": {"fiveHourSwitches": false, "failuresSwitch": true, "failuresBeforeSwitch": 3},
        "factoryRunning": true,
        "roles": [{
            "id": "coding",
            "preset": "coding",
            "avatar": {"kind": "icon", "icon": "code", "color": "blue"},
            "members": [],
        }],
        "createdAt": "2027-01-15T08:00:00Z",
        "updatedAt": "2027-01-15T08:00:00Z",
    });
    let team: crate::Team = serde_json::from_value(wire).unwrap();
    assert_eq!(team.dispatch, TeamDispatchPolicy::default());
    assert!(team.roles[0].kinds.is_empty() && !team.roles[0].has_own_kinds);
}

#[test]
fn a_task_without_work_is_what_old_apps_send() {
    let old: TeamNewTask =
        serde_json::from_value(json!({"title": "Fix", "task": "Fix it", "role": "coding"}))
            .unwrap();
    assert_eq!(old.work, None);
    let new: TeamNewTask = serde_json::from_value(json!({
        "title": "Decoder",
        "task": "Write the decoder",
        "work": {
            "kind": "algorithm",
            "size": "large",
            "platform": "linux_and_mac",
            "areas": ["crates/codec"],
            "engine": "codex",
            "checks": ["unit"],
            "estimateMinutes": 90,
        },
    }))
    .unwrap();
    let work = new.work.clone().unwrap();
    assert_eq!(work.kind, Some(WorkKind::Algorithm));
    assert_eq!(work.engine, Some(WorkerEngine::Codex));
    assert_eq!(work.estimate_minutes, Some(90));
    assert_eq!(new.role, None);
    let unknown = json!({"title": "x", "task": "y", "work": {"kind": "algorithm", "cmd": "rm"}});
    assert!(serde_json::from_value::<TeamNewTask>(unknown).is_err());
    assert_eq!(
        serde_json::to_value(TeamWork::default()).unwrap(),
        json!({})
    );
}

#[test]
fn placements_name_their_step_and_factors() {
    let placement = TeamPlacement {
        step: TeamFallbackStep::Borrowed,
        role: Some("coding".into()),
        from_role: None,
        kind: Some(WorkKind::Algorithm),
        worker: Some(crate::TeamMemberName {
            worker: TeamMemberRef::Agent("a1cx".into()),
            name: "Codex".into(),
        }),
        factors: vec![
            TeamPlacementFactor::Strength {
                kind: WorkKind::Algorithm,
            },
            TeamPlacementFactor::Headroom {
                percent: 70,
                is_estimate: true,
            },
            TeamPlacementFactor::OwnerOrder,
        ],
        is_pinned: false,
        suggestion: None,
        at: at(),
    };
    let wire = serde_json::to_value(&placement).unwrap();
    assert_eq!(wire["step"], "borrowed");
    assert_eq!(
        wire["factors"],
        json!([
            {"type": "strength", "kind": "algorithm"},
            {"type": "headroom", "percent": 70, "isEstimate": true},
            {"type": "ownerOrder"},
        ])
    );
    assert!(wire.get("isPinned").is_none());
    assert_eq!(
        serde_json::from_value::<TeamPlacement>(wire).unwrap(),
        placement
    );
}

#[test]
fn suggestions_are_tagged_by_type() {
    let suggestion = TeamSuggestion {
        id: "s1abcd".into(),
        team: "g7k2ab".into(),
        goal: Some("o1abcd".into()),
        kind: Some(WorkKind::Algorithm),
        jobs: vec!["t7k2".into()],
        action: TeamSuggestionAction::AddMember {
            role: "coding".into(),
            worker: crate::TeamMemberName {
                worker: TeamMemberRef::Agent("a1cx".into()),
                name: "Codex".into(),
            },
        },
        state: TeamSuggestionState::Open,
        created_at: at(),
        decided_at: None,
    };
    let wire = serde_json::to_value(&suggestion).unwrap();
    assert_eq!(wire["action"]["type"], "addMember");
    assert_eq!(wire["action"]["worker"]["worker"], json!({"agent": "a1cx"}));
    assert_eq!(wire["state"], "open");
    assert_eq!(
        serde_json::from_value::<TeamSuggestion>(wire).unwrap(),
        suggestion
    );
    assert_eq!(
        serde_json::to_value(TeamSuggestionAction::AllowBorrowing).unwrap(),
        json!({"type": "allowBorrowing"})
    );
    assert!(crate::is_suggestion_id("s9x8w7"));
    assert!(!crate::is_suggestion_id("g9x8w7"));
}

#[test]
fn risks_gain_low_and_medium() {
    assert_eq!(serde_json::to_value(TeamRisk::Low).unwrap(), "low");
    assert_eq!(serde_json::to_value(TeamRisk::Medium).unwrap(), "medium");
    assert!(!TeamRisk::Low.is_normal());
}
