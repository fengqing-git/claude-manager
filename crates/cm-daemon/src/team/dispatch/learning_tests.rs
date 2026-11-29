//! Phase 3 of dispatch without a daemon (`docs/team-dispatch.md`〈平台〉、〈成績〉、〈預算〉): the
//! platform as a hard condition and its score, records changing who can do a kind and how it
//! scores, and a team out of hours today. The lab's accounts run in Linux and its agents on
//! this computer.
#![cfg(unix)]

use cm_proto::{
    CostTier, ProfileClass, TaskPlatform, TeamFallbackStep, TeamJobState, TeamMemberName,
    TeamMemberRef, TeamPlacement, TeamPlacementFactor, TeamSuggestionAction, TeamWaitReason,
    TeamWork, WorkKind, WorkPlatform,
};
use jiff::Timestamp;
use pretty_assertions::assert_eq;

use super::route_tests::{Lab, TEAM, ask, codex, gemini, lab, work};
use super::{RouteAsk, Routed};
use crate::team::board::tests::entry;
use crate::team::scheduler::plan::{Plan, WorkerKey, plan};
use crate::teams::profiles::this_platform;

fn on(kind: WorkKind, platform: TaskPlatform) -> TeamWork {
    TeamWork {
        platform: Some(platform),
        ..work(kind)
    }
}

fn placed(routed: Result<Routed, String>) -> TeamPlacement {
    match routed {
        Ok(Routed::Placed(placement)) => placement,
        other => panic!("not placed: {other:?}"),
    }
}

fn card(routed: Result<Routed, String>) -> TeamSuggestionAction {
    match routed {
        Ok(Routed::NeedsOwner { ask, .. }) => ask.action,
        other => panic!("no card: {other:?}"),
    }
}

fn offered(action: &TeamSuggestionAction) -> String {
    match action {
        TeamSuggestionAction::AddMember { worker, .. } => worker.name.clone(),
        TeamSuggestionAction::AddRole {
            worker: Some(worker),
            ..
        } => worker.name.clone(),
        other => panic!("nobody offered: {other:?}"),
    }
}

fn opus(lab: &Lab) -> WorkerKey {
    WorkerKey::Account(lab.opus)
}

fn sonnet(lab: &Lab) -> WorkerKey {
    WorkerKey::Account(lab.sonnet)
}

fn placement(step: TeamFallbackStep, role: &str, kind: WorkKind) -> TeamPlacement {
    TeamPlacement {
        step,
        role: Some(role.into()),
        from_role: None,
        kind: Some(kind),
        worker: None,
        factors: Vec::new(),
        is_pinned: false,
        suggestion: None,
        at: Timestamp::UNIX_EPOCH,
    }
}

fn pass(lab: &mut Lab) -> Plan {
    plan(&mut lab.board, &lab.world)
}

fn started(plan: &Plan) -> Vec<(&str, &WorkerKey)> {
    plan.starts
        .iter()
        .map(|planned| (planned.job.as_str(), &planned.worker))
        .collect()
}

fn waiting(lab: &Lab, id: &str) -> cm_proto::TeamWaiting {
    lab.board
        .get(id)
        .and_then(|entry| entry.job.waiting.clone())
        .unwrap_or_else(|| panic!("{id} says why it waits"))
}

fn factors(lab: &Lab, id: &str) -> Vec<TeamPlacementFactor> {
    lab.board
        .get(id)
        .unwrap()
        .job
        .place
        .clone()
        .unwrap()
        .placement
        .unwrap()
        .factors
}

/// A running task of `role` on `worker`.
fn running(lab: &mut Lab, id: &str, role: &str, worker: &WorkerKey) {
    let mut busy = entry(id, lab.lead, lab.lead, TeamJobState::Working);
    match worker {
        WorkerKey::Account(account) => busy.job.helper = Some(*account),
        WorkerKey::Agent(agent) => {
            busy.job.helper = None;
            busy.job.agent = Some(agent.clone());
        }
    }
    busy.job.place = Some(cm_proto::TeamJobPlace {
        team: TEAM.into(),
        role: Some(role.into()),
        goal: None,
        progress: None,
        handovers: 0,
        is_legacy: false,
        work: None,
        placement: None,
        flow: cm_proto::TeamJobFlow::default(),
    });
    lab.board.insert(busy);
}

