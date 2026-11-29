//! 監工's side of automatic dispatch (`docs/team-dispatch.md`〈監工那一邊〉): what a task says
//! about its work and how it is checked, the four outcomes of `create_tasks` one for one with
//! its tasks, `delegate`'s engine, tasks the user placed, what `roles` shows, and the cards
//! that tasks routed elsewhere leave.

use cm_proto::{
    TeamEligibility, TeamFallbackStep, TeamJobState, TeamMemberName, TeamMemberRef, TeamNewTask,
    TeamPlacement, TeamRisk, TeamSpeaker, TeamSuggestionAction, TeamSuggestionState,
    TeamWorkerKind, WorkKind,
};
use cm_store::{TeamCheckRecord, TeamWorkerProfileRecord, TeamWorkerRecord};
use jiff::Timestamp;
use serde_json::{Value, json};

use super::super::outcomes;
use super::{GOAL, SESSION, created, ok, refused, task, with_team};
use crate::team::dispatch::{Routed, SuggestionAsk};
use crate::team::roles::create::{Dispatch, Handed};
use crate::team::roles::pack::tests::TEAM;
use crate::team::tests::{Fixture, fixture};
use crate::team::tools::view::Names;

pub(super) fn placement(step: TeamFallbackStep, role: Option<&str>) -> TeamPlacement {
    TeamPlacement {
        step,
        role: role.map(str::to_owned),
        from_role: None,
        kind: None,
        worker: None,
        factors: Vec::new(),
        is_pinned: false,
        suggestion: None,
        at: Timestamp::now(),
    }
}

pub(super) fn new_task(title: &str, role: Option<&str>, depends_on: &[&str]) -> TeamNewTask {
    TeamNewTask {
        title: title.into(),
        task: format!("Do {title}"),
        role: role.map(str::to_owned),
        criteria: None,
        priority: None,
        eligibility: None,
        risk: None,
        depends_on: depends_on.iter().map(|id| (*id).to_owned()).collect(),
        base: None,
        model: None,
        effort: None,
        timeout_minutes: None,
        work: None,
    }
}

fn lead_dispatch(fixture: &Fixture) -> Dispatch {
    Dispatch {
        team: TEAM.into(),
        goal: Some(GOAL.into()),
        conversation: Some(SESSION.into()),
        lead: Some(fixture.main),
        by: TeamSpeaker::Leader,
        spawned: None,
    }
}

pub(super) fn lucky(fixture: &Fixture) -> TeamMemberName {
    TeamMemberName {
        worker: TeamMemberRef::Account(fixture.helper),
        name: "Lucky".into(),
    }
}

/// Queues `tasks` as `routed` says, as the router would hand them back.
pub(super) async fn queued(
    fixture: &Fixture,
    tasks: Vec<TeamNewTask>,
    routed: Vec<Routed>,
) -> Result<Vec<Handed>, String> {
    let team = fixture.team.role_team(TEAM).await.unwrap();
    let works = vec![None; tasks.len()];
    let folder = fixture.repo.display().to_string();
    fixture
        .team
        .queue_routed(lead_dispatch(fixture), &team, &folder, tasks, works, routed)
        .await
}

pub(super) async fn rows(fixture: &Fixture, handed: &[Handed]) -> Vec<Value> {
    let caller = crate::team::delegate::Caller::of_lead(
        fixture.main,
        crate::team::roles::lead::LeadCaller {
            team: TEAM.into(),
            goal: GOAL.into(),
            session: SESSION.into(),
        },
    );
    let names = Names::of(&fixture.team, &caller).await;
    handed
        .iter()
        .enumerate()
        .map(|(at, handed)| outcomes::row(at, handed, &names))
        .collect()
}

pub(super) fn job_of(handed: &Handed) -> cm_proto::TeamJob {
    match handed {
        Handed::Queued { job, .. } => (**job).clone(),
        Handed::Lead { .. } => panic!("not queued: {handed:?}"),
    }
}

