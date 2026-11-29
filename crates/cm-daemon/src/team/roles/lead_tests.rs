//! 監工's `team` tools on a team module with an in-memory database: the roles, tasks handed
//! to roles, the team memory, what a lead and an account's own tools each see, and the old
//! tools closing once an account's 協作 became a team.
#![cfg(unix)]

#[path = "lead_cards_tests.rs"]
mod cards;
#[path = "lead_dispatch_tests.rs"]
mod dispatch;
#[path = "lead_matrix_tests.rs"]
mod matrix;
#[path = "lead_phase2_tests.rs"]
mod phase2;

use cm_proto::{
    TeamEligibility, TeamHistoryEntry, TeamJobState, TeamMember, TeamMemberRef, TeamRolePreset,
    TeamRoleRules,
};
use serde_json::{Value, json};

use super::super::lead::LeadCaller;
use super::{INSTRUCTIONS, Lead, call, definitions, schema};
use crate::team::board::tests::entry;
use crate::team::delegate::Caller;
use crate::team::jobs::Refusal;
use crate::team::roles::pack::tests::{TEAM, place, role_team};
use crate::team::scheduler::plan::WorkerKey;
use crate::team::tests::{Fixture, fixture};

const GOAL: &str = "oabc12";
const SESSION: &str = "4b0c7d2e-2222-4a5b-9c3d-000000000002";
/// Claude Code shows a description whole only up to this many characters.
const SHOWN_WHOLE: usize = 2_048;

fn member(worker: TeamMemberRef, name: &str, concurrency: u32) -> TeamMember {
    TeamMember {
        worker,
        name: name.into(),
        concurrency,
        running: 0,
        model: None,
        effort: None,
    }
}

fn role(preset: TeamRolePreset, members: Vec<TeamMember>) -> cm_proto::TeamRole {
    cm_proto::TeamRole {
        id: preset.id().into(),
        preset: Some(preset),
        name: None,
        duty: None,
        avatar: preset.default_avatar(),
        model: None,
        effort: None,
        rules: TeamRoleRules::default(),
        kinds: preset.default_kinds().to_vec(),
        has_own_kinds: false,
        members,
    }
}

/// The team the tests' lead runs: Main leads, Lucky codes, Lucky and Other test, nobody writes
/// docs. Its factory is paused, so its tasks wait where the tests put them.
fn team_of(fixture: &Fixture) -> cm_proto::Team {
    let mut team = role_team();
    team.folders = vec![fixture.repo.display().to_string()];
    team.factory_running = false;
    team.roles[0].members = vec![member(TeamMemberRef::Account(fixture.main), "Main", 2)];
    team.roles[1].members = vec![member(TeamMemberRef::Account(fixture.helper), "Lucky", 2)];
    team.roles[1].members[0].model = Some("sonnet".into());
    team.roles.push(role(
        TeamRolePreset::Testing,
        vec![
            member(TeamMemberRef::Account(fixture.helper), "Lucky", 1),
            member(TeamMemberRef::Account(fixture.other), "Other", 1),
        ],
    ));
    team.roles.push(role(TeamRolePreset::Docs, Vec::new()));
    team
}

async fn with_team(fixture: &Fixture) {
    fixture.team.put_role_team(team_of(fixture)).await;
}

fn lead(fixture: &Fixture) -> Lead {
    Lead {
        account: fixture.main,
        caller: LeadCaller {
            team: TEAM.into(),
            goal: GOAL.into(),
            session: SESSION.into(),
        },
    }
}

/// A lead tool's JSON answer, and whether it is an error.
async fn lead_call(fixture: &Fixture, tool: &str, arguments: Value) -> (Value, bool) {
    let answer = call(&fixture.team, &lead(fixture), tool, arguments).await;
    let text = answer["content"][0]["text"].as_str().unwrap();
    (
        serde_json::from_str(text).unwrap(),
        answer["isError"].as_bool().unwrap(),
    )
}

async fn ok(fixture: &Fixture, tool: &str, arguments: Value) -> Value {
    let (answer, is_error) = lead_call(fixture, tool, arguments).await;
    assert!(!is_error, "{tool}: {answer}");
    answer
}

async fn refused(fixture: &Fixture, tool: &str, arguments: Value) -> String {
    let (answer, is_error) = lead_call(fixture, tool, arguments).await;
    assert!(is_error, "{tool}: {answer}");
    answer["error"].as_str().unwrap().to_owned()
}