#[test]
fn routing_only_counts_members_who_build_for_the_tasks_platform() {
    let mut lab = lab();
    lab.add("coding", &opus(&lab), None);
    // In Linux: Opus. On this computer: nobody in 程式設計, Codex would be offered.
    let linux = on(WorkKind::Algorithm, TaskPlatform::Linux);
    assert_eq!(
        placed(lab.route(&ask(Some(&linux)))).step,
        TeamFallbackStep::Role
    );
    let here = match this_platform() {
        WorkPlatform::Windows => TaskPlatform::Windows,
        _ => TaskPlatform::Mac,
    };
    let native = on(WorkKind::Algorithm, here);
    assert_eq!(offered(&card(lab.route(&ask(Some(&native))))), "Codex");
    // With host builds Opus builds here too.
    lab.host_builds(&opus(&lab));
    assert_eq!(
        placed(lab.route(&ask(Some(&native)))).role.as_deref(),
        Some("coding")
    );
    // Written once for Linux and Mac: one of the two is enough to take it.
    let mut fresh = super::route_tests::lab();
    fresh.add("coding", &codex(), None);
    let both = on(WorkKind::Algorithm, TaskPlatform::LinuxAndMac);
    match this_platform() {
        WorkPlatform::Mac => assert_eq!(
            placed(fresh.route(&ask(Some(&both)))).role.as_deref(),
            Some("coding")
        ),
        _ => assert!(fresh.route(&ask(Some(&both))).is_err()),
    }
}

#[test]
fn a_platform_this_computer_never_serves_is_refused_and_so_is_a_named_member_that_cannot() {
    let mut lab = lab();
    lab.add("coding", &opus(&lab), None);
    lab.add("coding", &codex(), None);
    let (never, error) = match this_platform() {
        WorkPlatform::Windows => (
            TaskPlatform::Mac,
            "this computer is a Windows PC: nobody here can build or test for mac",
        ),
        _ => (
            TaskPlatform::Windows,
            "this computer is a Mac: nobody here can build or test for windows",
        ),
    };
    let refused = on(WorkKind::Algorithm, never);
    assert_eq!(lab.route(&ask(Some(&refused))).unwrap_err(), error);
    // `delegate` naming a member that cannot build there.
    let opus_ref = TeamMemberRef::Account(lab.opus);
    let here = on(
        WorkKind::Docs,
        match this_platform() {
            WorkPlatform::Windows => TaskPlatform::Windows,
            _ => TaskPlatform::Mac,
        },
    );
    let error = lab
        .route(&RouteAsk {
            worker: Some(&opus_ref),
            ..ask(Some(&here))
        })
        .unwrap_err();
    assert!(
        error.starts_with("Opus cannot build or test on "),
        "{error}"
    );
    let codex_ref = TeamMemberRef::Agent(super::route_tests::CODEX.into());
    let linux = on(WorkKind::Docs, TaskPlatform::Linux);
    let error = lab
        .route(&RouteAsk {
            worker: Some(&codex_ref),
            ..ask(Some(&linux))
        })
        .unwrap_err();
    assert_eq!(error, "Codex cannot build or test on linux");
    // Any platform: as before.
    let any = work(WorkKind::Docs);
    let named = placed(lab.route(&RouteAsk {
        worker: Some(&codex_ref),
        ..ask(Some(&any))
    }));
    assert_eq!(named.step, TeamFallbackStep::Named);
}

#[test]
fn the_card_offers_who_builds_for_the_platform_the_better_platform_first() {
    let mut lab = lab();
    // 程式設計 has only Opus, in Linux: a task for this computer needs someone else.
    lab.add("coding", &opus(&lab), None);
    lab.set_profile(&codex(), &[WorkKind::Backend], Some(CostTier::High));
    lab.set_profile(&sonnet(&lab), &[WorkKind::Backend], Some(CostTier::Medium));
    let here = match this_platform() {
        WorkPlatform::Windows => TaskPlatform::Windows,
        _ => TaskPlatform::Mac,
    };
    let small = TeamWork {
        size: Some(cm_proto::TaskSize::Small),
        ..on(WorkKind::Backend, here)
    };
    // Sonnet builds here too and costs less, but Codex runs here.
    lab.host_builds(&sonnet(&lab));
    assert_eq!(offered(&card(lab.route(&ask(Some(&small))))), "Codex");
    // In Linux only Sonnet builds.
    let linux = TeamWork {
        size: Some(cm_proto::TaskSize::Small),
        ..on(WorkKind::Backend, TaskPlatform::Linux)
    };
    lab.role_mut("coding").members.clear();
    lab.refresh();
    assert_eq!(offered(&card(lab.route(&ask(Some(&linux))))), "Sonnet");
}