/// Cards, profiles, the dispatch policy, role kinds and pins are the person's, in the app.
#[test]
fn no_lead_tool_applies_cards_or_changes_dispatch() {
    let tools = super::super::definitions();
    for tool in tools.as_array().unwrap() {
        let name = tool["name"].as_str().unwrap();
        for forbidden in [
            "suggest", "card", "profile", "polic", "kind", "pin", "place",
        ] {
            assert!(!name.contains(forbidden), "{name}");
        }
    }
    let update = tools
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "update_task")
        .unwrap();
    for property in ["pin", "isPinned", "strengths", "cost", "suggestion"] {
        assert!(
            update["inputSchema"]["properties"].get(property).is_none(),
            "{property}"
        );
    }
}

#[tokio::test]
async fn a_task_says_its_kind_size_and_areas_and_keeps_them() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let answer = ok(
        &fixture,
        "create_tasks",
        json!({"tasks": [{"title": "Codec", "role": "coding", "task": "Write the codec",
            "kind": "algorithm", "size": "small", "risk": "medium", "platform": "linux_and_mac",
            "areas": ["./src/codec/", "src/codec", "tests"], "engine": "claude",
            "estimate_minutes": 45}]}),
    )
    .await;
    let row = &answer["jobs"][0];
    assert_eq!(row["outcome"], "placed", "{answer}");
    assert_eq!(row["id"], "T-0001");
    assert!(row.get("number").is_none(), "the id says it");
    assert_eq!(row["reason"], "Coding: the role named for it");
    assert_eq!(row["kind"], "algorithm");
    assert!(row.get("placement").is_none(), "{row}");
    let job = fixture.team.job(row["job"].as_str().unwrap()).unwrap();
    assert_eq!(job.risk, TeamRisk::Medium);
    let place = job.place.unwrap();
    let work = place.work.unwrap();
    assert_eq!(work.kind, Some(WorkKind::Algorithm));
    assert_eq!(work.size, Some(cm_proto::TaskSize::Small));
    assert_eq!(work.areas, ["src/codec", "tests"]);
    assert_eq!(work.estimate_minutes, Some(45));
    assert_eq!(place.placement.unwrap().step, TeamFallbackStep::Named);
    // Kept for the next start of the daemon, the stated risk too.
    let id = job.id.clone();
    let (kept, risks) = fixture
        .store
        .call(move |store| Ok((store.team_job_dispatch(&id)?, store.team_job_risk_levels()?)))
        .await
        .unwrap();
    let kept = kept.unwrap();
    assert!(kept.work.unwrap().contains("src/codec"));
    assert!(kept.placement.unwrap().contains("named"));
    assert_eq!(risks, [(job.id.clone(), "medium".to_owned())]);
    let shown = ok(&fixture, "get_task", json!({"job": job.id})).await;
    assert_eq!(shown["kind"], "algorithm");
    assert_eq!(shown["placement"]["step"], "named");
    assert_eq!(
        shown["placement"]["reason"],
        "Coding: the role named for it"
    );
    let listed = ok(&fixture, "list_tasks", json!({})).await;
    assert_eq!(listed["tasks"][0]["kind"], "algorithm");
}