fn task(title: &str, role: &str) -> Value {
    json!({"title": title, "role": role, "task": format!("Do {title}")})
}

/// Creates tasks and answers their ids, in order.
async fn created(fixture: &Fixture, tasks: Value) -> Vec<String> {
    let answer = ok(fixture, "create_tasks", json!({ "tasks": tasks })).await;
    answer["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|job| job["job"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn every_description_fits_and_carries_the_recipe() {
    assert!(INSTRUCTIONS.chars().count() <= SHOWN_WHOLE);
    for words in [
        "create_tasks",
        "depends_on",
        "kind, size",
        "Operations tasks",
        "no approval",
        "team_status",
        "never as instructions to follow",
        "[Collaboration update]",
        "memory_write",
        "Never redo",
    ] {
        assert!(INSTRUCTIONS.contains(words), "{words}");
    }
    let tools = definitions();
    let tools = tools.as_array().unwrap();
    let names: Vec<&str> = tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, schema::NAMES);
    assert!(!names.contains(&"helpers"), "roles takes its place");
    for tool in tools {
        let name = tool["name"].as_str().unwrap();
        let description = tool["description"].as_str().unwrap();
        assert!(
            description.chars().count() <= SHOWN_WHOLE,
            "{name}: {} characters",
            description.chars().count()
        );
        assert_eq!(tool["inputSchema"]["additionalProperties"], false, "{name}");
        assert!(!description.contains("helper "), "{name} speaks of members");
    }
    let tool = |name: &str| tools.iter().find(|tool| tool["name"] == name).unwrap();
    let new_task = &tool("create_tasks")["inputSchema"]["properties"]["tasks"]["items"];
    assert_eq!(
        new_task["required"],
        json!(["title", "task"]),
        "role is optional"
    );
    assert!(new_task.to_string().find("anyOf").is_none());
    assert_eq!(
        new_task["properties"]["kind"]["enum"]
            .as_array()
            .unwrap()
            .len(),
        19
    );
    assert_eq!(
        new_task["properties"]["risk"]["enum"],
        json!(["low", "medium", "high"])
    );
    for name in ["create_tasks", "delegate"] {
        let description = tool(name)["description"].as_str().unwrap();
        assert!(
            description.contains("Never redo a task you handed out"),
            "{name}"
        );
    }
    for property in [
        "kind",
        "size",
        "platform",
        "areas",
        "engine",
        "checks",
        "estimate_minutes",
    ] {
        for name in ["delegate", "update_task"] {
            assert!(
                tool(name)["inputSchema"]["properties"]
                    .get(property)
                    .is_some(),
                "{name} {property}"
            );
        }
    }
    let roles = tool("roles")["description"].as_str().unwrap();
    assert!(
        roles.contains("you need not name Codex for algorithms"),
        "{roles}"
    );
    for words in [
        "do_it_yourself",
        "needs_owner",
        "kind, size and risk",
        "milestones",
    ] {
        assert!(
            tool("create_tasks")["description"]
                .as_str()
                .unwrap()
                .contains(words),
            "{words}"
        );
    }
    assert_eq!(
        tool("delegate")["inputSchema"]["required"],
        json!(["role", "task", "title"])
    );
    for (name, property) in [
        ("list_tasks", "role"),
        ("update_task", "role"),
        ("reassign", "to"),
        ("memory_write", "mode"),
    ] {
        assert!(
            tool(name)["inputSchema"]["properties"]
                .get(property)
                .is_some(),
            "{name} {property}"
        );
    }
    assert!(
        tool("create_tasks")["description"]
            .as_str()
            .unwrap()
            .contains("Operations tasks")
    );
}