#[test]
fn the_scheduler_holds_to_the_platform_unless_the_person_placed_the_task() {
    let mut lab = lab();
    lab.add("coding", &opus(&lab), None);
    let here = match this_platform() {
        WorkPlatform::Windows => TaskPlatform::Windows,
        _ => TaskPlatform::Mac,
    };
    let native = on(WorkKind::Backend, here);
    lab.queued(
        "t0auto",
        "coding",
        Some(native.clone()),
        Some(placement(
            TeamFallbackStep::Role,
            "coding",
            WorkKind::Backend,
        )),
    );
    lab.queued(
        "t0mine",
        "coding",
        Some(native),
        Some(placement(
            TeamFallbackStep::Owner,
            "coding",
            WorkKind::Backend,
        )),
    );
    let plan = pass(&mut lab);
    assert_eq!(started(&plan), [("t0mine", &opus(&lab))]);
    assert_eq!(
        waiting(&lab, "t0auto").reason,
        TeamWaitReason::RoleEmpty,
        "nobody in the role builds there: it is routed again in a while"
    );
}

#[test]
fn p_scores_the_platform_and_codex_still_takes_linux_and_mac_algorithms() {
    let mut lab = lab();
    lab.add("coding", &opus(&lab), None);
    lab.add("coding", &codex(), None);
    lab.host_builds(&opus(&lab));
    let both = on(WorkKind::Algorithm, TaskPlatform::LinuxAndMac);
    lab.queued(
        "t0alg",
        "coding",
        Some(both),
        Some(placement(
            TeamFallbackStep::Role,
            "coding",
            WorkKind::Algorithm,
        )),
    );
    if this_platform() == WorkPlatform::Mac {
        let plan = pass(&mut lab);
        assert_eq!(started(&plan), [("t0alg", &codex())]);
        assert!(
            !factors(&lab, "t0alg")
                .iter()
                .any(|factor| matches!(factor, TeamPlacementFactor::Platform { .. })),
            "one side only: no platform reason"
        );
    }
    // Frontend for Linux and Mac goes to Opus, which builds on both and says so.
    let mut lab = super::route_tests::lab();
    lab.add("coding", &opus(&lab), None);
    lab.add("coding", &codex(), None);
    lab.host_builds(&opus(&lab));
    lab.queued(
        "t0ui",
        "coding",
        Some(on(WorkKind::Frontend, TaskPlatform::LinuxAndMac)),
        Some(placement(
            TeamFallbackStep::Role,
            "coding",
            WorkKind::Frontend,
        )),
    );
    if this_platform() == WorkPlatform::Mac {
        assert_eq!(started(&pass(&mut lab)), [("t0ui", &opus(&lab))]);
        let said = factors(&lab, "t0ui");
        assert_eq!(
            said[0],
            TeamPlacementFactor::Strength {
                kind: WorkKind::Frontend
            }
        );
        assert!(
            said.contains(&TeamPlacementFactor::Platform {
                platform: WorkPlatform::Mac
            }),
            "{said:?}"
        );
    }
    // A task for Linux alone: Opus runs there.
    let mut lab = super::route_tests::lab();
    lab.add("coding", &opus(&lab), None);
    lab.add("coding", &codex(), None);
    lab.queued(
        "t0lx",
        "coding",
        Some(on(WorkKind::Frontend, TaskPlatform::Linux)),
        Some(placement(
            TeamFallbackStep::Role,
            "coding",
            WorkKind::Frontend,
        )),
    );
    assert_eq!(started(&pass(&mut lab)), [("t0lx", &opus(&lab))]);
    assert!(
        factors(&lab, "t0lx").contains(&TeamPlacementFactor::Platform {
            platform: WorkPlatform::Linux
        })
    );
}