#[tokio::test]
async fn every_description_check_refuses_the_whole_call() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let good = task("Fine", "coding");
    for (bad, words) in [
        (
            json!({"areas": ["../secrets"]}),
            "not a folder inside the repository",
        ),
        (
            json!({"areas": ["/etc"]}),
            "not a folder inside the repository",
        ),
        (
            json!({"areas": ["src/*"]}),
            "not a folder inside the repository",
        ),
        (json!({"checks": ["cargo test"]}), "not a check id"),
        (
            json!({"checks": ["default"]}),
            "set no check for this project",
        ),
        (
            json!({"estimate_minutes": 0}),
            "the estimate is 1 to 10080 minutes",
        ),
        (json!({"kind": "teleport"}), "arguments are not valid"),
    ] {
        let mut second = task("Bad", "coding");
        second
            .as_object_mut()
            .unwrap()
            .extend(bad.as_object().unwrap().clone());
        let error = refused(
            &fixture,
            "create_tasks",
            json!({"tasks": [good.clone(), second]}),
        )
        .await;
        assert!(error.contains(words), "{bad}: {error}");
        if !error.starts_with("the arguments") {
            assert!(error.starts_with("task #2: "), "{error}");
        }
    }
    assert!(
        fixture.team.board().entries().next().is_none(),
        "one bad task refuses them all"
    );
    let error = refused(
        &fixture,
        "create_tasks",
        json!({"tasks": [{"title": "X", "task": "Do X", "size": "small"}]}),
    )
    .await;
    assert_eq!(
        error,
        "task #1: give the task a kind, or name the role it goes to (role)"
    );
}

#[tokio::test]
async fn a_check_must_be_one_the_project_allows() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let ids = created(&fixture, json!([task("First", "coding")])).await;
    let folder = fixture.team.job(&ids[0]).unwrap().folder;
    fixture
        .store
        .call(move |store| {
            store.set_teams_check(&TeamCheckRecord {
                team: TEAM.into(),
                folder,
                check_command: Some("just test".into()),
                check_timeout_minutes: 10,
            })
        })
        .await
        .unwrap();
    let answer = ok(
        &fixture,
        "create_tasks",
        json!({"tasks": [{"title": "Checked", "role": "coding", "task": "Do it",
            "checks": ["default", "default"]}]}),
    )
    .await;
    let job = fixture
        .team
        .job(answer["jobs"][0]["job"].as_str().unwrap())
        .unwrap();
    assert_eq!(job.place.unwrap().work.unwrap().checks, ["default"]);
    let error = refused(
        &fixture,
        "create_tasks",
        json!({"tasks": [{"title": "X", "role": "coding", "task": "Do X", "checks": ["lint"]}]}),
    )
    .await;
    assert!(error.contains("its checks are default"), "{error}");
}