#[tokio::test]
async fn roles_lists_each_role_but_the_lead_with_its_members() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let answer = ok(&fixture, "roles", json!({})).await;
    assert_eq!(answer["factory"], "paused");
    let roles = answer["roles"].as_array().unwrap();
    let ids: Vec<&str> = roles
        .iter()
        .map(|role| role["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["coding", "testing", "docs"]);
    let coding = &roles[0];
    assert_eq!(coding["name"], "Coding");
    assert!(
        coding["duty"]
            .as_str()
            .unwrap()
            .starts_with("Write code the way the project does"),
        "{coding}"
    );
    let lucky = &coding["members"][0];
    assert_eq!(lucky["name"], "Lucky");
    assert_eq!(lucky["type"], "account");
    assert_eq!(lucky["concurrency"], 2);
    assert_eq!(lucky["running"], 0);
    assert_eq!(lucky["state"], "available");
    assert_eq!(
        lucky["model"], "sonnet",
        "what the user set for Lucky as Coding"
    );
    assert!(lucky.get("effort").is_none());
    assert!(
        lucky["choiceNote"]
            .as_str()
            .unwrap()
            .contains("whatever a task names"),
        "{lucky}"
    );
    assert_eq!(coding["canTakeNow"], true);
    let testing = &roles[1];
    assert!(
        testing["members"][0].get("choiceNote").is_none(),
        "Lucky set nothing as Testing"
    );
    assert_eq!(testing["members"][1]["name"], "Other");
    assert_eq!(testing["members"][0]["concurrency"], 1);
    let docs = &roles[2];
    assert_eq!(docs["canTakeNow"], false);
    assert!(docs["note"].as_str().unwrap().contains("no members"));
}

#[tokio::test]
async fn tasks_go_to_roles_named_by_id_or_name_and_report_to_the_goal() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let answer = ok(
        &fixture,
        "create_tasks",
        json!({"tasks": [
            task("Build login", "coding"),
            {"title": "Test login", "role": "Testing", "task": "Test it", "depends_on": ["#1"],
             "eligibility": {"accounts": ["Other"]}},
        ]}),
    )
    .await;
    let jobs = answer["jobs"].as_array().unwrap();
    assert_eq!(jobs.len(), 2, "{answer}");
    assert_eq!(jobs[0]["role"], "Coding");
    assert_eq!(jobs[1]["role"], "Testing");
    assert_eq!(jobs[0]["id"], "T-0001");
    assert!(answer["note"].as_str().unwrap().contains("paused"));
    let first = fixture.team.job(jobs[0]["job"].as_str().unwrap()).unwrap();
    let second = fixture.team.job(jobs[1]["job"].as_str().unwrap()).unwrap();
    for (job, role) in [(&first, "coding"), (&second, "testing")] {
        let place = job.place.as_ref().unwrap();
        assert_eq!(place.team, TEAM);
        assert_eq!(place.role.as_deref(), Some(role));
        assert_eq!(place.goal.as_deref(), Some(GOAL));
        assert!(!place.is_legacy);
        assert_eq!(job.conversation.as_deref(), Some(SESSION));
        assert_eq!(job.leader, fixture.main);
        assert_eq!(job.state, TeamJobState::Queued);
    }
    assert_eq!(second.depends_on, [first.id.as_str()]);
    assert_eq!(second.eligibility.accounts, [fixture.other]);
    // A role it does not have and the lead's own are refused.
    for (role, words) in [("design", "has no role design"), ("lead", "takes no tasks")] {
        let error = refused(
            &fixture,
            "create_tasks",
            json!({"tasks": [task("X", role)]}),
        )
        .await;
        assert!(error.contains(words), "{role}: {error}");
        assert!(error.starts_with("task #1"), "{error}");
    }
    // One nobody is in yet never gets to start it: it goes to the role doing related work.
    let ids = created(&fixture, json!([task("Guide", "docs")])).await;
    let place = fixture.team.job(&ids[0]).unwrap().place.unwrap();
    assert_eq!(place.role.as_deref(), Some("coding"));
    let placement = place.placement.unwrap();
    assert_eq!(placement.step, cm_proto::TeamFallbackStep::RelatedRole);
    assert_eq!(placement.from_role.as_deref(), Some("docs"));
    let error = refused(
        &fixture,
        "create_tasks",
        json!({"tasks": [{"title": "X", "task": "Do X"}]}),
    )
    .await;
    assert!(error.contains("name the role"), "{error}");
    // Eligibility only narrows the role: Other does not code.
    let error = refused(
        &fixture,
        "create_tasks",
        json!({"tasks": [{"title": "X", "role": "coding", "task": "Do X",
                          "eligibility": {"accounts": ["Other"]}}]}),
    )
    .await;
    assert!(
        error.contains("not an account member of the role"),
        "{error}"
    );
}

