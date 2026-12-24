//! What holds work up, and who is told: members that go, work that was discarded, the person
//! stopping a goal, retries that wait for room, disks on their way, what only the person may do.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::{
    CrewClosedHow, CrewEventKind, CrewGoalState, CrewMemberTarget, CrewStopCause, CrewStopReason,
    CrewTaskState, CrewWaitReason, DiskMoveStage, Event, InstanceState, InstanceStatus, Program,
    SendCrewGoal, StatusChanged, TeamMemberRef, UpdateCrewGoal, UpdateCrewProject,
};
use futures::future::BoxFuture;
use jiff::Timestamp;
use pretty_assertions::assert_eq;
use serde_json::json;

use super::play::Played;
use super::{Fixture, fixture};
use crate::crew::actions::By;
use crate::crew::engine::{End, Input, Start};
use crate::crew::git::Landed;
use crate::crew::lead_port::CrewForLead;
use crate::crew::{Crew, Repos, Setup};
use crate::disk_locations::Away;
use crate::disk_move::IN_PROGRESS;
use crate::events::EventBus;
use crate::team::Linux;
use crate::team::integration::tests::local::LocalLinux;
use crate::team::linux::{FolderShare, LinuxCapacity, Process};

#[tokio::test(start_paused = true)]
async fn a_task_whose_member_goes_is_told_of_once() {
    let mut fixture = fixture().await;
    let first = fixture.start("Front").await;
    let run = fixture.engines.next().await;
    run.started("s-1").await;
    let waiting = fixture.start("Front").await;
    hold_front(&fixture, true).await;
    fixture.lead("stop", json!({"task": first})).await.unwrap();
    run.end(End::Stopped);
    fixture.read_news().await;
    let front = fixture.view(&waiting).await.member.unwrap();
    fixture
        .crew
        .remove_member(CrewMemberTarget {
            project: fixture.project.clone(),
            member: front,
        })
        .await
        .unwrap();
    fixture
        .until_that(&waiting, |view| view.next == cm_proto::CrewNext::Lead)
        .await;
    for _ in 0..200 {
        if fixture.news().contains("not in the project any more") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let news = fixture.read_news().await;
    assert!(
        news.contains(&waiting) && news.contains("not in the project any more"),
        "{news}"
    );
    assert!(
        !news.contains(&format!("({first}) waits")),
        "it does not wait"
    );
    fixture.crew.kick();
    tokio::time::sleep(Duration::from_secs(120)).await;
    assert_eq!(fixture.news(), "", "once");
    fixture.restart().await;
    tokio::time::sleep(Duration::from_secs(120)).await;
    assert_eq!(fixture.news(), "");
    fixture
        .lead("move", json!({"task": waiting, "member": "Codex"}))
        .await
        .unwrap();
    assert_eq!(fixture.engines.next().await.spec.task, waiting);
}

#[tokio::test(start_paused = true)]
async fn what_waits_for_discarded_work_is_told_of_and_can_be_changed() {
    let fixture = fixture().await;
    let (first, run) = fixture.playing("Codex").await;
    let second = fixture
        .start_with("Codex", json!({"depends_on": [first]}))
        .await;
    let third = fixture
        .start_with("Codex", json!({"depends_on": [second]}))
        .await;
    fixture.lead("stop", json!({"task": first})).await.unwrap();
    run.end(End::Stopped);
    fixture.until_that(&first, |view| view.chat.is_none()).await;
    fixture.read_news().await;

    // By the person: the lead is woken for it.
    fixture
        .crew
        .close_task_by(&first, CrewClosedHow::Discarded, false, By::You)
        .await
        .unwrap();
    for _ in 0..200 {
        if !fixture.news().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let news = fixture.read_news().await;
    assert!(
        news.contains(&second) && news.contains("was discarded") && !news.contains(&third),
        "{news}"
    );
    let circle = fixture
        .lead("update", json!({"task": second, "depends_on": [third]}))
        .await
        .unwrap_err();
    assert!(circle.contains("wait for this one"), "{circle}");
    let unknown = fixture
        .lead("update", json!({"task": second, "depends_on": ["tzzzzz"]}))
        .await
        .unwrap_err();
    assert!(unknown.contains("no task"), "{unknown}");
    fixture
        .lead("update", json!({"task": second, "depends_on": []}))
        .await
        .unwrap();
    let run = fixture.engines.next().await;
    assert_eq!(run.spec.task, second);
    run.started("s-2").await;

    // By the lead itself: its answer says so.
    fixture.lead("stop", json!({"task": second})).await.unwrap();
    run.end(End::Stopped);
    fixture
        .until_that(&second, |view| view.chat.is_none())
        .await;
    let closed = fixture
        .lead("close", json!({"task": second, "how": "discarded"}))
        .await
        .unwrap();
    assert!(
        closed["next"].as_str().unwrap().contains(&third),
        "{closed}"
    );
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(fixture.news(), "", "nothing it did itself comes back");
    fixture
        .lead("close", json!({"task": third, "how": "discarded"}))
        .await
        .unwrap();
}

#[tokio::test(start_paused = true)]
async fn nothing_asked_for_before_a_goal_was_stopped_begins_after() {
    let fixture = fixture().await;
    let (task, mut run) = fixture.playing("Front").await;
    // A batch under way as the person stops the goal.
    let store = fixture.hold_store();
    let items: Vec<_> = (0..20)
        .map(|number| json!({"title": format!("{number}"), "spec": "x", "member": "Codex"}))
        .collect();
    let crew = std::sync::Arc::clone(&fixture.crew);
    let goal = fixture.goal.clone();
    let starting = tokio::spawn(async move {
        crew.call_lead_tool(&goal, "start", json!({"tasks": items}))
            .await
    });
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
    let stopping = {
        let (crew, goal) = (std::sync::Arc::clone(&fixture.crew), fixture.goal.clone());
        tokio::spawn(async move { crew.stop_goal(&goal).await })
    };
    for _ in 0..50 {
        tokio::task::yield_now().await;
    }
    drop(store);
    stopping.await.unwrap().unwrap();
    let answer = starting.await.unwrap().unwrap();
    let made: Vec<String> = answer["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|task| task["id"].as_str().map(str::to_owned))
        .collect();
    assert_eq!(made.len(), 1, "what had begun: {answer}");
    assert!(
        answer["tasks"][19]["error"]
            .as_str()
            .unwrap()
            .contains("stopped the goal"),
        "{answer}"
    );
    for task in made.iter().chain([&task]) {
        assert_eq!(
            fixture.view(task).await.state,
            CrewTaskState::Stopped,
            "{task}"
        );
    }
    assert!(matches!(run.heard().await, Input::Stop));
    // A turn of its own later begins as ever.
    fixture.start("Codex").await;
    assert_eq!(
        fixture.crew.goal_view(&fixture.goal).unwrap().state,
        CrewGoalState::Starting
    );
}

#[tokio::test(start_paused = true)]
async fn a_retry_waits_for_its_turn_like_any_other() {
    let fixture = fixture().await;
    let (task, run) = fixture.playing("Front").await;
    // It reported, and the same turn failed before it ended.
    let sent = fixture
        .lead("send", json!({"task": task, "text": "And the docs."}))
        .await
        .unwrap();
    assert_eq!(sent["sent"], "next_step");
    fixture
        .member(
            &task,
            "report",
            json!({"outcome": "succeeded", "summary": "x"}),
        )
        .await
        .unwrap();
    hold_front(&fixture, true).await;
    run.end(End::Transient {
        detail: "overloaded".into(),
    });
    tokio::time::sleep(Duration::from_secs(11)).await;
    let view = fixture.until(&task, CrewTaskState::Waiting).await;
    let wait = fixture
        .until_that(&task, |view| view.wait.is_some())
        .await
        .wait
        .unwrap();
    assert_eq!(
        (view.state, wait.reason),
        (CrewTaskState::Waiting, CrewWaitReason::Seat)
    );
    assert!(fixture.engines.is_idle().await, "its card is held");
    hold_front(&fixture, false).await;
    let run = fixture.engines.next().await;
    let Start::Resume {
        message: Some(message),
        ..
    } = &run.spec.start
    else {
        panic!("{:?}", run.spec.start);
    };
    run.started("s-1").await;
    run.delivered(&message.id).await;
    run.turn_ended("the docs too").await;
    fixture.until(&task, CrewTaskState::Done).await;
}

async fn hold_front(fixture: &Fixture, is_held: bool) {
    let project = fixture.crew.project(&fixture.project).unwrap();
    let member = project.member_named("Front").unwrap().id.clone();
    let hold = cm_proto::HoldCrewMember {
        project: fixture.project.clone(),
        member,
        is_held,
    };
    fixture.crew.hold_member(hold).await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn a_goal_lands_on_the_persons_word_once_all_is_done() {
    let fixture = fixture().await;
    let asks = UpdateCrewProject {
        project: fixture.project.clone(),
        ask_before_landing: Some(true),
        ..UpdateCrewProject::default()
    };
    fixture.crew.update_project(asks).await.unwrap();
    let (task, run) = fixture.playing("Codex").await;
    fixture.until_branch().await;
    *fixture.places.landed.lock().unwrap() = Some(Landed::Done {
        into: "main".into(),
        commit: "d".repeat(40),
    });
    let say = async |key: &str| {
        // The store keeps milliseconds.
        std::thread::sleep(Duration::from_millis(5));
        let words = SendCrewGoal {
            goal: fixture.goal.clone(),
            key: key.into(),
            text: "yes, land it".into(),
            images: Vec::new(),
        };
        fixture.crew.send_goal(words).await.unwrap();
        std::thread::sleep(Duration::from_millis(5));
    };
    let land = async || {
        let answer = fixture.lead("land", json!({"agreed": true})).await.unwrap();
        answer["landing"]["state"].as_str().unwrap().to_owned()
    };
    assert_eq!(land().await, "blocked", "the person said nothing");
    say("k1").await;
    assert_eq!(land().await, "blocked", "a task still works");
    fixture
        .member(
            &task,
            "report",
            json!({"outcome": "succeeded", "summary": "x"}),
        )
        .await
        .unwrap();
    run.turn_ended("x").await;
    fixture.until(&task, CrewTaskState::Done).await;
    run.end(End::Stopped);
    assert_eq!(land().await, "blocked", "they said it before it was done");
    // Read only now, it was said then.
    let before = jiff::Timestamp::now() - jiff::SignedDuration::from_secs(60);
    CrewForLead::person_spoke(fixture.crew.as_ref(), &fixture.goal, before);
    assert_eq!(land().await, "blocked", "whenever it is read");
    say("k2").await;
    let unasked = fixture.lead("land", json!({})).await.unwrap();
    assert_eq!(unasked["landing"]["problem"], "ask_first");
    fixture
        .lead("merge", json!({"tasks": [task]}))
        .await
        .unwrap();
    assert_eq!(land().await, "landed");
}

#[tokio::test(start_paused = true)]
async fn a_lead_never_lets_anybody_in_or_changes_who_leads_by_itself() {
    let fixture = fixture().await;
    let propose = async |name: &str, worker: String, lead: bool| {
        let proposed = fixture
            .lead(
                "propose_lineup",
                json!({"intro": "x", "cards": [
                    {"name": name, "worker": worker, "reason": "y", "lead": lead},
                ]}),
            )
            .await
            .unwrap();
        fixture
            .lead("apply_lineup", json!({"lineup": proposed["lineup"]}))
            .await
    };
    fixture
        .store
        .call(|store| {
            super::agent(store, "a0002", "Gemini");
            Ok(())
        })
        .await
        .unwrap();
    let outside = fixture
        .store
        .call(|store| Ok(super::account(store, "Outside")))
        .await
        .unwrap();
    for worker in ["agent:a0002".to_owned(), format!("account:{outside}")] {
        let refused = propose("QA", worker, false).await.unwrap_err();
        assert!(refused.contains("only the person"), "{refused}");
    }
    let boss = format!("account:{}", fixture.account);
    for (worker, lead) in [
        (boss.clone(), false),
        (format!("account:{}", fixture.other), true),
        ("agent:a0001".into(), false),
    ] {
        let refused = propose("Pilot", worker, lead).await.unwrap_err();
        assert!(refused.contains("only the person"), "{refused}");
    }
    propose("Pilot", boss, true).await.unwrap();
    let lucky = format!("account:{}", fixture.other);
    let refused = propose("駕駛員 2", lucky.clone(), true).await.unwrap_err();
    assert!(refused.contains("only the person"), "{refused}");
    propose("QA", "agent:a0001".into(), false).await.unwrap();
    propose("QA 2", lucky, false).await.unwrap();

    // Of those who are not in the project, only who they are.
    let members = fixture.lead("members", json!({})).await.unwrap();
    let outside = members["others"]
        .as_array()
        .unwrap()
        .iter()
        .find(|other| other["worker"] == format!("account:{outside}"))
        .unwrap();
    let keys: Vec<&String> = outside.as_object().unwrap().keys().collect();
    assert_eq!(keys, ["kind", "worker", "worker_name"], "{outside}");
}

#[tokio::test(start_paused = true)]
async fn an_applied_lineup_leaves_the_project_a_lead() {
    let fixture = fixture().await;
    let proposed = fixture
        .lead(
            "propose_lineup",
            json!({"intro": "x", "cards": [
                {"name": "Front", "worker": "agent:a0001", "reason": "y"},
            ]}),
        )
        .await
        .unwrap();
    let apply = async |card| {
        fixture
            .crew
            .apply_lineup(
                proposed["lineup"].as_str().unwrap(),
                Some(vec![card]),
                cm_proto::TeamActor::User,
                None,
            )
            .await
    };
    let lead = cm_proto::TeamMemberRef::Account(fixture.account);
    let refused = apply(super::card("Pilot", lead, 1)).await.unwrap_err();
    assert_eq!(refused.params["reason"], "last_lead");
    let project = fixture.crew.project(&fixture.project).unwrap().view;
    assert!(project.members[0].is_lead, "nothing was changed");
}

#[tokio::test(start_paused = true)]
async fn what_a_stopped_turn_asked_for_merges_closes_and_writes_nothing_after() {
    let fixture = fixture().await;
    let mut done = Vec::new();
    for _ in 0..2 {
        let (task, run) = fixture.playing("Codex").await;
        fixture
            .member(
                &task,
                "report",
                json!({"outcome": "succeeded", "summary": "x"}),
            )
            .await
            .unwrap();
        run.turn_ended("x").await;
        fixture.until(&task, CrewTaskState::Done).await;
        run.end(End::Stopped);
        done.push(task);
    }
    let proposed = fixture
        .lead(
            "propose_lineup",
            json!({"intro": "x", "cards": [
                {"name": "QA", "worker": "agent:a0001", "reason": "y"},
            ]}),
        )
        .await
        .unwrap();
    let before = fixture.crew.stops.call(&fixture.goal);
    fixture.crew.stop_goal(&fixture.goal).await.unwrap();
    for (tool, arguments) in [
        ("merge", json!({"tasks": done})),
        ("close", json!({"task": done[0], "how": "kept"})),
        ("land", json!({})),
        ("apply_lineup", json!({"lineup": proposed["lineup"]})),
        (
            "propose_lineup",
            json!({"intro": "x", "cards": [
                {"name": "QA", "worker": "agent:a0001", "reason": "y"},
            ]}),
        ),
        ("notes", json!({"text": "mine"})),
    ] {
        let call = fixture.crew.stops.same(&before);
        let answer = fixture
            .crew
            .call_lead_tool_as(&fixture.goal, tool, arguments, call)
            .await;
        let said = answer.map_or_else(|error| error, |answer| answer.to_string());
        assert!(said.contains("stopped the goal"), "{tool}: {said}");
    }
    for task in &done {
        assert_eq!(fixture.view(task).await.state, CrewTaskState::Done);
    }
    assert_eq!(fixture.crew.handbook(&fixture.project).unwrap().text, "");
}

#[tokio::test(start_paused = true)]
async fn a_stop_ends_a_merge_of_several_after_the_one_under_way() {
    let fixture = fixture().await;
    let mut done = Vec::new();
    for _ in 0..2 {
        let (task, run) = fixture.playing("Codex").await;
        fixture
            .member(
                &task,
                "report",
                json!({"outcome": "succeeded", "summary": "x"}),
            )
            .await
            .unwrap();
        run.turn_ended("x").await;
        fixture.until(&task, CrewTaskState::Done).await;
        run.end(End::Stopped);
        done.push(task);
    }
    let gate = fixture.places.close_gate();
    let (crew, goal) = (std::sync::Arc::clone(&fixture.crew), fixture.goal.clone());
    let tasks = done.clone();
    let merging = tokio::spawn(async move {
        crew.call_lead_tool(&goal, "merge", json!({"tasks": tasks}))
            .await
    });
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    let (crew, goal) = (std::sync::Arc::clone(&fixture.crew), fixture.goal.clone());
    let stopping = tokio::spawn(async move { crew.stop_goal(&goal).await });
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    gate.add_permits(10);
    stopping.await.unwrap().unwrap();
    let answer = merging.await.unwrap().unwrap();
    assert_eq!(answer["results"][0]["result"], "merged", "{answer}");
    assert_eq!(answer["results"][1]["result"], "refused", "{answer}");
    assert_eq!(fixture.view(&done[1]).await.state, CrewTaskState::Done);
}

#[tokio::test(start_paused = true)]
async fn a_run_that_hears_nothing_is_ended_for_the_pause() {
    let fixture = fixture().await;
    let (task, run) = fixture.playing("Front").await;
    let input = fixture
        .crew
        .edit(&task, |task| {
            task.live.run.as_ref().map(|run| run.input.clone())
        })
        .flatten()
        .unwrap();
    while input.try_send(Input::Stop).is_ok() {}
    fixture.crew.pause_all().await.unwrap();
    let view = fixture.view(&task).await;
    assert_eq!(view.state, CrewTaskState::Waiting);
    assert_eq!(
        view.wait.map(|wait| wait.reason),
        Some(cm_proto::CrewWaitReason::Paused)
    );
    run.end(End::Stopped);
    tokio::time::sleep(std::time::Duration::from_secs(60)).await;
    assert!(fixture.engines.is_idle().await, "it waits for the resume");
    fixture.crew.resume_all().await.unwrap();
    let again = fixture.engines.next().await;
    assert_eq!(again.spec.task, task);
}

#[tokio::test(start_paused = true)]
async fn a_member_gets_only_the_projects_folder_and_the_person_gives_a_wider_one() {
    let fixture = fixture().await;
    let outside = fixture
        .store
        .call(|store| Ok(super::account(store, "Outside")))
        .await
        .unwrap();
    // The project is inside a wider shared folder that its other accounts have.
    let (root, accounts) = (fixture.root.clone(), [fixture.account, fixture.other]);
    let wide = fixture
        .store
        .call(move |store| {
            let narrow = store.list_folders()?.remove(0);
            store.delete_folder(narrow.folder.id)?;
            super::share(store, &root, &accounts);
            Ok(store.list_folders()?.remove(0).folder)
        })
        .await
        .unwrap();
    fixture
        .add("Outside", cm_proto::TeamMemberRef::Account(outside), 1)
        .await;
    let task = fixture.start("Outside").await;
    let view = fixture.view(&task).await;
    assert_eq!(view.next, cm_proto::CrewNext::You);
    let wait = view.wait.unwrap();
    assert_eq!(wait.reason, cm_proto::CrewWaitReason::Folder);
    let wider = wait.wider.unwrap();
    assert_eq!((wider.folder, wider.account), (wide.id, outside));
    assert_eq!(wider.path, wide.path);
    let row = fixture.lead("tasks", json!({})).await.unwrap();
    assert_eq!(row["tasks"][0]["wait"]["reason"], "folder");
    assert!(!row.to_string().contains(&wide.path), "no path: {row}");
    assert!(fixture.places.shared.lock().unwrap().is_empty());

    // One that has the wider folder already works in it.
    let front = fixture.start("Front").await;
    assert_eq!(fixture.engines.next().await.spec.task, front);

    fixture
        .store
        .call(move |store| store.grant_folder_access(wide.id, &[outside], jiff::Timestamp::now()))
        .await
        .unwrap();
    fixture.crew.kick();
    assert_eq!(fixture.engines.next().await.spec.task, task);
}

/// The test's Linux, with the disks of some accounts on their way to another place.
pub(super) struct MovingLinux {
    linux: Arc<LocalLinux>,
    events: EventBus,
    moving: Mutex<Vec<InstanceId>>,
}

impl MovingLinux {
    /// The crew goes on with it.
    pub(super) async fn of(fixture: &mut Fixture) -> Arc<Self> {
        let moving = Arc::new(Self {
            linux: Arc::clone(&fixture.linux),
            events: fixture.events.clone(),
            moving: Mutex::default(),
        });
        let setup = Setup {
            linux: Arc::clone(&moving) as Arc<dyn Linux>,
            ..super::setup(
                &fixture.root,
                &fixture.store,
                &fixture.events,
                &fixture.linux,
            )
        };
        let repos = Arc::clone(&fixture.places) as Arc<dyn Repos>;
        fixture.go_on(Crew::with_repos(setup, repos)).await;
        moving
    }

    pub(super) fn begins(&self, account: InstanceId) {
        self.moving.lock().unwrap().push(account);
        self.tell(account);
    }

    fn ends(&self, account: InstanceId) {
        let mut moving = self.moving.lock().unwrap();
        moving.retain(|other| *other != account);
        drop(moving);
        self.tell(account);
    }

    fn tell(&self, account: InstanceId) {
        let mut status = InstanceStatus::stopped(Timestamp::UNIX_EPOCH);
        status.state = self.state(account);
        let change = StatusChanged {
            instance: account,
            status,
        };
        self.events.publish(Event::InstanceStatus(Box::new(change)));
    }
}

impl Linux for MovingLinux {
    fn prepare(&self, account: InstanceId) -> BoxFuture<'static, Result<(), String>> {
        self.linux.prepare(account)
    }

    fn open(
        &self,
        account: InstanceId,
        program: Program,
        cwd: PathBuf,
        env: Vec<(String, String)>,
        origin: String,
        tools: Option<String>,
    ) -> BoxFuture<'static, Result<Process, String>> {
        self.linux.open(account, program, cwd, env, origin, tools)
    }

    fn state(&self, account: InstanceId) -> InstanceState {
        if self.moving.lock().unwrap().contains(&account) {
            return InstanceState::Moving {
                to: "/Volumes/Disk".into(),
                stage: DiskMoveStage::Copying,
                stages: vec![DiskMoveStage::Copying],
            };
        }
        self.linux.state(account)
    }

    fn is_sign_in_ended(&self, account: InstanceId) -> bool {
        self.linux.is_sign_in_ended(account)
    }

    fn mcp_connections(&self, account: InstanceId) -> usize {
        self.linux.mcp_connections(account)
    }

    fn recheck_sign_in(&self, account: InstanceId) {
        self.linux.recheck_sign_in(account);
    }

    fn running_since(&self, account: InstanceId) -> Option<Timestamp> {
        self.linux.running_since(account)
    }

    fn read_usage(&self, account: InstanceId) -> BoxFuture<'static, Result<Vec<u8>, String>> {
        self.linux.read_usage(account)
    }

    fn share_folder(&self, share: FolderShare) -> BoxFuture<'static, Result<(), String>> {
        self.linux.share_folder(share)
    }

    fn read_capacity(&self, account: InstanceId) -> BoxFuture<'static, Option<LinuxCapacity>> {
        self.linux.read_capacity(account)
    }
}