#[tokio::test]
async fn the_answer_has_one_outcome_per_task_in_order() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let other = TeamMemberName {
        worker: TeamMemberRef::Account(fixture.other),
        name: "Other".into(),
    };
    let borrowed = TeamPlacement {
        kind: Some(WorkKind::Algorithm),
        worker: Some(other),
        ..placement(TeamFallbackStep::Borrowed, Some("testing"))
    };
    let lead = TeamPlacement {
        kind: Some(WorkKind::Chores),
        ..placement(TeamFallbackStep::Lead, None)
    };
    let mut waiting = new_task("Docs", Some("coding"), &[]);
    waiting.eligibility = Some(TeamEligibility {
        accounts: vec![fixture.helper],
        kinds: vec![TeamWorkerKind::Account],
        ..TeamEligibility::default()
    });
    let add_member = SuggestionAsk {
        kind: Some(WorkKind::Docs),
        action: TeamSuggestionAction::AddMember {
            role: "docs".into(),
            worker: lucky(&fixture),
        },
    };
    let add_role = SuggestionAsk {
        kind: Some(WorkKind::UiDesign),
        action: TeamSuggestionAction::AddRole {
            preset: cm_proto::TeamRolePreset::UiDesign,
            worker: None,
        },
    };
    let handed = queued(
        &fixture,
        vec![
            new_task("Sort", Some("coding"), &[]),
            new_task("Rename", None, &[]),
            waiting,
            new_task("Build", Some("coding"), &["#1"]),
            new_task("Screens", None, &[]),
        ],
        vec![
            Routed::Placed(borrowed),
            Routed::Lead(lead),
            Routed::NeedsOwner {
                placement: placement(TeamFallbackStep::NeedsOwner, Some("docs")),
                ask: add_member,
            },
            Routed::Placed(placement(TeamFallbackStep::Named, Some("coding"))),
            Routed::NeedsOwner {
                placement: placement(TeamFallbackStep::NeedsOwner, Some("ui_design")),
                ask: add_role,
            },
        ],
    )
    .await
    .unwrap();
    assert_eq!(handed.len(), 5);
    assert!(matches!(handed[1], Handed::Lead { .. }));
    let jobs: Vec<cm_proto::TeamJob> = [0, 2, 3, 4].map(|at| job_of(&handed[at])).to_vec();
    let numbers: Vec<u32> = jobs.iter().map(|job| job.number).collect();
    assert_eq!(numbers, [1, 2, 3, 4], "only tasks queued take a number");
    assert_eq!(jobs[2].depends_on, [jobs[0].id.clone()]);
    // A task waiting for a card waits in the role the card fills, its card named on it.
    let docs = jobs[1].place.as_ref().unwrap();
    assert_eq!(docs.role.as_deref(), Some("docs"));
    assert!(
        jobs[1].eligibility.accounts.is_empty(),
        "Lucky is not in docs"
    );
    assert_eq!(jobs[1].eligibility.kinds, [TeamWorkerKind::Account]);
    let card = docs.placement.as_ref().unwrap().suggestion.clone().unwrap();
    let screens = jobs[3].place.as_ref().unwrap();
    assert_eq!(
        screens.role.as_deref(),
        Some("ui_design"),
        "a role yet to add"
    );
    let other_card = screens
        .placement
        .as_ref()
        .unwrap()
        .suggestion
        .clone()
        .unwrap();
    assert_ne!(card, other_card);
    let (id, job) = (card.clone(), jobs[1].id.clone());
    let (record, kept) = fixture
        .store
        .call(move |store| {
            Ok((
                store.team_suggestion(&id)?.unwrap(),
                store.team_job_dispatch(&job)?,
            ))
        })
        .await
        .unwrap();
    assert!(record.body.contains(&jobs[1].id), "{}", record.body);
    assert_eq!(record.goal.as_deref(), Some(GOAL));
    assert!(kept.is_some(), "kept with its placement");
    let rows = rows(&fixture, &handed).await;
    assert_eq!(rows[0]["outcome"], "borrowed");
    assert_eq!(
        rows[0]["reason"],
        "borrowed Other from Testing: no role with members covers algorithm"
    );
    assert_eq!(rows[1]["outcome"], "do_it_yourself");
    assert_eq!(rows[1]["task"], 2);
    assert!(rows[1].get("job").is_none());
    assert!(rows[1]["reason"].as_str().unwrap().contains("chores"));
    assert_eq!(rows[2]["outcome"], "needs_owner");
    assert_eq!(rows[2]["suggestion"], card);
    assert_eq!(rows[2]["id"], "T-0002");
    let ask = rows[2]["ask"].as_str().unwrap();
    assert!(
        ask.starts_with("needs a member who can do docs in Docs"),
        "{ask}"
    );
    assert!(!ask.contains("Lucky"), "{ask}");
    assert_eq!(rows[3]["outcome"], "placed");
    assert!(rows[4]["ask"].as_str().unwrap().contains("UI design role"));
    // Each task a card asks the person about has its line in the feed.
    let suggested: Vec<(String, String)> = fixture
        .team
        .recent_activity(TEAM, 100)
        .await
        .into_iter()
        .filter_map(|line| match line.what {
            cm_proto::TeamActivityWhat::Suggested { suggestion, .. } => {
                Some((line.job.unwrap_or_default(), suggestion))
            }
            _ => None,
        })
        .collect();
    assert_eq!(suggested.len(), 2, "{suggested:?}");
    assert!(suggested.contains(&(jobs[1].id.clone(), card.clone())));
    assert!(suggested.contains(&(jobs[3].id.clone(), other_card.clone())));
}