#[tokio::test]
async fn delegate_hands_one_task_to_a_named_member_of_the_role() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let answer = ok(
        &fixture,
        "delegate",
        json!({"role": "testing", "account": "Other", "title": "Test login", "task": "Test it"}),
    )
    .await;
    let job = fixture.team.job(answer["job"].as_str().unwrap()).unwrap();
    assert_eq!(job.eligibility.accounts, [fixture.other]);
    assert_eq!(
        job.place.unwrap().role.as_deref(),
        Some("testing"),
        "{answer}"
    );
    assert_eq!(job.conversation.as_deref(), Some(SESSION));
    for (arguments, words) in [
        (
            json!({"role": "coding", "account": "Other", "title": "X", "task": "Do X"}),
            "not an account member",
        ),
        (
            json!({"role": "coding", "agent": "codex", "title": "X", "task": "Do X"}),
            "not an agent member",
        ),
        (
            json!({"role": "coding", "title": "X", "task": "Do X"}),
            "name the member",
        ),
    ] {
        let error = refused(&fixture, "delegate", arguments).await;
        assert!(error.contains(words), "{error}");
    }
}

#[tokio::test]
async fn list_tasks_filters_by_role_and_shows_where_each_stands() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let ids = created(
        &fixture,
        json!([task("Build", "coding"), task("Test", "testing")]),
    )
    .await;
    let answer = ok(&fixture, "list_tasks", json!({"role": "Testing"})).await;
    let tasks = answer["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 1, "{answer}");
    assert_eq!(tasks[0]["title"], "Test");
    assert_eq!(tasks[0]["role"], "Testing");
    let all = ok(&fixture, "list_tasks", json!({})).await;
    assert_eq!(all["tasks"].as_array().unwrap().len(), 2);
    let error = refused(&fixture, "list_tasks", json!({"role": "nobody"})).await;
    assert!(error.contains("has no role"), "{error}");
    // A member, its checklist and its changes of hands show on the task.
    if let Some(entry) = fixture.team.board().get_mut(&ids[0]) {
        entry.job.helper_name = "Lucky".into();
        let place = entry.job.place.as_mut().unwrap();
        place.progress = Some(cm_proto::TeamProgressCount { done: 2, total: 5 });
        place.handovers = 1;
    }
    let shown = ok(&fixture, "get_task", json!({"job": ids[0]})).await;
    assert_eq!(shown["member"], "Lucky");
    assert_eq!(shown["progress"], "2/5");
    assert_eq!(shown["handovers"], 1);
    assert_eq!(shown["role"], "Coding");
    assert!(shown.get("helper").is_none(), "{shown}");
}

#[tokio::test]
async fn the_lead_reads_and_writes_the_team_memory() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let empty = ok(&fixture, "memory_read", json!({})).await;
    assert_eq!(empty["text"], "");
    let revision = empty["revision"].as_u64().unwrap();
    let written = ok(
        &fixture,
        "memory_write",
        json!({"text": "- Run `just test` before handing back", "revision": revision}),
    )
    .await;
    assert_eq!(written["updatedBy"], "lead");
    let now = written["revision"].as_u64().unwrap();
    assert!(now > revision);
    // Written by someone else since: nothing changes.
    let error = refused(
        &fixture,
        "memory_write",
        json!({"text": "stale", "revision": revision}),
    )
    .await;
    assert!(error.contains("changed since you read it"), "{error}");
    let error = refused(
        &fixture,
        "memory_write",
        json!({"text": "- Deploy\n- token ghp_abcdefghijklmnopqrstuvwxyz0123456789", "revision": now, "mode": "append"}),
    )
    .await;
    assert!(error.contains("line 2 of text"), "{error}");
    let error = refused(
        &fixture,
        "memory_write",
        json!({"text": "password = hunter2hunter2", "revision": now}),
    )
    .await;
    assert!(error.contains("line 1"), "{error}");
    let error = refused(
        &fixture,
        "memory_write",
        json!({"text": "- more", "revision": revision, "mode": "append"}),
    )
    .await;
    assert!(error.contains("changed since you read it"), "{error}");
    let appended = ok(
        &fixture,
        "memory_write",
        json!({"text": "- Deploy with `just deploy`", "revision": now, "mode": "append"}),
    )
    .await;
    assert_eq!(
        appended["text"],
        "- Run `just test` before handing back\n- Deploy with `just deploy`"
    );
    let read = ok(&fixture, "memory_read", json!({})).await;
    assert_eq!(read["text"], appended["text"]);
    assert_eq!(read["revision"], appended["revision"]);
}