/// The run cannot start for `why`, nor can the two after it.
async fn never_starts(fixture: &Fixture, mut run: Played, why: &str) {
    let ends = || End::CannotStart { detail: why.into() };
    for _ in 0..2 {
        run.end(ends());
        run = fixture.engines.next().await;
    }
    run.end(ends());
}

/// A task of `member`, who works in Lucky's Linux, that stopped as its disk is on its way.
async fn stopped_for_a_move(fixture: &Fixture, linux: &MovingLinux, member: &str) -> String {
    let (task, run) = fixture.playing(member).await;
    linux.begins(fixture.other);
    never_starts(fixture, run, IN_PROGRESS).await;
    let view = fixture.until(&task, CrewTaskState::Stopped).await;
    assert_eq!(view.stop.unwrap().cause, Some(CrewStopCause::DiskMoving));
    // The lead has heard of it, and the store has it.
    tokio::time::sleep(Duration::from_secs(60)).await;
    task
}

async fn times_tried_again(fixture: &Fixture, task: &str) -> usize {
    let history = fixture.crew.task_detail(task).await.unwrap().history;
    history
        .iter()
        .filter(|event| event.what == CrewEventKind::Retried)
        .count()
}

#[tokio::test(start_paused = true)]
async fn a_task_that_stopped_for_a_move_goes_on_in_its_conversation_once_it_is_over() {
    let mut fixture = fixture().await;
    let linux = MovingLinux::of(&mut fixture).await;
    let task = stopped_for_a_move(&fixture, &linux, "Front").await;
    tokio::time::sleep(Duration::from_secs(600)).await;
    assert!(fixture.engines.is_idle().await, "the disk is on its way");
    // Nobody is asked to send it a message for that.
    let told = fixture.read_news().await;
    assert!(
        told.contains("Next: nothing, it goes on by itself"),
        "{told}"
    );
    let read = fixture.lead("read", json!({"task": task})).await.unwrap();
    let next = read["next"].as_str().unwrap();
    assert!(next.starts_with("Nothing: it goes on by itself"), "{next}");
    let listed = fixture.lead("tasks", json!({})).await.unwrap();
    let next = listed["next"].as_str().unwrap();
    assert!(!next.contains("Send what stopped"), "{next}");
    let woken = fixture.leads.woken.lock().unwrap().len();

    linux.ends(fixture.other);
    let run = fixture.engines.next().await;
    assert_eq!(run.spec.task, task);
    let Start::Resume { session, .. } = &run.spec.start else {
        panic!("{:?}", run.spec.start);
    };
    assert_eq!(session, "s-1");
    run.started("s-1").await;
    tokio::time::sleep(Duration::from_secs(60)).await;
    let news = fixture.news();
    assert!(
        news.contains("(Front) can work again.") && news.contains(&task),
        "{news}"
    );
    let woken_since = fixture.leads.woken.lock().unwrap().len() - woken;
    assert_eq!(woken_since, 0, "it hears of it when it next speaks");
}