#[test]
fn records_replace_strength_in_the_score_once_three_tasks_count() {
    let mut lab = lab();
    // Sonnet first in the role, Opus second; UI design is Opus's strength, not Sonnet's.
    lab.add("coding", &sonnet(&lab), Some("claude-sonnet-4-5"));
    lab.add("coding", &opus(&lab), None);
    let design = work(WorkKind::UiDesign);
    let task = |lab: &mut Lab, id: &str| {
        lab.queued(
            id,
            "coding",
            Some(design.clone()),
            Some(placement(
                TeamFallbackStep::Role,
                "coding",
                WorkKind::UiDesign,
            )),
        );
    };
    task(&mut lab, "t0one");
    assert_eq!(started(&pass(&mut lab)), [("t0one", &opus(&lab))]);
    assert_eq!(
        factors(&lab, "t0one")[0],
        TeamPlacementFactor::Strength {
            kind: WorkKind::UiDesign
        }
    );
    lab.board.remove("t0one");
    // Two good tasks are not enough to count.
    lab.record(
        &sonnet(&lab),
        ProfileClass::ClaudeSonnet,
        WorkKind::UiDesign,
        2,
        2,
    );
    task(&mut lab, "t0two");
    assert_eq!(started(&pass(&mut lab)), [("t0two", &opus(&lab))]);
    lab.board.remove("t0two");
    // Three: Sonnet's 656 and Opus's three failures (737) put Sonnet ahead.
    lab.record(
        &sonnet(&lab),
        ProfileClass::ClaudeSonnet,
        WorkKind::UiDesign,
        3,
        3,
    );
    lab.record(
        &opus(&lab),
        ProfileClass::ClaudeOpus,
        WorkKind::UiDesign,
        3,
        0,
    );
    task(&mut lab, "t0three");
    assert_eq!(started(&pass(&mut lab)), [("t0three", &sonnet(&lab))]);
    assert_eq!(
        factors(&lab, "t0three")[0],
        TeamPlacementFactor::Record {
            kind: WorkKind::UiDesign,
            first_pass_percent: 100,
            tasks: 3
        }
    );
    // A record on another model's class does not count.
    let mut other = super::route_tests::lab();
    other.add("coding", &sonnet(&other), Some("claude-sonnet-4-5"));
    other.add("coding", &opus(&other), None);
    other.record(
        &sonnet(&other),
        ProfileClass::ClaudeHaiku,
        WorkKind::UiDesign,
        3,
        3,
    );
    task(&mut other, "t0four");
    assert_eq!(started(&pass(&mut other)), [("t0four", &opus(&other))]);
}

#[test]
fn a_poor_record_below_600_gives_neither_strength_nor_record() {
    let mut lab = lab();
    lab.add("coding", &codex(), None);
    // Ten failures in a row, strong or not: C = (1000 × 5 + 300 × 10) / 15 = 533.
    lab.record(&codex(), ProfileClass::Codex, WorkKind::Algorithm, 10, 0);
    lab.queued(
        "t0alg",
        "coding",
        Some(work(WorkKind::Algorithm)),
        Some(placement(
            TeamFallbackStep::Role,
            "coding",
            WorkKind::Algorithm,
        )),
    );
    assert_eq!(started(&pass(&mut lab)), [("t0alg", &codex())]);
    assert!(
        factors(&lab, "t0alg").iter().all(|factor| !matches!(
            factor,
            TeamPlacementFactor::Strength { .. } | TeamPlacementFactor::Record { .. }
        )),
        "{:?}",
        factors(&lab, "t0alg")
    );
}

