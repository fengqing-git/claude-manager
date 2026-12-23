//! What closed tasks' conversations left in the accounts' memory: cleared an hour later, and
//! never under a task that goes on.

use std::sync::Arc;
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::CrewTaskState;
use jiff::{SignedDuration, Timestamp};
use pretty_assertions::assert_eq;
use serde_json::json;
use tokio::sync::Semaphore;

use super::{Fixture, fixture};
use crate::crew::engine::Start;

fn later(minutes: i64) -> Timestamp {
    Timestamp::now() + SignedDuration::from_mins(minutes)
}

impl Fixture {
    /// `session` was opened for the task.
    async fn opened(&self, session: &'static str, task: &str) {
        let task = task.to_owned();
        let kept = self
            .store
            .call(move |store| store.keep_crew_session(session, &task));
        kept.await.unwrap();
    }

    async fn close(&self, task: &str) {
        self.lead("close", json!({"task": task, "how": "kept"}))
            .await
            .unwrap();
    }

    /// A closed task that worked in `sessions`.
    async fn closed(&self, sessions: &[&'static str]) -> String {
        let task = self.done().await;
        for session in sessions {
            self.opened(session, &task).await;
        }
        self.close(&task).await;
        task
    }

    /// The conversations the accounts were asked to clear the files of, each account once.
    async fn asked_at(&self, now: Timestamp) -> Vec<Vec<String>> {
        self.crew.clear_scratch(now).await;
        self.asked()
            .into_iter()
            .map(|(_, sessions)| sessions)
            .collect()
    }

    fn asked(&self) -> Vec<(InstanceId, Vec<String>)> {
        std::mem::take(&mut *self.linux.scratch.asked.lock().unwrap())
    }
}

const NOTHING: [Vec<String>; 0] = [];

#[tokio::test(start_paused = true)]
async fn a_closed_tasks_temporary_files_go_an_hour_later() {
    let fixture = fixture().await;
    let task = fixture.done().await;
    let open = fixture.done().await;
    fixture.opened("s1", &task).await;
    fixture.opened("s2", &task).await;
    fixture.opened("s3", &open).await;
    assert_eq!(fixture.asked_at(later(120)).await, NOTHING, "done stays");
    fixture.close(&task).await;
    assert_eq!(fixture.asked_at(later(59)).await, NOTHING, "not yet");
    // Both accounts, whichever it worked in, and every conversation it had.
    fixture.crew.clear_scratch(later(61)).await;
    let mut asked = fixture.asked();
    asked.sort();
    let sessions = vec!["s1".to_owned(), "s2".to_owned()];
    let mut both = [
        (fixture.account, sessions.clone()),
        (fixture.other, sessions),
    ];
    both.sort();
    assert_eq!(asked, both);
    assert_eq!(fixture.asked_at(later(120)).await, NOTHING, "nothing left");
}

#[tokio::test(start_paused = true)]
async fn the_background_rounds_do_it() {
    let fixture = fixture().await;
    let task = fixture.closed(&["s1"]).await;
    fixture.crew.sweep().await;
    assert!(fixture.asked().is_empty(), "closed just now");
    let earlier = fixture.store.call(move |store| {
        let mut closed = store.crew_task(&task)?.unwrap();
        closed.since = later(-61);
        store.save_crew_task(&closed)
    });
    earlier.await.unwrap();
    fixture.crew.sweep().await;
    assert_eq!(fixture.asked().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn what_is_in_use_is_looked_at_again() {
    let fixture = fixture().await;
    fixture.closed(&["s1", "s2"]).await;
    let in_use = &fixture.linux.scratch.in_use;
    *in_use.lock().unwrap() = vec!["s2".into()];
    assert_eq!(fixture.asked_at(later(61)).await, [["s1", "s2"]; 2]);
    assert_eq!(fixture.asked_at(later(71)).await, [["s2"]; 2]);
    in_use.lock().unwrap().clear();
    assert_eq!(fixture.asked_at(later(81)).await, [["s2"]; 2]);
    assert_eq!(fixture.asked_at(later(91)).await, NOTHING);
}

#[tokio::test(start_paused = true)]
async fn a_round_that_failed_is_made_up_for_by_the_next() {
    let fixture = fixture().await;
    fixture.closed(&["s1"]).await;
    let trouble = &fixture.linux.scratch.trouble;
    *trouble.lock().unwrap() = Some("unclear what is open".into());
    assert_eq!(fixture.asked_at(later(61)).await, [["s1"]; 2]);
    *trouble.lock().unwrap() = None;
    assert_eq!(fixture.asked_at(later(71)).await, [["s1"]; 2]);
    assert_eq!(fixture.asked_at(later(81)).await, NOTHING);
}

#[tokio::test(start_paused = true)]
async fn what_was_closed_before_its_linux_started_is_gone_with_the_last() {
    let fixture = fixture().await;
    fixture.closed(&["s1"]).await;
    *fixture.linux.ready.lock().unwrap() = later(1);
    assert_eq!(fixture.asked_at(later(120)).await, NOTHING);
}

#[tokio::test(start_paused = true)]
async fn nothing_is_cleared_while_all_is_paused() {
    let fixture = fixture().await;
    fixture.closed(&["s1"]).await;
    fixture.crew.pause_all().await.unwrap();
    assert_eq!(fixture.asked_at(later(61)).await, NOTHING);
    fixture.crew.resume_all().await.unwrap();
    assert_eq!(fixture.asked_at(later(61)).await, [["s1"]; 2]);
}

#[tokio::test(start_paused = true)]
async fn one_that_goes_on_just_then_is_left_alone() {
    let fixture = fixture().await;
    let task = fixture.done().await;
    fixture.opened("s1", &task).await;
    let open = fixture.crew.state().tasks[&task].clone();
    fixture.close(&task).await;
    // As when the store is asked a moment before the task goes on.
    fixture.crew.state().tasks.insert(task.clone(), open);
    assert_eq!(fixture.asked_at(later(61)).await, NOTHING);
    fixture.crew.state().tasks.remove(&task);
    assert_eq!(fixture.asked_at(later(61)).await, [["s1"]; 2]);
}

#[tokio::test(start_paused = true)]
async fn a_task_that_goes_on_meanwhile_waits_for_it() {
    let fixture = fixture().await;
    let task = fixture.closed(&["s1"]).await;
    let gate = Arc::new(Semaphore::new(0));
    *fixture.linux.scratch.gate.lock().unwrap() = Some(Arc::clone(&gate));
    let clearing = {
        let crew = Arc::clone(&fixture.crew);
        tokio::spawn(async move { crew.clear_scratch(later(61)).await })
    };
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(fixture.asked().len(), 1, "the first account is at it");
    fixture
        .lead("send", json!({"task": task, "text": "one more"}))
        .await
        .unwrap();
    fixture.until(&task, CrewTaskState::Working).await;
    assert!(fixture.engines.is_idle().await, "its files may still go");
    gate.add_permits(10);
    assert_eq!(fixture.engines.next().await.spec.task, task);
    clearing.await.unwrap();
    assert!(fixture.asked().is_empty(), "the other leaves it alone");
}

#[tokio::test(start_paused = true)]
async fn a_task_closed_again_is_cleared_again() {
    let fixture = fixture().await;
    let task = fixture.closed(&["s1"]).await;
    assert_eq!(fixture.asked_at(later(61)).await, [["s1"]; 2]);
    fixture
        .lead("send", json!({"task": task, "text": "one more"}))
        .await
        .unwrap();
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
    assert_eq!(fixture.asked_at(later(120)).await, NOTHING, "it works");
    fixture.finishes(&task, run).await;
    fixture.close(&task).await;
    assert_eq!(fixture.asked_at(later(61)).await, [["s1"]; 2]);
}