#[tokio::test(start_paused = true)]
async fn a_task_whose_place_waits_for_a_move_goes_on_once_it_is_over() {
    let mut fixture = fixture().await;
    let linux = MovingLinux::of(&mut fixture).await;
    // Codex works on this computer; Boss's Linux makes its worktrees.
    *fixture.places.account.lock().unwrap() = Some(fixture.account);
    *fixture.places.fails.lock().unwrap() = Some(IN_PROGRESS.into());
    linux.begins(fixture.account);
    let task = fixture.start("Codex").await;
    // Its tries are 10 and 60 seconds apart.
    tokio::time::sleep(Duration::from_secs(71)).await;
    let view = fixture.until(&task, CrewTaskState::Stopped).await;
    assert_eq!(view.stop.unwrap().cause, Some(CrewStopCause::DiskMoving));
    tokio::time::sleep(Duration::from_secs(600)).await;
    let tried = times_tried_again(&fixture, &task).await;
    assert_eq!(tried, 2, "the disk is on its way");

    *fixture.places.fails.lock().unwrap() = None;
    linux.ends(fixture.account);
    assert_eq!(fixture.engines.next().await.spec.task, task);
}

#[tokio::test(start_paused = true)]
async fn a_task_goes_on_once_for_each_move() {
    let mut fixture = fixture().await;
    let linux = MovingLinux::of(&mut fixture).await;
    let task = stopped_for_a_move(&fixture, &linux, "Front").await;
    linux.ends(fixture.other);
    let run = fixture.engines.next().await;
    never_starts(&fixture, run, IN_PROGRESS).await;
    fixture.until(&task, CrewTaskState::Stopped).await;
    // Any other news of the account is no move that ended.
    linux.tell(fixture.other);
    fixture.crew.kick();
    tokio::time::sleep(Duration::from_secs(600)).await;
    assert!(fixture.engines.is_idle().await, "it went on once for it");

    linux.begins(fixture.other);
    tokio::time::sleep(Duration::from_secs(5)).await;
    linux.ends(fixture.other);
    assert_eq!(fixture.engines.next().await.spec.task, task);
}