#[tokio::test]
async fn a_task_waiting_on_one_the_lead_does_refuses_the_call() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let error = queued(
        &fixture,
        vec![
            new_task("Coding", Some("coding"), &[]),
            new_task("Rename", None, &[]),
            new_task("Test", Some("coding"), &["#2"]),
        ],
        vec![
            Routed::Placed(placement(TeamFallbackStep::Named, Some("coding"))),
            Routed::Lead(placement(TeamFallbackStep::Lead, None)),
            Routed::Placed(placement(TeamFallbackStep::Named, Some("coding"))),
        ],
    )
    .await
    .unwrap_err();
    assert_eq!(
        error,
        "task #3 depends on #2, which you should do yourself: do #2 first, then hand out #3"
    );
    assert!(fixture.team.board().entries().next().is_none());
    // Nothing queued at all: no number is used up.
    let handed = queued(
        &fixture,
        vec![new_task("Rename", None, &[])],
        vec![Routed::Lead(placement(TeamFallbackStep::Lead, None))],
    )
    .await
    .unwrap();
    assert!(matches!(handed[..], [Handed::Lead { .. }]));
    let ids = created(&fixture, json!([task("Next", "coding")])).await;
    assert_eq!(fixture.team.job(&ids[0]).unwrap().number, 1);
}

#[tokio::test]
async fn delegate_takes_a_description_and_refuses_an_engine_its_member_lacks() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let error = refused(
        &fixture,
        "delegate",
        json!({"role": "testing", "account": "Other", "title": "Fuzz", "task": "Fuzz it",
            "kind": "testing", "engine": "codex"}),
    )
    .await;
    assert_eq!(
        error,
        "Other runs claude, not codex: leave engine out, or name a member that runs it"
    );
    let answer = ok(
        &fixture,
        "delegate",
        json!({"role": "testing", "account": "Other", "title": "Fuzz", "task": "Fuzz it",
            "kind": "testing", "engine": "claude", "areas": ["fuzz/"], "risk": "low"}),
    )
    .await;
    assert_eq!(answer["outcome"], "placed", "{answer}");
    assert_eq!(answer["reason"], "Testing: Other, as named");
    assert!(
        answer["note"].as_str().unwrap().contains("paused"),
        "{answer}"
    );
    let job = fixture.team.job(answer["job"].as_str().unwrap()).unwrap();
    assert_eq!(job.risk, TeamRisk::Low);
    assert_eq!(job.place.unwrap().work.unwrap().areas, ["fuzz"]);
    let error = refused(
        &fixture,
        "delegate",
        json!({"role": "testing", "account": "Other", "title": "X", "task": "Do X",
            "areas": ["a/../../b"]}),
    )
    .await;
    assert!(error.contains("not a folder inside"), "{error}");
}

#[tokio::test]
async fn update_task_checks_a_new_description() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let ids = created(&fixture, json!([task("Build", "coding")])).await;
    let error = refused(
        &fixture,
        "update_task",
        json!({"job": ids[0], "areas": ["/abs"]}),
    )
    .await;
    assert!(error.contains("not a folder inside"), "{error}");
    let error = refused(
        &fixture,
        "update_task",
        json!({"job": ids[0], "checks": ["default"]}),
    )
    .await;
    assert!(error.contains("set no check"), "{error}");
    ok(
        &fixture,
        "update_task",
        json!({"job": ids[0], "kind": "algorithm", "risk": "high"}),
    )
    .await;
    assert_eq!(fixture.team.job(&ids[0]).unwrap().risk, TeamRisk::High);
    // An account's own tasks say nothing of their work.
    fixture
        .team
        .board()
        .insert(crate::team::board::tests::entry(
            "t0009",
            fixture.main,
            fixture.helper,
            TeamJobState::Queued,
        ));
    let (answer, is_error) = fixture
        .call("update_task", json!({"job": "t0009", "kind": "docs"}))
        .await;
    assert!(is_error, "{answer}");
    assert!(
        answer["error"].as_str().unwrap().contains("have no kind"),
        "{answer}"
    );
}

