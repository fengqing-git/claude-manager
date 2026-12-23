//! Handing out and overview: queues, scopes, variants, forks, batches, the inbox, the day's
//! page, and what goes with a spec.

use std::time::Duration;

use cm_proto::{
    AddCrewMember, CrewBatch, CrewBatchAction, CrewClosedHow, CrewDay, CrewDigestQuery,
    CrewInboxKind, CrewTaskState, CrewVariant, CrewWaitReason, Event, ForkCrewTask, NewCrewMember,
    TeamActor, TeamChangedFile, TeamMemberRef,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::{Fixture, card, fixture};
use crate::crew::actions::By;
use crate::crew::engine::{End, Input};
use crate::crew::git::TaskGit;

async fn spec_of(fixture: &Fixture, task: &str) -> String {
    let wanted = task.to_owned();
    let texts = fixture
        .store
        .call(move |store| store.crew_task_texts(&wanted))
        .await
        .unwrap();
    texts.unwrap().0
}

fn ids(answer: &Value) -> Vec<String> {
    let tasks = answer["tasks"].as_array().unwrap();
    tasks
        .iter()
        .map(|task| {
            task["id"]
                .as_str()
                .unwrap_or_else(|| panic!("{answer}"))
                .to_owned()
        })
        .collect()
}

fn warnings(row: &Value) -> String {
    row["warnings"].to_string()
}

async fn report(fixture: &Fixture, task: &str, summary: &str) {
    fixture
        .member(
            task,
            "report",
            json!({"outcome": "succeeded", "summary": summary}),
        )
        .await
        .unwrap();
}

fn batch(tasks: &[&str], action: CrewBatchAction) -> CrewBatch {
    CrewBatch {
        tasks: tasks.iter().map(|id| (*id).to_owned()).collect(),
        action,
        text: None,
        how: None,
        member: None,
    }
}

#[tokio::test(start_paused = true)]
async fn a_seat_queue_says_places_and_holders_and_first_moves_up() {
    let fixture = fixture().await;
    let (first, _run) = fixture.playing("Front").await;
    let second = fixture.start("Front").await;
    let third = fixture.start("Front").await;
    let view = fixture
        .until_that(&third, |view| {
            view.wait
                .as_ref()
                .is_some_and(|wait| wait.position == Some(2))
        })
        .await;
    let wait = view.wait.unwrap();
    assert_eq!((wait.reason, wait.queue), (CrewWaitReason::Seat, Some(2)));
    assert_eq!(wait.holders, [first]);
    assert_eq!(wait.eta, None, "nothing was done by it before");
    let ahead = fixture.view(&second).await.wait.unwrap();
    assert!(ahead.order < wait.order);

    let outcomes = fixture
        .crew
        .batch(batch(&[&third], CrewBatchAction::First), By::You)
        .await
        .unwrap();
    assert_eq!(outcomes[0].error, None);
    let moved = fixture.view(&third).await.wait.unwrap();
    assert_eq!(moved.position, Some(1));
    let behind = fixture.view(&second).await.wait.unwrap();
    assert_eq!(behind.position, Some(2));
    assert!(moved.order < behind.order);
}

#[tokio::test(start_paused = true)]
async fn a_batch_answers_for_each_task() {
    let fixture = fixture().await;
    let (working, _run) = fixture.playing("Front").await;
    let one = fixture.start("Front").await;
    let two = fixture.start("Front").await;
    let outcomes = fixture
        .crew
        .batch(
            batch(&[&one, &two, &one, "tzzzzz"], CrewBatchAction::Stop),
            By::You,
        )
        .await
        .unwrap();
    assert_eq!(outcomes.len(), 3, "once each");
    assert_eq!(
        outcomes[0].task.as_ref().map(|task| task.state),
        Some(CrewTaskState::Stopped)
    );
    assert!(outcomes[2].error.is_some());
    assert_eq!(
        outcomes[2].reason.as_deref(),
        Some("not_now"),
        "no such task"
    );
    assert_eq!(outcomes[0].reason, None);

    let outcomes = fixture
        .crew
        .batch(batch(&[&one, &working], CrewBatchAction::Continue), By::You)
        .await
        .unwrap();
    assert_eq!(
        outcomes[0].task.as_ref().map(|task| task.state),
        Some(CrewTaskState::Waiting)
    );
    assert!(outcomes[1].error.is_some(), "it is not stopped");
    assert_eq!(outcomes[1].reason.as_deref(), Some("not_now"));

    let to_nobody = CrewBatch {
        member: Some("Nobody".into()),
        ..batch(&[&one], CrewBatchAction::Move)
    };
    let outcomes = fixture.crew.batch(to_nobody, By::You).await.unwrap();
    assert_eq!(outcomes[0].reason.as_deref(), Some("worker_gone"));

    let close = CrewBatch {
        how: Some(CrewClosedHow::Discarded),
        ..batch(&[&two], CrewBatchAction::Close)
    };
    assert!(fixture.crew.batch(close, By::You).await.is_err());
    let close = CrewBatch {
        how: Some(CrewClosedHow::Kept),
        ..batch(&[&two], CrewBatchAction::Close)
    };
    let outcomes = fixture.crew.batch(close, By::You).await.unwrap();
    assert_eq!(
        outcomes[0].task.as_ref().map(|task| task.state),
        Some(CrewTaskState::Closed),
        "{outcomes:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn scopes_warn_when_they_overlap_and_when_work_goes_outside_them() {
    let fixture = fixture().await;
    let answer = fixture
        .lead(
            "start",
            json!({"tasks": [
                {"title": "A", "spec": "All of it.", "member": "Codex", "scope": ["src/api/"]},
                {"title": "B", "spec": "All of it.", "member": "Front", "scope": ["src/api/auth.rs"]},
            ]}),
        )
        .await
        .unwrap();
    let made = ids(&answer);
    let (a, b) = (&made[0], &made[1]);
    assert!(
        warnings(&answer["tasks"][1]).contains("overlaps"),
        "{answer}"
    );
    assert_eq!(fixture.view(a).await.overlaps, std::slice::from_ref(b));
    assert_eq!(fixture.view(b).await.overlaps, std::slice::from_ref(a));

    *fixture.places.changed.lock().unwrap() = vec![TeamChangedFile {
        path: "docs/notes.md".into(),
        added: Some(1),
        removed: Some(0),
    }];
    let mut runs = vec![fixture.engines.next().await, fixture.engines.next().await];
    let at = runs.iter().position(|run| &run.spec.task == b).unwrap();
    let mut run = runs.swap_remove(at);
    run.started("s-b").await;
    report(&fixture, b, "Done.").await;
    run.turn_ended("bye").await;
    tokio::time::sleep(Duration::from_secs(61)).await;
    assert!(matches!(run.heard().await, Input::Stop));
    run.end(End::Stopped);
    let view = fixture
        .until_that(b, |view| !view.outside_scope.is_empty())
        .await;
    assert_eq!(view.outside_scope, ["docs/notes.md"]);
    for _ in 0..2000 {
        if fixture.news().contains("docs/notes.md") {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("the lead heard nothing of it: {}", fixture.news());
}

#[tokio::test(start_paused = true)]
async fn variants_are_compared_once_all_are_settled() {
    let fixture = fixture().await;
    let answer = fixture
        .lead(
            "start",
            json!({"tasks": [{"title": "Pick", "spec": "All of it.", "members": ["Codex", "Front"]}]}),
        )
        .await
        .unwrap();
    let first = ids(&answer)[0].clone();
    assert!(
        warnings(&answer["tasks"][0]).contains("variant 2 of 2"),
        "{answer}"
    );
    let variant = fixture.view(&first).await.variant.unwrap();
    assert!(matches!(
        variant,
        CrewVariant {
            index: 1,
            of: 2,
            ..
        }
    ));

    let runs = [fixture.engines.next().await, fixture.engines.next().await];
    for run in &runs {
        let task = run.spec.task.clone();
        run.started("s-1").await;
        report(&fixture, &task, "Done my way.").await;
        run.turn_ended("bye").await;
    }
    for run in &runs {
        fixture.until(&run.spec.task, CrewTaskState::Done).await;
    }
    for _ in 0..2000 {
        if fixture.news().contains("Every variant") {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("the lead heard nothing of it: {}", fixture.news());
}

#[tokio::test(start_paused = true)]
async fn a_fork_takes_the_spec_the_direction_and_the_branch() {
    let fixture = fixture().await;
    let (task, _run) = fixture.playing("Front").await;
    let forking = |of: &str| ForkCrewTask {
        task: of.to_owned(),
        direction: "Use a cache.".into(),
        member: None,
    };
    let fork = fixture
        .crew
        .fork_task(forking(&task), By::You)
        .await
        .unwrap();
    assert_eq!(fork.forked_from.as_deref(), Some(task.as_str()));
    assert_eq!(fork.state, CrewTaskState::Waiting, "Front is busy");
    let spec = spec_of(&fixture, &fork.id).await;
    assert!(spec.starts_with("All of it."), "{spec}");
    assert!(spec.contains("Use a cache."), "{spec}");
    assert!(spec.contains("up to commit eeeeeeeeeeee;"), "{spec}");
    assert_eq!(
        fixture.view(&task).await.state,
        CrewTaskState::Working,
        "the original goes on"
    );
    // Its branch will be made there; a fork of it before that starts there too.
    let pinned = |id: &str| {
        let found = fixture.crew.state().tasks[id].clone();
        TaskGit::of(&found).from
    };
    assert_eq!(pinned(&fork.id), Some("e".repeat(40)));
    let again = fixture
        .crew
        .fork_task(forking(&fork.id), By::You)
        .await
        .unwrap();
    assert_eq!(pinned(&again.id), Some("e".repeat(40)));

    *fixture.places.trees.work.lock().unwrap() = Some(Ok(None));
    let bare = fixture
        .crew
        .fork_task(forking(&task), By::You)
        .await
        .unwrap();
    assert_eq!(pinned(&bare.id), None);
    let spec = spec_of(&fixture, &bare.id).await;
    assert!(!spec.contains("up to commit"), "{spec}");

    *fixture.places.trees.work.lock().unwrap() = Some(Err("no account runs".into()));
    let refused = fixture.crew.fork_task(forking(&task), By::You).await;
    let refused = refused.unwrap_err().message;
    assert!(refused.contains("could not be read"), "{refused}");
}

#[tokio::test(start_paused = true)]
async fn the_inbox_tells_what_waits_for_the_person() {
    let fixture = fixture().await;
    let mut events = fixture.events.subscribe();
    let (task, run) = fixture.playing("Front").await;
    fixture
        .member(&task, "ask", json!({"question": "Buy it?", "to": "you"}))
        .await
        .unwrap();
    run.turn_ended("asked").await;
    fixture.until(&task, CrewTaskState::Asking).await;
    let inbox = fixture.crew.inbox(&fixture.project).await.unwrap();
    assert_eq!(inbox.items.len(), 1, "{inbox:?}");
    let item = &inbox.items[0];
    assert_eq!(
        (item.kind, item.task.as_deref(), item.text.as_deref()),
        (
            CrewInboxKind::Question,
            Some(task.as_str()),
            Some("Buy it?")
        )
    );
    let told = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            if let Ok(Event::CrewInbox(told)) = events.recv().await
                && !told.items.is_empty()
            {
                return *told;
            }
        }
    })
    .await
    .expect("the inbox was not told");
    assert_eq!(told, inbox);
}

/// What a takeover of the task reads, once `said` is in it or it was long enough.
async fn digest_with(fixture: &Fixture, task: &str, said: &str) -> String {
    let mut digest = None;
    for _ in 0..2000 {
        digest = fixture.crew.takeover_text(task).await;
        if digest.as_ref().is_some_and(|text| text.contains(said)) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    digest.unwrap_or_default()
}

#[tokio::test(start_paused = true)]
async fn a_turn_leaves_a_digest_and_the_day_lists_what_was_merged() {
    let fixture = fixture().await;
    let (task, run) = fixture.playing("Front").await;
    report(&fixture, &task, "Moved the cache.").await;
    run.turn_ended("All moved.").await;
    fixture.until(&task, CrewTaskState::Done).await;
    let digest = digest_with(&fixture, &task, "Moved the cache.").await;
    assert!(digest.contains("Moved the cache."), "{digest}");

    run.end(End::Stopped);
    let merged = fixture
        .lead("merge", json!({"tasks": [task]}))
        .await
        .unwrap();
    fixture.until(&task, CrewTaskState::Closed).await;
    let day = fixture
        .crew
        .day_digest(&CrewDigestQuery {
            project: fixture.project.clone(),
            day: CrewDay::Today,
        })
        .await
        .unwrap();
    let listed: Vec<&str> = day.merged.iter().map(|entry| entry.task.as_str()).collect();
    assert_eq!(listed, [task.as_str()], "{merged}");
    assert!(!day.quota.is_empty());
    assert!(day.working.is_empty() && day.waiting.is_empty());
}

#[tokio::test(start_paused = true)]
async fn whoever_takes_a_task_over_reads_its_last_turn_while_git_still_looks() {
    let fixture = fixture().await;
    *fixture.places.is_looking.lock().unwrap() = true;
    let (task, run) = fixture.playing("Front").await;
    report(&fixture, &task, "Moved the cache.").await;
    run.turn_ended("All moved.").await;
    let digest = digest_with(&fixture, &task, "Moved the cache.").await;
    assert!(digest.contains("Moved the cache."), "{digest}");
}

#[tokio::test(start_paused = true)]
async fn templates_and_handbook_sections_go_with_the_task() {
    let fixture = fixture().await;
    fixture
        .crew
        .set_handbook(
            &fixture.project,
            "## Testing\nRun just test.\n\n## Style\nShort lines.\n\n## Other\nNot asked.\n",
            TeamActor::User,
        )
        .await
        .unwrap();
    fixture
        .crew
        .add_member(AddCrewMember {
            project: fixture.project.clone(),
            member: NewCrewMember {
                handbook_sections: Some(vec!["Style".into()]),
                spec_template: Some(vec!["Why".into(), "Verify".into()]),
                ..card("Docs", TeamMemberRef::Agent("a0001".into()), 1)
            },
        })
        .await
        .unwrap();
    let answer = fixture
        .lead(
            "start",
            json!({"tasks": [{
                "title": "T", "spec": "Why: it is wrong.", "member": "Docs",
                "sections": ["testing", "Release"],
            }]}),
        )
        .await
        .unwrap();
    let said = warnings(&answer["tasks"][0]);
    assert!(said.contains("no part for: Verify"), "{said}");
    assert!(said.contains("no section “Release”"), "{said}");
    let spec = spec_of(&fixture, &ids(&answer)[0]).await;
    assert!(spec.contains("Run just test."), "{spec}");
    assert!(spec.contains("Short lines."), "{spec}");
    assert!(!spec.contains("Not asked."), "{spec}");
}

#[tokio::test(start_paused = true)]
async fn sections_that_do_not_fit_are_named_to_the_pilot_and_to_the_member() {
    let fixture = fixture().await;
    let long = "Keep it so.\n".repeat(500);
    fixture
        .crew
        .set_handbook(
            &fixture.project,
            &format!("## Testing\n{long}\n## Style\n{long}\n## Release\nTag it.\n"),
            TeamActor::User,
        )
        .await
        .unwrap();
    fixture
        .crew
        .add_member(AddCrewMember {
            project: fixture.project.clone(),
            member: card("Docs", TeamMemberRef::Agent("a0001".into()), 1),
        })
        .await
        .unwrap();
    let answer = fixture
        .lead(
            "start",
            json!({"tasks": [{
                "title": "T", "spec": "Fix it.", "member": "Docs",
                "sections": ["Testing", "Style", "Release"],
            }]}),
        )
        .await
        .unwrap();
    let said = warnings(&answer["tasks"][0]);
    assert!(
        said.contains(
            "the handbook sections did not all fit in the 8 KiB that go with a task: “Style” was \
             cut short and “Release” was left out ("
        ),
        "{said}"
    );
    assert!(
        said.contains(
            "did not). Name fewer sections, here or on the member's card, or write what Docs \
             needs of them into the spec"
        ),
        "{said}"
    );
    let spec = spec_of(&fixture, &ids(&answer)[0]).await;
    let handbook = &spec[spec.find("From the project's handbook:").unwrap()..];
    assert!(
        handbook.len() <= cm_proto::MAX_CREW_SECTION_BYTES,
        "{}",
        handbook.len()
    );
    assert!(
        handbook.ends_with(
            "…(the rest did not fit: “Style” was cut short and “Release” was left out; ask the \
             pilot for what you need of it)"
        ),
        "{handbook}"
    );
    assert!(!handbook.contains("Tag it."), "{handbook}");
}
