//! Getting a task going when its Linux is slow or short of tools: a worktree that takes too
//! long is stopped, taken away and made again; one repository makes one worktree at a time; a
//! run whose Claude Code started without its tools is tried again rather than reported.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use cm_proto::{Signal, TeamJobState, TeamNewTask, TeamPriority, TeamRestReason, TeamSpeaker};
use serde_json::json;
use tokio::sync::Semaphore;

use super::limits::set_task_limit;
use super::{Fixture, SESSION, fixture, result};
use crate::team::note::Note;
use crate::team::scheduler::plan::WorkerKey;
use crate::team::testing::{COMMIT, FakeClaude};
use crate::team::worktrees::Times;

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

impl Fixture {
    async fn queue_tasks(&self, count: usize) -> Vec<String> {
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

    fn gate_worktrees(&self, limit: Duration) -> Arc<Semaphore> {
        self.team.worktrees.set_times(Times {
            limit,
            pause: Duration::from_millis(10),
            budget: Duration::from_secs(120),
        });
        let gate = Arc::new(Semaphore::new(0));
        *self.linux.worktree_gate.lock().unwrap() = Some(Arc::clone(&gate));
        gate
    }

    fn adds(&self) -> Vec<Vec<String>> {
        self.linux
            .git()
            .into_iter()
            .filter(|args| args[..2] == ["worktree", "add"])
            .collect()
    }

    fn note_of(&self, id: &str) -> Option<Note> {
        self.team
            .board()
            .get(id)
            .and_then(|entry| entry.note.clone())
    }

    async fn until_note(&self, id: &str, wanted: impl Fn(&Note) -> bool) {
        for _ in 0..1000 {
            if self.note_of(id).as_ref().is_some_and(&wanted) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("the note never came: {:?}", self.note_of(id));
    }

    async fn next_claude_run(&mut self) -> FakeClaude {
        tokio::time::timeout(Duration::from_secs(20), self.claudes.recv())
            .await
            .expect("a run starts")
            .unwrap()
    }
}

async fn report(claude: &mut FakeClaude) {
    assert_eq!(claude.read_input().await, "Fix the login test");
    claude
        .say(json!({"type": "system", "subtype": "init", "session_id": SESSION, "model": "claude-opus-4-1"}))
        .await;
    claude.say(result("## Done\nFixed it.", false)).await;
    claude.exit(0).await;
}

#[tokio::test]
async fn a_worktree_that_takes_too_long_is_stopped_taken_away_and_made_again() {
    let mut fixture = fixture().await;
    let gate = fixture.gate_worktrees(Duration::from_secs(1));
    let id = fixture.queue_tasks(1).await.remove(0);
    fixture
        .until_note(&id, |note| {
            matches!(note, Note::Retrying { attempt: 2, of: 3, reason } if reason.contains("git worktree took longer than"))
        })
        .await;
    assert_eq!(
        fixture.linux.killed.load(Ordering::Acquire),
        1,
        "git was stopped"
    );
    gate.add_permits(1);
    let mut claude = fixture.next_claude_run().await;
    let job = fixture.team.job(&id).unwrap();
    let worktree = fixture
        .repo
        .join(format!(".claude/worktrees/cm-lucky-{id}"));
    assert_eq!(claude.cwd, worktree, "its own worktree, made again");
    assert_eq!(job.branch, format!("cm/lucky/{id}"));
    let git = fixture.linux.git();
    let place = worktree.to_str().unwrap();
    assert!(
        git.contains(
            &["worktree", "remove", "--force", "--force", place]
                .map(str::to_owned)
                .to_vec()
        ),
        "{git:?}"
    );
    let head = format!("refs/heads/cm/lucky/{id}");
    assert!(
        git.contains(
            &["update-ref", "-d", head.as_str(), COMMIT]
                .map(str::to_owned)
                .to_vec()
        ),
        "the branch it made goes with it: {git:?}"
    );
    assert_eq!(fixture.adds().len(), 2);
    assert!(
        matches!(fixture.note_of(&id), Some(Note::Starting { .. })),
        "once placed it says where it starts again: {:?}",
        fixture.note_of(&id)
    );
    report(&mut claude).await;
    fixture
        .until(&id, |job| job.state == TeamJobState::Review)
        .await;
}

#[tokio::test]
async fn a_worktree_that_never_finishes_is_tried_again_later_then_fails_saying_how_long() {
    let fixture = fixture().await;
    let _gate = fixture.gate_worktrees(Duration::from_millis(300));
    let id = fixture.queue_tasks(1).await.remove(0);
    fixture
        .until(&id, |job| {
            job.state == TeamJobState::Queued && job.helper.is_some()
        })
        .await;
    fixture
        .until_note(&id, |note| matches!(note, Note::Retrying { .. }))
        .await;
    let Some(Note::Retrying {
        attempt: 2,
        of: 4,
        reason,
    }) = fixture.note_of(&id)
    else {
        panic!("{:?}", fixture.note_of(&id));
    };
    assert!(
        reason.starts_with("git worktree took longer than"),
        "{reason}"
    );
    assert!(reason.contains("tried 3 times, the last for"), "{reason}");
    assert!(
        reason.contains("seconds, with 1 worktree being made at once"),
        "{reason}"
    );
    assert_eq!(fixture.linux.killed.load(Ordering::Acquire), 3);
    assert!(
        fixture.linux.locked.lock().unwrap().is_empty(),
        "nothing half made is left"
    );
    assert_eq!(fixture.adds().len(), 3);
    assert!(
        fixture.team.notifications().await.is_empty(),
        "a try that will be made again is no news"
    );
    fixture.team.schedule().await;
    let waiting = fixture.team.job(&id).unwrap().waiting.unwrap();
    assert_eq!(
        waiting.rest,
        Some(TeamRestReason::StartFailures),
        "the computer gets a rest before the next try"
    );
    // Three more tries, each after its rest, then the person decides.
    for run in 2..=4 {
        fixture
            .team
            .rests
            .lock()
            .unwrap()
            .worked(&WorkerKey::Account(fixture.helper));
        fixture.team.schedule().await;
        for _ in 0..2000 {
            let state = fixture.team.job(&id).unwrap().state;
            let is_over = matches!(state, TeamJobState::Queued | TeamJobState::Failed);
            if fixture.adds().len() == run * 3 && is_over {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(fixture.adds().len(), run * 3, "run {run}");
    }
    fixture
        .until(&id, |job| job.state == TeamJobState::Failed)
        .await;
    let Some(Note::GaveUp {
        attempts: 4,
        reason,
    }) = fixture.note_of(&id)
    else {
        panic!("{:?}", fixture.note_of(&id));
    };
    assert!(
        reason.starts_with("git worktree took longer than"),
        "{reason}"
    );
    assert_eq!(fixture.adds().len(), 12, "three tries in each of four runs");
}

#[tokio::test]
async fn tasks_of_one_repository_make_their_worktrees_one_at_a_time() {
    let mut fixture = fixture().await;
    set_task_limit(&fixture, fixture.helper, Some(2)).await;
    let gate = fixture.gate_worktrees(Duration::from_secs(30));
    let ids = fixture.queue_tasks(2).await;
    let mut waiting = None;
    for _ in 0..1000 {
        waiting = ids
            .iter()
            .find(|id| matches!(fixture.note_of(id), Some(Note::WorktreeQueued { .. })));
        if waiting.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let waiting = waiting.expect("one waits for the other").clone();
    assert_eq!(fixture.adds().len(), 1, "one worktree at a time");
    assert_eq!(fixture.team.worktrees.making(), 1);
    gate.add_permits(2);
    let mut first = fixture.next_claude_run().await;
    let mut second = fixture.next_claude_run().await;
    assert_eq!(fixture.adds().len(), 2);
    assert!(
        matches!(fixture.note_of(&waiting), Some(Note::Starting { .. })),
        "{:?}",
        fixture.note_of(&waiting)
    );
    report(&mut first).await;
    report(&mut second).await;
    for id in &ids {
        fixture
            .until(id, |job| job.state == TeamJobState::Review)
            .await;
    }
    assert_eq!(fixture.team.worktrees.making(), 0);
}

#[tokio::test]
async fn a_worktree_an_earlier_try_never_finished_is_made_again() {
    let mut fixture = fixture().await;
    let booting = Arc::new(Semaphore::new(0));
    *fixture.linux.booting.lock().unwrap() = Some(Arc::clone(&booting));
    let id = fixture.queue_tasks(1).await.remove(0);
    // What a try stopped while git checked files out left: registered, locked, its branch.
    let worktree = fixture
        .repo
        .join(format!(".claude/worktrees/cm-lucky-{id}"));
    let place = worktree.to_str().unwrap().to_owned();
    fixture.linux.worktrees.lock().unwrap().push(place.clone());
    fixture
        .linux
        .branches
        .lock()
        .unwrap()
        .insert(place.clone(), format!("cm/lucky/{id}"));
    fixture.linux.locked.lock().unwrap().push(place.clone());
    booting.add_permits(1);
    let mut claude = fixture.next_claude_run().await;
    assert_eq!(claude.cwd, worktree);
    let git = fixture.linux.git();
    assert!(
        git.contains(
            &["worktree", "remove", "--force", "--force", place.as_str()]
                .map(str::to_owned)
                .to_vec()
        ),
        "never worked in a worktree git did not finish: {git:?}"
    );
    assert_eq!(fixture.adds().len(), 2);
    report(&mut claude).await;
    fixture
        .until(&id, |job| job.state == TeamJobState::Review)
        .await;
}

#[tokio::test]
async fn a_run_whose_claude_code_started_without_its_tools_is_tried_again_not_reported() {
    let mut fixture = fixture().await;
    let id = fixture.queue_tasks(1).await.remove(0);
    let mut claude = fixture.next_claude_run().await;
    let worktree = claude.cwd.clone();
    assert_eq!(claude.read_input().await, "Fix the login test");
    claude
        .say(json!({"type": "system", "subtype": "init", "session_id": SESSION, "model": "claude-opus-4-1",
            "mcp_servers": [{"name": "host", "status": "failed"}, {"name": "task", "status": "failed"}]}))
        .await;
    let signal = tokio::time::timeout(Duration::from_secs(5), claude.signal()).await;
    assert_eq!(
        signal.ok().flatten(),
        Some(Signal::Term),
        "ended before it works"
    );
    claude.exit(143).await;
    fixture
        .until(&id, |job| job.state == TeamJobState::Queued)
        .await;
    let note = fixture.note_of(&id);
    assert!(
        matches!(&note, Some(Note::Retrying { attempt: 2, of: 4, reason })
            if reason.contains("Claude Code in Lucky started without its host and task tools")),
        "{note:?}"
    );
    assert!(
        fixture.team.notifications().await.is_empty(),
        "a try that will be made again is no news"
    );
    assert!(
        fixture.team.board().get(&id).unwrap().session.is_none(),
        "nothing happened in that conversation to go on from"
    );
    fixture.team.schedule().await;
    let waiting = fixture.team.job(&id).unwrap().waiting.unwrap();
    assert_eq!(
        waiting.rest,
        Some(TeamRestReason::StartFailures),
        "Lucky rests first"
    );
    fixture
        .team
        .rests
        .lock()
        .unwrap()
        .worked(&WorkerKey::Account(fixture.helper));
    fixture.team.schedule().await;
    let mut claude = fixture.next_claude_run().await;
    assert_eq!(claude.option("--resume"), None, "a fresh start");
    assert_eq!(claude.cwd, worktree, "in the same worktree");
    report(&mut claude).await;
    fixture
        .until(&id, |job| job.state == TeamJobState::Review)
        .await;
}