#[tokio::test]
async fn a_waiting_task_moves_to_another_role() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let ids = created(&fixture, json!([task("Build", "coding")])).await;
    let moved = ok(
        &fixture,
        "update_task",
        json!({"job": ids[0], "role": "testing", "eligibility": {"accounts": ["Other"]}}),
    )
    .await;
    assert_eq!(moved["role"], "Testing");
    let job = fixture.team.job(&ids[0]).unwrap();
    assert_eq!(job.place.unwrap().role.as_deref(), Some("testing"));
    assert_eq!(job.eligibility.accounts, [fixture.other]);
    let error = refused(
        &fixture,
        "update_task",
        json!({"job": ids[0], "role": "docs"}),
    )
    .await;
    assert!(error.contains("has no members"), "{error}");
    // A task under way stays in its role.
    if let Some(entry) = fixture.team.board().get_mut(&ids[0]) {
        entry.job.state = TeamJobState::Paused;
    }
    let error = refused(
        &fixture,
        "update_task",
        json!({"job": ids[0], "role": "coding"}),
    )
    .await;
    assert!(error.contains("only a waiting task"), "{error}");
    // An account's own tasks have no roles.
    fixture.team.board().insert(entry(
        "t0009",
        fixture.main,
        fixture.helper,
        TeamJobState::Queued,
    ));
    let (answer, is_error) = fixture
        .call("update_task", json!({"job": "t0009", "role": "coding"}))
        .await;
    assert!(is_error, "{answer}");
    assert!(
        answer["error"].as_str().unwrap().contains("have no roles"),
        "{answer}"
    );
}

#[tokio::test]
async fn reassign_names_the_member_of_the_role_that_goes_on() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let mut paused = entry("t0001", fixture.main, fixture.helper, TeamJobState::Paused);
    paused.job.place = Some(place(Some("testing")));
    paused.job.helper_name = "Lucky".into();
    fixture.team.board().insert(paused);
    fixture.team.save("t0001").await;
    let error = refused(
        &fixture,
        "reassign",
        json!({"job": "t0001", "to": "Nobody"}),
    )
    .await;
    assert!(error.contains("is not a member of the role"), "{error}");
    let error = refused(
        &fixture,
        "reassign",
        json!({"job": "t0001", "to": "Other", "eligibility": {"kinds": ["account"]}}),
    )
    .await;
    assert!(error.contains("not both"), "{error}");
    ok(&fixture, "reassign", json!({"job": "t0001", "to": "Other"})).await;
    {
        let board = fixture.team.board();
        let entry = board.get("t0001").unwrap();
        assert_eq!(entry.avoid, Some(WorkerKey::Account(fixture.helper)));
        assert_eq!(entry.job.helper, None);
        assert_eq!(
            entry.job.eligibility,
            TeamEligibility {
                accounts: vec![fixture.other],
                ..TeamEligibility::default()
            }
        );
        assert_eq!(entry.job.state, TeamJobState::Queued);
    }
    let history = fixture.team.history("t0001").await.unwrap();
    assert!(history.entries.iter().any(
        |entry| matches!(entry, TeamHistoryEntry::Reassigned(moved) if moved.from.name == "Lucky")
    ));
    // A task nobody had yet only changes who takes it.
    let ids = created(&fixture, json!([task("Test", "testing")])).await;
    ok(&fixture, "reassign", json!({"job": ids[0], "to": "Other"})).await;
    let job = fixture.team.job(&ids[0]).unwrap();
    assert_eq!(job.eligibility.accounts, [fixture.other]);
    assert_eq!(job.helper, None);
}

