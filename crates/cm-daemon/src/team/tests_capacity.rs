//! How much a helper's Linux takes on at once: worktrees made with parallel checkout, tasks
//! that wait for their turn saying where they are in line, and an
//! account short of memory that takes no new task until some frees up.

use std::sync::Arc;
use std::time::Duration;

use cm_proto::{
    TeamJobState, TeamNewTask, TeamNoteKind, TeamPriority, TeamRestReason, TeamSpeaker,
    TeamWaitReason, TeamWorktreeQueue, TeamWorktreeWait,
};
use serde_json::json;
use tokio::sync::Semaphore;

use super::limits::set_task_limit;
use super::{Fixture, fixture, result};
use crate::team::linux::LinuxCapacity;
use crate::team::note::Note;
use crate::team::scheduler::health::SESSION_MEMORY;
use crate::team::testing::FakeClaude;
use crate::team::worktrees::Times;

const MIB: u64 = 1 << 20;

fn new_task(title: &str) -> TeamNewTask {
    TeamNewTask {
        title: title.into(),
        task: "Fix the login test".into(),
        criteria: None,
        priority: Some(TeamPriority::Normal),
        eligibility: None,
        depends_on: Vec::new(),
        base: None,
        model: None,
        effort: None,
        timeout_minutes: None,
        work: None,
        risk: None,
        role: None,
    }
}

fn capacity(available: u64) -> LinuxCapacity {
    LinuxCapacity {
        memory_available: available,
        memory_total: 3918 * MIB,
        cpus: 4,
        sessions: 5,
    }
}

impl Fixture {
    async fn queue_in_repo(&self, count: usize) -> Vec<String> {
        let tasks = (0..count).map(|n| new_task(&format!("Fix {n}"))).collect();
        let folder = self.repo.join("src");
        self.team
            .create_tasks(
                self.main,
                folder.to_str().unwrap(),
                tasks,
                TeamSpeaker::Leader,
            )
            .await
            .unwrap()
            .into_iter()
            .map(|job| job.id)
            .collect()
    }

    fn hold_worktrees(&self) -> Arc<Semaphore> {
        self.team.worktrees.set_times(Times {
            limit: Duration::from_secs(30),
            pause: Duration::from_millis(10),
            budget: Duration::from_secs(120),
        });
        let gate = Arc::new(Semaphore::new(0));
        *self.linux.worktree_gate.lock().unwrap() = Some(Arc::clone(&gate));
        gate
    }

    fn place(&self, id: &str) -> Option<TeamWorktreeQueue> {
        self.team.job(id).and_then(|job| job.worktree_queue)
    }