#[test]
fn a_gemini_with_good_records_becomes_able_to_be_lent_waited_for_and_offered() {
    let mut lab = lab();
    // Nobody covers algorithms or their related kinds; Gemini is in 調研.
    lab.kinds("coding", &[WorkKind::Docs]);
    lab.add("research", &gemini(), None);
    let algorithm = work(WorkKind::Algorithm);
    assert!(
        matches!(
            lab.route(&ask(Some(&algorithm))),
            Ok(Routed::NeedsOwner { .. })
        ),
        "Gemini cannot do algorithms: nobody to lend"
    );
    lab.record(&gemini(), ProfileClass::Gemini, WorkKind::Algorithm, 3, 3);
    let lent = placed(lab.route(&ask(Some(&algorithm))));
    assert_eq!(lent.step, TeamFallbackStep::Borrowed);
    assert_eq!(
        lent.worker,
        Some(TeamMemberName {
            worker: TeamMemberRef::Agent(super::route_tests::GEMINI.into()),
            name: "Gemini".into(),
        })
    );

    // In 程式設計 with Codex busy: the task waits for an able member, and Gemini is one now.
    let mut lab = super::route_tests::lab();
    lab.add("coding", &codex(), None);
    lab.add("coding", &gemini(), None);
    running(&mut lab, "t0busy", "coding", &codex());
    lab.queued(
        "t0alg",
        "coding",
        Some(work(WorkKind::Algorithm)),
        Some(placement(
            TeamFallbackStep::Role,
            "coding",
            WorkKind::Algorithm,
        )),
    );
    assert!(started(&pass(&mut lab)).is_empty());
    assert_eq!(waiting(&lab, "t0alg").reason, TeamWaitReason::WorkersBusy);
    lab.record(&gemini(), ProfileClass::Gemini, WorkKind::Algorithm, 3, 3);
    assert_eq!(started(&pass(&mut lab)), [("t0alg", &gemini())]);

    // The card offers it when nobody is strong at the kind.
    let mut lab = super::route_tests::lab();
    lab.team.dispatch.allow_borrowing = false;
    lab.refresh();
    lab.set_profile(&codex(), &[WorkKind::Docs], None);
    lab.record(&gemini(), ProfileClass::Gemini, WorkKind::Algorithm, 3, 3);
    assert_eq!(offered(&card(lab.route(&ask(Some(&algorithm))))), "Gemini");
}

#[test]
fn old_records_weigh_less_until_they_no_longer_make_a_member_able() {
    let mut lab = lab();
    lab.kinds("coding", &[WorkKind::Docs]);
    lab.add("research", &gemini(), None);
    let algorithm = work(WorkKind::Algorithm);
    // Three clean tasks 30 days ago weigh 1.5: C 576, below 600.
    lab.record_days_ago(
        &gemini(),
        ProfileClass::Gemini,
        WorkKind::Algorithm,
        (3, 3),
        30,
    );
    assert!(matches!(
        lab.route(&ask(Some(&algorithm))),
        Ok(Routed::NeedsOwner { .. })
    ));
    // Six, ten days ago: able.
    lab.record_days_ago(
        &gemini(),
        ProfileClass::Gemini,
        WorkKind::Algorithm,
        (6, 6),
        10,
    );
    assert_eq!(
        placed(lab.route(&ask(Some(&algorithm)))).step,
        TeamFallbackStep::Borrowed
    );
}

#[test]
fn an_escalation_hands_over_only_to_an_able_member_on_the_platform() {
    use crate::team::escalation::another_member;
    let mut lab = lab();
    lab.add("coding", &opus(&lab), None);
    lab.add("coding", &codex(), None);
    let mut task = entry("t0ui", lab.lead, lab.opus, TeamJobState::Review);
    task.job.place = Some(cm_proto::TeamJobPlace {
        team: TEAM.into(),
        role: Some("coding".into()),
        goal: None,
        progress: None,
        handovers: 0,
        is_legacy: false,
        work: Some(work(WorkKind::UiDesign)),
        placement: Some(placement(
            TeamFallbackStep::Role,
            "coding",
            WorkKind::UiDesign,
        )),
        flow: cm_proto::TeamJobFlow::default(),
    });
    assert_eq!(another_member(&task, &lab.world), None, "Codex is not able");
    lab.record(&codex(), ProfileClass::Codex, WorkKind::UiDesign, 3, 3);
    assert_eq!(another_member(&task, &lab.world), Some(codex()));
    // A Linux task: Codex does not build there.
    if let Some(place) = task.job.place.as_mut() {
        place.work = Some(on(WorkKind::UiDesign, TaskPlatform::Linux));
    }
    assert_eq!(another_member(&task, &lab.world), None);
}