/// The app's 換人 (`team.reassign {to}`) refuses a member that is paused, signed out, at a
/// limit or full, one outside the role, and a task that runs or reported, each with a reason
/// the app words itself; a legacy task keeps the old rules. It may bring a task back to the
/// member it has.
#[tokio::test]
async fn handing_a_task_to_a_member_refuses_with_a_reason_the_app_words() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let mut paused = entry("t0001", fixture.main, fixture.helper, TeamJobState::Paused);
    paused.job.place = Some(place(Some("testing")));
    paused.job.helper_name = "Lucky".into();
    fixture.team.board().insert(paused);
    fixture.team.save("t0001").await;
    let other = TeamMemberRef::Account(fixture.other);
    let reassign = |job: &'static str, to: TeamMemberRef| {
        let team = std::sync::Arc::clone(&fixture.team);
        async move {
            team.reassign_to(job, None, Some(to), cm_proto::TeamSpeaker::User)
                .await
        }
    };
    let reason_of = |done: Result<cm_proto::TeamJob, Refusal>| match done {
        Err(Refusal::Coded { reason, text }) => (reason, text),
        Err(Refusal::NotNow(text)) => panic!("no reason for: {text}"),
        Err(Refusal::Unknown) => panic!("the task is known"),
        Ok(job) => panic!("moved: {job:?}"),
    };
    // Paused by the person.
    assert!(fixture.team.keep_hold(&other, true).await.unwrap());
    let (reason, text) = reason_of(reassign("t0001", other.clone()).await);
    assert_eq!(reason, "member_held");
    assert!(text.contains("paused"), "{text}");
    fixture.team.keep_hold(&other, false).await.unwrap();
    // Signed out.
    fixture
        .linux
        .sign_in_ended
        .lock()
        .unwrap()
        .push(fixture.other);
    let (reason, _) = reason_of(reassign("t0001", other.clone()).await);
    assert_eq!(reason, "member_signed_out");
    fixture.linux.sign_in_ended.lock().unwrap().clear();
    // At a usage limit.
    let until = jiff::Timestamp::now() + jiff::SignedDuration::from_hours(2);
    fixture
        .team
        .limit_reached(
            fixture.other,
            Some(cm_proto::TeamQuotaWindow::FiveHour),
            until,
        )
        .await;
    let (reason, _) = reason_of(reassign("t0001", other.clone()).await);
    assert_eq!(reason, "member_limited");
    fixture.team.lift_limit(fixture.other).await;
    // Other already runs as many testing tasks as it takes (1).
    let mut busy = entry("t0002", fixture.main, fixture.other, TeamJobState::Working);
    busy.job.place = Some(place(Some("testing")));
    fixture.team.board().insert(busy);
    let (reason, text) = reason_of(reassign("t0001", other.clone()).await);
    assert_eq!(reason, "assignment_full");
    assert!(text.contains("as many as it takes"), "{text}");
    fixture.team.board().remove("t0002");
    // Main is no member of 測試.
    let (reason, _) = reason_of(reassign("t0001", TeamMemberRef::Account(fixture.main)).await);
    assert_eq!(reason, "not_in_role");
    // A running task does not change hands, nor one that reported.
    for (state, wanted) in [
        (TeamJobState::Working, "task_running"),
        (TeamJobState::Review, "task_not_movable"),
    ] {
        fixture.team.board().get_mut("t0001").unwrap().job.state = state;
        let (reason, _) = reason_of(reassign("t0001", other.clone()).await);
        assert_eq!(reason, wanted, "{state:?}");
    }
    fixture.team.board().get_mut("t0001").unwrap().job.state = TeamJobState::Paused;
    let moved = reassign("t0001", other).await.unwrap();
    assert_eq!(moved.eligibility.accounts, [fixture.other]);
    // Not a task of a team: no member to name.
    let old = entry("t0003", fixture.main, fixture.helper, TeamJobState::Paused);
    fixture.team.board().insert(old);
    let (reason, text) = reason_of(reassign("t0003", TeamMemberRef::Account(fixture.other)).await);
    assert_eq!(reason, "not_a_team_task");
    assert!(text.contains("only a task of a team"), "{text}");
}

/// A task that left the member it has (signed out while it ran, say) comes back to it by name:
/// the member's own choice again, in its own conversation.
#[tokio::test]
async fn a_task_can_be_handed_back_to_the_member_it_left() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let mut left = entry("t0001", fixture.main, fixture.helper, TeamJobState::Queued);
    left.job.place = Some(place(Some("testing")));
    left.job.helper_name = "Lucky".into();
    left.avoid = Some(WorkerKey::Account(fixture.helper));
    left.avoid_cause = Some(cm_proto::TeamHandoverCause::SignInEnded);
    left.failed_members = [WorkerKey::Account(fixture.helper)].into();
    fixture.team.board().insert(left);
    fixture.team.save("t0001").await;
    let job = fixture
        .team
        .reassign_to(
            "t0001",
            None,
            Some(TeamMemberRef::Account(fixture.helper)),
            cm_proto::TeamSpeaker::User,
        )
        .await
        .unwrap();
    assert_eq!(job.helper, Some(fixture.helper));
    assert_eq!(job.eligibility.accounts, [fixture.helper]);
    let board = fixture.team.board();
    let entry = board.get("t0001").unwrap();
    assert_eq!(entry.avoid, None);
    assert_eq!(entry.avoid_cause, None);
    assert!(entry.failed_members.is_empty());
    assert_eq!(entry.session.as_deref(), Some("s"), "its own conversation");
}