#[tokio::test]
async fn update_task_changes_the_kind_and_routes_it_again() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let ids = created(
        &fixture,
        json!([{"title": "Build", "task": "Do it", "kind": "backend", "areas": ["src"]}]),
    )
    .await;
    ok(
        &fixture,
        "update_task",
        json!({"job": ids[0], "kind": "testing"}),
    )
    .await;
    let place = fixture.team.job(&ids[0]).unwrap().place.unwrap();
    let work = place.work.unwrap();
    assert_eq!(work.kind, Some(WorkKind::Testing));
    assert_eq!(work.areas, ["src"], "the rest stays");
    assert_eq!(place.role.as_deref(), Some("testing"), "routed again");
}

#[tokio::test]
async fn a_task_with_a_kind_needs_no_role() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let answer = ok(
        &fixture,
        "create_tasks",
        json!({"tasks": [
            {"title": "Test", "task": "Test it", "kind": "testing", "size": "medium", "risk": "low"},
            {"title": "Survey", "task": "Compare them", "kind": "research", "size": "medium", "risk": "low"},
            {"title": "Typo", "task": "Fix it", "kind": "chores", "size": "small", "risk": "low",
             "estimate_minutes": 5},
        ]}),
    )
    .await;
    let rows = answer["jobs"].as_array().unwrap();
    assert_eq!(rows.len(), 3, "{answer}");
    assert_eq!(rows[0]["outcome"], "placed");
    assert_eq!(rows[0]["role"], "Testing");
    assert_eq!(rows[1]["outcome"], "needs_owner", "nobody does research");
    assert!(rows[1]["suggestion"].is_string());
    assert_eq!(rows[2]["outcome"], "placed", "Lucky codes chores");
}

#[tokio::test]
async fn a_task_the_user_placed_stays_where_the_user_put_it() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let ids = created(&fixture, json!([task("Build", "coding")])).await;
    for pinned in [false, true] {
        fixture
            .team
            .change(&ids[0], false, |entry| {
                let place = entry.job.place.as_mut().unwrap();
                place.placement = Some(TeamPlacement {
                    is_pinned: pinned,
                    ..placement(
                        if pinned {
                            TeamFallbackStep::Named
                        } else {
                            TeamFallbackStep::Owner
                        },
                        Some("coding"),
                    )
                });
            })
            .await;
        for arguments in [
            json!({"job": ids[0], "role": "testing"}),
            json!({"job": ids[0], "eligibility": {"accounts": ["Lucky"]}}),
            json!({"job": ids[0], "kind": "docs"}),
        ] {
            let error = refused(&fixture, "update_task", arguments.clone()).await;
            assert!(error.contains("placed_by_owner"), "{arguments}: {error}");
        }
        let error = refused(&fixture, "reassign", json!({"job": ids[0], "to": "Lucky"})).await;
        assert!(error.contains("placed_by_owner"), "{error}");
        ok(
            &fixture,
            "update_task",
            json!({"job": ids[0], "title": "Built"}),
        )
        .await;
    }
}

#[tokio::test]
async fn roles_shows_kinds_profiles_and_the_teams_dispatch() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let answer = ok(&fixture, "roles", json!({})).await;
    assert_eq!(
        answer["dispatch"],
        json!({"cost": "balanced", "allowBorrowing": true, "leadDoesSmall": true,
            "leadMaxMinutes": 10})
    );
    let coding = &answer["roles"][0];
    assert_eq!(
        coding["kinds"],
        json!([
            "algorithm",
            "performance",
            "backend",
            "systems",
            "frontend",
            "chores",
            "bulk"
        ])
    );
    // Lucky runs sonnet in 程式設計, as the user set; Other runs Claude Code's own default.
    let lucky = &coding["members"][0]["profile"];
    assert_eq!(lucky["class"], "claude_sonnet");
    assert_eq!(lucky["engine"], "claude");
    assert_eq!(lucky["cost"], "medium");
    assert_eq!(
        lucky["strengths"],
        json!(["backend", "frontend", "testing", "docs"])
    );
    let other = &answer["roles"][1]["members"][1]["profile"];
    assert_eq!(other["class"], "claude_opus");
    assert_eq!(other["platforms"][0], "linux");
    // The user's own setting for Other shows next time.
    let worker = TeamWorkerRecord::Account(fixture.other);
    fixture
        .store
        .call(move |store| {
            store.set_team_worker_profile(&TeamWorkerProfileRecord {
                worker,
                strengths: Some(vec!["review".into(), "testing".into()]),
                cost: Some("low".into()),
                updated_at: Timestamp::now(),
            })
        })
        .await
        .unwrap();
    let answer = ok(&fixture, "roles", json!({})).await;
    let other = &answer["roles"][1]["members"][1]["profile"];
    assert_eq!(other["strengths"], json!(["review", "testing"]));
    assert_eq!(other["cost"], "low");
    assert_eq!(answer["roles"][2]["kinds"], json!(["docs"]));
}

