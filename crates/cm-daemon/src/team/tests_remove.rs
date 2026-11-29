//! Deleting tasks: what goes with them, what stays unless asked, and running tasks.

use cm_proto::{DeleteTeamJobs, Event, Signal, TeamDeleteReason, TeamDeleted, TeamJobState};
use serde_json::json;

use super::{Fixture, fixture, result};

fn delete(jobs: &[&str]) -> DeleteTeamJobs {
    DeleteTeamJobs {
        jobs: jobs.iter().map(|job| (*job).to_owned()).collect(),
        cancel: false,
        clean: false,
        force: false,
    }
}

fn refused(answer: &TeamDeleted) -> Vec<TeamDeleteReason> {
    answer
        .refused
        .iter()
        .map(|refusal| refusal.reason)
        .collect()
}

async fn done(fixture: &mut Fixture) -> String {
    let (job, claude) = fixture.started(json!({})).await;
    claude.say(result("## What I did\nIt", false)).await;
    claude.exit(0).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Review)
        .await;
    job
}

fn ran_git(fixture: &Fixture, args: &[&str]) -> bool {
    fixture
        .linux
        .programs
        .lock()
        .unwrap()
        .iter()
        .any(|(_, argv, _)| {
            argv.len() > args.len() && argv[0] == "git" && argv[1..=args.len()] == *args
        })
}

#[tokio::test]
async fn a_deleted_task_leaves_no_record_report_or_transcript_and_keeps_its_worktree() {
    let mut fixture = fixture().await;
    let job = done(&mut fixture).await;
    let folder = super::super::report::folder(&fixture.instances, fixture.main);
    assert!(folder.join(format!("{job}.md")).exists());
    assert!(folder.join(format!("{job}.events.jsonl")).exists());
    let mut events = fixture.events.subscribe();
    let answer = fixture
        .team
        .delete(delete(&[&job, &job, "t0000"]))
        .await
        .unwrap();
    assert_eq!(answer.deleted, std::slice::from_ref(&job));
    assert_eq!(refused(&answer), [TeamDeleteReason::NotFound]);
    assert!(fixture.team.job(&job).is_none());
    assert!(!folder.join(format!("{job}.md")).exists());
    assert!(!folder.join(format!("{job}.events.jsonl")).exists());
    let stored = fixture
        .store
        .call(|store| store.list_team_jobs())
        .await
        .unwrap();
    assert!(stored.iter().all(|row| row.id != job));
    assert!(
        !ran_git(&fixture, &["worktree", "remove"]),
        "the work stays"
    );
    assert_eq!(fixture.linux.worktrees.lock().unwrap().len(), 1);
    let mut removed = Vec::new();
    while let Ok(event) = events.try_recv() {
        if let Event::TeamJobRemoved(gone) = event {
            removed.push(gone.id);
        }
    }
    assert_eq!(removed, std::slice::from_ref(&job));
    // The main account's Claude no longer finds it.
    let (answer, is_error) = fixture.call("wait", json!({"jobs": [job]})).await;
    assert!(is_error, "{answer}");
    let query = cm_proto::TeamTranscriptQuery {
        job: job.clone(),
        after: None,
        before: None,
        limit: None,
    };
    assert!(fixture.team.transcript(query).await.is_err());
}

#[tokio::test]
async fn a_running_task_is_deleted_only_after_cancelling_it() {
    let mut fixture = fixture().await;
    let (job, mut claude) = fixture.started(json!({})).await;
    let answer = fixture.team.delete(delete(&[&job])).await.unwrap();
    assert_eq!(refused(&answer), [TeamDeleteReason::Running]);
    assert!(fixture.team.job(&job).is_some());
    let team = std::sync::Arc::clone(&fixture.team);
    let deleting = {
        let job = job.clone();
        tokio::spawn(async move {
            let mut cancel = delete(&[&job]);
            cancel.cancel = true;
            team.delete(cancel).await.unwrap()
        })
    };
    assert_eq!(claude.signal().await, Some(Signal::Term));
    claude.exit(143).await;
    let answer = deleting.await.unwrap();
    assert_eq!(answer.deleted, std::slice::from_ref(&job));
    assert!(fixture.team.job(&job).is_none());
}

#[tokio::test]
async fn a_cancel_still_under_way_holds_the_deletion_back() {
    let mut fixture = fixture().await;
    let (job, mut claude) = fixture.started(json!({})).await;
    fixture
        .team
        .cancel(&job, cm_proto::TeamSpeaker::User)
        .await
        .unwrap();
    let answer = fixture.team.delete(delete(&[&job])).await.unwrap();
    assert_eq!(refused(&answer), [TeamDeleteReason::Stopping]);
    assert_eq!(claude.signal().await, Some(Signal::Term));
    claude.exit(143).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Cancelled)
        .await;
    for _ in 0..200 {
        if fixture.team.delete(delete(&[&job])).await.unwrap().deleted == [job.clone()] {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("never deleted once stopped");
}

#[tokio::test]
async fn cleaning_up_with_the_deletion_follows_the_clean_up_rules() {
    let mut fixture = fixture().await;
    let job = done(&mut fixture).await;
    let mut asked = delete(&[&job]);
    asked.clean = true;
    let answer = fixture.team.delete(asked.clone()).await.unwrap();
    assert_eq!(refused(&answer), [TeamDeleteReason::NeedsForce]);
    assert!(answer.refused[0].message.contains("not committed"));
    assert_eq!(
        answer.refused[0].loss,
        Some(cm_proto::TeamWorkLoss::Uncommitted)
    );
    assert!(fixture.team.job(&job).is_some(), "kept");
    assert_eq!(fixture.linux.worktrees.lock().unwrap().len(), 1);
    asked.force = true;
    let answer = fixture.team.delete(asked).await.unwrap();
    assert_eq!(answer.deleted, std::slice::from_ref(&job));
    assert!(ran_git(&fixture, &["worktree", "remove"]));
    assert!(fixture.linux.worktrees.lock().unwrap().is_empty());
    assert!(ran_git(&fixture, &["branch", "-D"]));
}