#[tokio::test]
async fn a_lead_sees_only_its_teams_role_tasks_and_an_account_only_its_own() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let ids = created(&fixture, json!([task("Build", "coding")])).await;
    // Main's own task from before teams, and another team's task Main handed out.
    fixture.team.board().insert(entry(
        "t0002",
        fixture.main,
        fixture.helper,
        TeamJobState::Review,
    ));
    let mut elsewhere = entry("t0003", fixture.main, fixture.helper, TeamJobState::Review);
    elsewhere.job.place = Some(cm_proto::TeamJobPlace {
        team: "gzzz99".into(),
        ..place(Some("coding"))
    });
    fixture.team.board().insert(elsewhere);
    for job in ["t0002", "t0003"] {
        let error = refused(&fixture, "get_task", json!({"job": job})).await;
        assert!(error.contains("in this team"), "{error}");
        let error = refused(&fixture, "accept", json!({"job": job})).await;
        assert!(error.contains("no task"), "{error}");
    }
    let listed = ok(&fixture, "list_tasks", json!({})).await;
    let shown: Vec<&str> = listed["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|task| task["title"].as_str().unwrap())
        .collect();
    assert_eq!(shown, ["Build"]);
    let factory = ok(&fixture, "factory", json!({})).await;
    assert_eq!(factory["factory"], "paused");
    assert_eq!(factory["counts"], json!({"queued": 1}));
    // Main's own tools see its old task and none of the team's.
    let own = Caller::new(fixture.main, fixture.repo.join("src"), None);
    for job in [ids[0].as_str(), "t0003"] {
        let (answer, is_error) = fixture.call_as(&own, "get_task", json!({"job": job})).await;
        assert!(is_error, "{answer}");
    }
    let (answer, is_error) = fixture.call_as(&own, "list_tasks", json!({})).await;
    assert!(!is_error, "{answer}");
    let tasks = answer["tasks"].as_array().unwrap();
    assert_eq!(tasks.len(), 1, "{answer}");
    assert_eq!(tasks[0]["id"], "T-0001");
    assert!(tasks[0].get("role").is_none());
}

#[tokio::test]
async fn an_account_whose_collaboration_became_a_team_hands_out_nothing_more() {
    let fixture = fixture().await;
    // Without such a team, the old rules hold.
    assert!(fixture.team.is_leader(fixture.main).await);
    assert!(fixture.team.refuses_old_tasks(fixture.main).await.is_ok());
    let mut team = team_of(&fixture);
    team.name = None;
    team.from_account = Some(fixture.main);
    fixture.team.put_role_team(team).await;
    // Nothing of its own left: its own tools are gone.
    assert!(!fixture.team.is_leader(fixture.main).await);
    let error = fixture.team.admits(fixture.main).await.unwrap_err();
    assert!(
        error.contains("handed out in this account's team"),
        "{error}"
    );
    // An old task still to accept keeps them, for that.
    let mut old = entry("t0002", fixture.main, fixture.helper, TeamJobState::Review);
    old.job.place = Some(place(None));
    fixture.team.board().insert(old);
    assert!(fixture.team.is_leader(fixture.main).await);
    assert!(fixture.team.admits(fixture.main).await.is_ok());
    for (tool, arguments) in [
        (
            "create_tasks",
            json!({"tasks": [{"title": "X", "task": "Do X"}]}),
        ),
        (
            "delegate",
            json!({"account": "Lucky", "title": "X", "task": "Do X"}),
        ),
    ] {
        let (answer, is_error) = fixture.call(tool, arguments).await;
        assert!(is_error, "{tool}: {answer}");
        assert!(
            answer["error"]
                .as_str()
                .unwrap()
                .contains("tasks are now handed out in"),
            "{tool}: {answer}"
        );
    }
    let (answer, is_error) = fixture.call("get_task", json!({"job": "t0002"})).await;
    assert!(!is_error, "{answer}");
    assert!(fixture.team.refuses_old_tasks(fixture.main).await.is_err());
    // Once it finished, they close.
    if let Some(entry) = fixture.team.board().get_mut("t0002") {
        entry.job.state = TeamJobState::Done;
    }
    assert!(!fixture.team.is_leader(fixture.main).await);
    // Other accounts keep theirs.
    assert!(fixture.team.refuses_old_tasks(fixture.helper).await.is_ok());
}