#[tokio::test]
async fn tasks_placed_elsewhere_leave_their_card_and_an_empty_card_is_obsolete() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let ask = || SuggestionAsk {
        kind: Some(WorkKind::Docs),
        action: TeamSuggestionAction::AddMember {
            role: "docs".into(),
            worker: lucky(&fixture),
        },
    };
    let waits = || Routed::NeedsOwner {
        placement: placement(TeamFallbackStep::NeedsOwner, Some("docs")),
        ask: ask(),
    };
    let handed = queued(
        &fixture,
        vec![new_task("One", None, &[]), new_task("Two", None, &[])],
        vec![waits(), waits()],
    )
    .await
    .unwrap();
    let (one, two) = (job_of(&handed[0]).id, job_of(&handed[1]).id);
    let card = |fixture: &Fixture| {
        fixture
            .team
            .job(&one)
            .unwrap()
            .place
            .unwrap()
            .placement
            .unwrap()
            .suggestion
            .unwrap()
    };
    let id = card(&fixture);
    let mut heard = fixture.events.subscribe();
    // A member came: One goes to 程式設計.
    fixture
        .team
        .change(&one, true, |entry| {
            entry.job.place.as_mut().unwrap().placement =
                Some(placement(TeamFallbackStep::Role, Some("coding")));
        })
        .await;
    assert!(fixture.team.keep_dispatch(&one).await);
    crate::teams::dispatch::settle(
        &fixture.store,
        &fixture.events,
        TEAM,
        std::slice::from_ref(&one),
    )
    .await
    .unwrap();
    assert_eq!(
        stored_card(&fixture, &id).await,
        (vec![two.clone()], "open".to_owned())
    );
    // Two is cancelled: nothing waits on the card any more.
    fixture
        .team
        .change(&two, true, |entry| {
            entry.job.state = TeamJobState::Cancelled
        })
        .await;
    crate::teams::dispatch::settle(
        &fixture.store,
        &fixture.events,
        TEAM,
        std::slice::from_ref(&two),
    )
    .await
    .unwrap();
    let (jobs, state) = stored_card(&fixture, &id).await;
    assert!(jobs.is_empty());
    assert_eq!(state, "obsolete");
    let mut told = Vec::new();
    while let Ok(event) = heard.try_recv() {
        if let cm_proto::Event::TeamsSuggestion(card) = event {
            told.push(card.state);
        }
    }
    assert_eq!(
        told,
        [TeamSuggestionState::Open, TeamSuggestionState::Obsolete]
    );
    // Settling nothing changes nothing.
    crate::teams::dispatch::settle(&fixture.store, &fixture.events, TEAM, &[])
        .await
        .unwrap();
}

/// A card's tasks and state as the store keeps them.
pub(super) async fn stored_card(fixture: &Fixture, id: &str) -> (Vec<String>, String) {
    let id = id.to_owned();
    let record = fixture
        .store
        .call(move |store| store.team_suggestion(&id))
        .await
        .unwrap()
        .unwrap();
    let card: cm_proto::TeamSuggestion = serde_json::from_str(&record.body).unwrap();
    (card.jobs, record.state)
}