#[tokio::test(start_paused = true)]
async fn a_move_that_ended_while_the_daemon_was_away_lets_its_tasks_go_on() {
    let mut fixture = fixture().await;
    let linux = MovingLinux::of(&mut fixture).await;
    let task = stopped_for_a_move(&fixture, &linux, "Front").await;
    // The next daemon finds the account as any other.
    fixture.restart().await;
    assert_eq!(fixture.engines.next().await.spec.task, task);
}

#[tokio::test(start_paused = true)]
async fn a_move_lets_nothing_go_on_that_someone_stopped_or_put_away() {
    let mut fixture = fixture().await;
    let linux = MovingLinux::of(&mut fixture).await;
    let closed = stopped_for_a_move(&fixture, &linux, "Front").await;
    fixture
        .crew
        .close_task_by(&closed, CrewClosedHow::Discarded, false, By::You)
        .await
        .unwrap();
    let given = stopped_for_a_move(&fixture, &linux, "Front").await;
    fixture
        .lead("move", json!({"task": given, "member": "Codex"}))
        .await
        .unwrap();
    let codex = fixture.engines.next().await;
    assert_eq!(codex.spec.task, given);
    codex.started("s-2").await;
    let mut stopped = Vec::new();
    for by in [By::You, By::Lead] {
        let (task, run) = fixture.playing("Front").await;
        run.end(End::CannotStart {
            detail: IN_PROGRESS.into(),
        });
        // Its next try is 10 seconds away.
        tokio::time::sleep(Duration::from_secs(1)).await;
        fixture.crew.stop_task_by(&task, by).await.unwrap();
        stopped.push(task);
    }
    let (missing, run) = fixture.playing("Front").await;
    never_starts(&fixture, run, Away::WORDS).await;
    let view = fixture.until(&missing, CrewTaskState::Stopped).await;
    assert_eq!(view.stop.unwrap().cause, Some(CrewStopCause::DiskMissing));
    stopped.push(missing);
    let lucky = TeamMemberRef::Account(fixture.other);
    let side = fixture.add("Side", lucky, 1).await;
    stopped.push(stopped_for_a_move(&fixture, &linux, "Side").await);
    let gone = CrewMemberTarget {
        project: fixture.project.clone(),
        member: side,
    };
    fixture.crew.remove_member(gone).await.unwrap();

    linux.ends(fixture.other);
    tokio::time::sleep(Duration::from_secs(600)).await;
    assert!(fixture.engines.is_idle().await, "none goes on");
    assert_eq!(fixture.view(&closed).await.state, CrewTaskState::Closed);
    assert_eq!(fixture.view(&given).await.state, CrewTaskState::Working);

    stopped.push(stopped_for_a_move(&fixture, &linux, "Front").await);
    let archive = UpdateCrewGoal {
        goal: fixture.goal.clone(),
        title: None,
        is_archived: Some(true),
        base: None,
    };
    fixture.crew.update_goal(archive).await.unwrap();
    linux.ends(fixture.other);
    tokio::time::sleep(Duration::from_secs(600)).await;
    assert!(fixture.engines.is_idle().await, "its goal was put away");
    for task in &stopped {
        let state = fixture.view(task).await.state;
        assert_eq!(state, CrewTaskState::Stopped, "{task}");
    }
}