    async fn until_place(&self, id: &str, wanted: Option<TeamWorktreeQueue>) {
        for _ in 0..1000 {
            if self.place(id) == wanted {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("{id} never got to {wanted:?}: {:?}", self.team.job(id));
    }

    async fn next_started(&mut self) -> FakeClaude {
        tokio::time::timeout(Duration::from_secs(20), self.claudes.recv())
            .await
            .expect("a run starts")
            .unwrap()
    }

    fn set_capacity(&self, available: u64) {
        self.linux
            .capacities
            .lock()
            .unwrap()
            .insert(self.helper, capacity(available));
    }
}

async fn report(claude: &mut FakeClaude) {
    assert_eq!(claude.read_input().await, "Fix the login test");
    claude.say(result("## Done\nFixed it.", false)).await;
    claude.exit(0).await;
}

#[tokio::test]
async fn worktrees_are_checked_out_by_several_git_processes_at_once() {
    let mut fixture = fixture().await;
    let (_job, _claude) = fixture.started(json!({})).await;
    let programs = fixture.linux.programs.lock().unwrap().clone();
    let add = programs
        .iter()
        .map(|(_, argv, _)| argv)
        .find(|argv| argv.iter().any(|arg| arg == "add"))
        .expect("a worktree was made");
    assert_eq!(
        add[..5],
        ["git", "-c", "checkout.workers=8", "worktree", "add"],
        "for that one command only, never in git's settings"
    );
}

#[tokio::test]
async fn tasks_waiting_for_their_worktree_say_where_they_are_in_line() {
    let mut fixture = fixture().await;
    fixture.only_lucky().await;
    set_task_limit(&fixture, fixture.helper, Some(3)).await;
    let gate = fixture.hold_worktrees();
    let ids = fixture.queue_in_repo(3).await;
    let repository = |ahead| {
        Some(TeamWorktreeQueue {
            reason: TeamWorktreeWait::Repository,
            ahead,
        })
    };
    // The first makes its worktree; the other two wait behind it, in order.
    fixture.until_place(&ids[1], repository(1)).await;
    fixture.until_place(&ids[2], repository(2)).await;
    assert_eq!(fixture.place(&ids[0]), None);
    let second = fixture.team.job(&ids[1]).unwrap();
    assert_eq!(second.state, TeamJobState::Starting, "still starting");
    assert_eq!(second.note_kind, Some(TeamNoteKind::WorktreeQueued));
    assert!(
        second
            .note
            .as_deref()
            .is_some_and(|note| note.contains("1 worktree is ahead of it")),
        "{:?}",
        second.note
    );
    *fixture.language.lock().unwrap() = cm_model::Language::ZhTw;
    let third = fixture.team.job(&ids[2]).unwrap();
    assert!(
        third
            .note
            .as_deref()
            .is_some_and(|note| note.contains("前面還有 2 個")),
        "{:?}",
        third.note
    );
    *fixture.language.lock().unwrap() = cm_model::Language::En;

    gate.add_permits(1);
    let mut first = fixture.next_started().await;
    fixture.until_place(&ids[2], repository(1)).await;
    assert_eq!(fixture.place(&ids[1]), None, "its turn came");
    gate.add_permits(2);
    let mut second = fixture.next_started().await;
    let mut third = fixture.next_started().await;
    for id in &ids {
        assert!(
            !matches!(
                fixture
                    .team
                    .board()
                    .get(id)
                    .and_then(|entry| entry.note.clone()),
                Some(Note::WorktreeQueued { .. })
            ),
            "once placed it says where it starts"
        );
    }
    for claude in [&mut first, &mut second, &mut third] {
        report(claude).await;
    }
    for id in &ids {
        fixture
            .until(id, |job| job.state == TeamJobState::Review)
            .await;
    }
    assert_eq!(fixture.team.worktrees.making(), 0);
}

#[tokio::test]
async fn an_account_short_of_memory_takes_no_task_until_some_frees_up() {
    let mut fixture = fixture().await;
    fixture.team.start_scheduler();
    fixture.only_lucky().await;
    fixture.set_capacity(SESSION_MEMORY - MIB);
    let (answer, is_error) = fixture
        .call(
            "delegate",
            json!({"account": "Lucky", "task": "Fix the login test", "title": "Fix login"}),
        )
        .await;
    assert!(!is_error, "{answer}");
    let job = answer["job"].as_str().unwrap().to_owned();
    let started = tokio::time::timeout(Duration::from_millis(300), fixture.claudes.recv()).await;
    assert!(started.is_err(), "nothing starts there");
    let task = fixture.team.job(&job).unwrap();
    assert_eq!(
        task.state,
        TeamJobState::Queued,
        "it waits, it does not fail"
    );
    let waiting = task.waiting.unwrap();
    assert_eq!(
        (waiting.reason, waiting.rest, waiting.until),
        (
            TeamWaitReason::WorkerResting,
            Some(TeamRestReason::MemoryLow),
            None
        )
    );
    assert!(
        fixture
            .linux
            .capacity_reads
            .lock()
            .unwrap()
            .contains(&fixture.helper),
        "read as the task waited"
    );

    let (answer, _) = fixture.call("helpers", json!({})).await;
    let lucky = &answer["helpers"][0];
    assert_eq!(lucky["restReason"], "memory_low", "{lucky}");
    assert_eq!(
        lucky["linux"],
        json!({"memoryAvailableMiB": 599, "memoryTotalMiB": 3918, "cores": 4, "sessions": 5})
    );
    let problem = lucky["problem"].as_str().unwrap_or_default();
    assert!(
        problem.contains("599 MiB of 3918 MiB available")
            && problem.contains("Sandbox › Resources › Memory limit"),
        "{problem}"
    );
    let (listed, _) = fixture.call("list_tasks", json!({})).await;
    assert!(
        listed["tasks"][0]["waiting"]
            .as_str()
            .is_some_and(|waiting| waiting.contains("too little memory")),
        "{listed}"
    );
    let rests = fixture.team.worker_rests().await;
    assert_eq!(
        rests
            .iter()
            .map(|rest| (rest.name.as_str(), rest.reason, rest.until))
            .collect::<Vec<_>>(),
        [("Lucky", TeamRestReason::MemoryLow, None)],
        "the app shows it with the other rests"
    );

    // Its sessions end and memory frees up: the next pass starts the task.
    fixture.set_capacity(2 * SESSION_MEMORY);
    fixture.team.schedule().await;
    let mut claude = fixture.next_started().await;
    report(&mut claude).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Review)
        .await;
}

#[tokio::test]
async fn a_task_about_to_start_counts_against_the_memory_left() {
    let mut fixture = fixture().await;
    fixture.only_lucky().await;
    set_task_limit(&fixture, fixture.helper, Some(3)).await;
    let gate = fixture.hold_worktrees();
    // Room for one session: the first starts, the second waits for memory.
    fixture.set_capacity(SESSION_MEMORY + MIB);
    let ids = fixture.queue_in_repo(2).await;
    fixture.team.schedule().await;
    fixture
        .until(&ids[1], |job| {
            job.waiting
                .as_ref()
                .is_some_and(|waiting| waiting.rest == Some(TeamRestReason::MemoryLow))
        })
        .await;
    assert_eq!(
        fixture.team.job(&ids[0]).unwrap().state,
        TeamJobState::Starting
    );
    gate.add_permits(1);
    let mut claude = fixture.next_started().await;
    report(&mut claude).await;
    fixture
        .until(&ids[0], |job| job.state == TeamJobState::Review)
        .await;
}