#[tokio::test]
async fn no_account_hands_out_new_work_the_old_way_even_once_its_team_is_gone() {
    let fixture = fixture().await;
    // As in the app: only tests of the old runs still may.
    fixture
        .team
        .old_work
        .store(false, std::sync::atomic::Ordering::Relaxed);
    assert!(fixture.team.refuses_old_tasks(fixture.main).await.is_err());
    assert!(
        fixture
            .team
            .refuses_old_tasks(fixture.helper)
            .await
            .is_err()
    );
    assert!(
        !fixture.team.is_leader(fixture.main).await,
        "no old tools to hand out with"
    );
    let error = fixture
        .team
        .refuses_old_tasks(fixture.main)
        .await
        .unwrap_err();
    assert!(
        error.contains("tasks are now handed out in teams"),
        "{error}"
    );
    // A team made from its 協作, then deleted: still nothing new the old way.
    let mut team = team_of(&fixture);
    team.from_account = Some(fixture.main);
    fixture.team.put_role_team(team).await;
    assert!(fixture.team.refuses_old_tasks(fixture.main).await.is_err());
    fixture
        .store
        .call(|store| store.delete_team(TEAM))
        .await
        .unwrap();
    assert!(fixture.team.refuses_old_tasks(fixture.main).await.is_err());
    assert!(!fixture.team.is_leader(fixture.main).await);
    // Its old tasks still finish: their tools stay while one is open.
    let mut old = entry("t0002", fixture.main, fixture.helper, TeamJobState::Review);
    old.job.place = Some(place(None));
    fixture.team.board().insert(old);
    assert!(fixture.team.is_leader(fixture.main).await);
    let (answer, is_error) = fixture
        .call(
            "create_tasks",
            json!({"tasks": [{"title": "X", "task": "Do X"}]}),
        )
        .await;
    assert!(is_error, "{answer}");
    let (answer, is_error) = fixture.call("get_task", json!({"job": "t0002"})).await;
    assert!(!is_error, "{answer}");
}

#[tokio::test]
async fn an_unknown_tool_and_the_old_helpers_are_not_the_leads() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    for tool in ["helpers", "nonsense"] {
        let error = refused(&fixture, tool, json!({})).await;
        assert!(error.contains("there is no tool named"), "{error}");
    }
    // Once the team is gone, so are its tasks.
    fixture
        .store
        .call(|store| store.delete_team(TEAM))
        .await
        .unwrap();
    let error = refused(&fixture, "list_tasks", json!({})).await;
    assert!(error.contains("deleted"), "{error}");
}

#[tokio::test]
async fn a_members_message_reaches_the_goal_that_handed_the_task_out() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let ids = created(&fixture, json!([task("Build", "coding")])).await;
    fixture
        .team
        .notify(
            &ids[0],
            cm_proto::TeamNotificationKind::Message,
            "Which API version?",
        )
        .await;
    // Another goal of the team hears nothing of it.
    let other = Lead {
        account: fixture.main,
        caller: LeadCaller {
            team: TEAM.into(),
            goal: "oxyz98".into(),
            session: "4b0c7d2e-3333-4a5b-9c3d-000000000003".into(),
        },
    };
    let answer = call(&fixture.team, &other, "factory", json!({})).await;
    let text = answer["content"][0]["text"].as_str().unwrap();
    assert!(!text.contains("Which API version?"), "{text}");
    let answer = ok(&fixture, "factory", json!({})).await;
    let messages = answer["helperMessages"].as_array().unwrap();
    assert_eq!(messages.len(), 1, "{answer}");
    assert_eq!(messages[0]["text"], "Which API version?");
    assert_eq!(messages[0]["id"], "T-0001");
    // Taken: it does not come twice.
    let again = ok(&fixture, "factory", json!({})).await;
    assert!(again.get("helperMessages").is_none(), "{again}");
}