#[tokio::test(start_paused = true)]
async fn what_goes_on_after_a_move_waits_for_a_pause() {
    let mut fixture = fixture().await;
    let linux = MovingLinux::of(&mut fixture).await;
    let task = stopped_for_a_move(&fixture, &linux, "Front").await;
    fixture.crew.pause_all().await.unwrap();
    linux.ends(fixture.other);
    let view = fixture.until_that(&task, |view| view.wait.is_some()).await;
    assert_eq!(view.wait.unwrap().reason, CrewWaitReason::Paused);
    tokio::time::sleep(Duration::from_secs(600)).await;
    assert!(fixture.engines.is_idle().await, "all work is paused");
    fixture.crew.resume_all().await.unwrap();
    assert_eq!(fixture.engines.next().await.spec.task, task);
}

#[tokio::test(start_paused = true)]
async fn a_goal_stopped_while_a_disk_moves_stays_stopped() {
    let mut fixture = fixture().await;
    let linux = MovingLinux::of(&mut fixture).await;
    let task = stopped_for_a_move(&fixture, &linux, "Front").await;
    fixture.crew.stop_goal(&fixture.goal).await.unwrap();
    let stop = fixture.view(&task).await.stop.unwrap();
    assert_eq!((stop.reason, stop.cause), (CrewStopReason::ByYou, None));
    linux.ends(fixture.other);
    tokio::time::sleep(Duration::from_secs(600)).await;
    assert!(fixture.engines.is_idle().await, "the person stopped it");
}
