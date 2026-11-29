//! What neither a main account nor a helper can get around: lists and folders checked again
//! on every continuation, paths checked before they are opened, one call per id, wishes and
//! messages that are never lost, and team tools that stay closed after helping.

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_proto::{Signal, TeamJobState};
use cm_store::TeamSettingsRecord;
use jiff::Timestamp;
use serde_json::{Value, json};
use tokio::sync::{mpsc, watch};
use tokio_util::sync::CancellationToken;

use super::super::board::Wish;
use super::super::delegate::Caller;
use super::super::linux::Process;
use super::super::runner::Task;
use super::{SESSION, fixture, result, tool_use};
use crate::mcp::{GuestPipe, ToGuest};
use crate::runtime::{SessionInput, SessionOutput};

/// Finishes the run with a report.
async fn done(fixture: &super::Fixture, job: &str, claude: super::FakeClaude) {
    claude.say(result("## What I did\nIt", false)).await;
    claude.exit(0).await;
    fixture
        .until(job, |job| job.state == TeamJobState::Review)
        .await;
}

async fn set_helpers(fixture: &super::Fixture, helpers: Vec<cm_model::InstanceId>) {
    let main = fixture.main;
    fixture
        .store
        .call(move |store| {
            store.set_team_settings(&TeamSettingsRecord {
                instance: main,
                enabled: true,
                helpers,
                agents: Vec::new(),
                factory_running: true,
            })
        })
        .await
        .unwrap();
}

#[tokio::test]
async fn continuing_needs_the_helper_still_listed_and_its_folder_still_shareable() {
    let mut fixture = fixture().await;
    let (job, mut claude) = fixture.started(json!({})).await;
    fixture.team.pause(&job).await.unwrap();
    assert_eq!(claude.signal().await, Some(Signal::Int));
    claude.exit(130).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Paused)
        .await;

    set_helpers(&fixture, vec![fixture.other]).await;
    let refused = fixture.team.resume(&job, None).await.unwrap_err();
    assert_eq!(
        refused,
        super::super::jobs::Refusal::NotNow("Main may no longer hand tasks to Lucky".into())
    );
    let (answer, is_error) = fixture
        .call("reply", json!({"job": job, "message": "more"}))
        .await;
    assert!(is_error);
    assert!(answer["error"].as_str().unwrap().contains("no longer"));

    set_helpers(&fixture, vec![fixture.helper]).await;
    let (folder, helper) = (fixture.folder, fixture.helper);
    fixture
        .store
        .call(move |store| store.set_folder_read_only(folder, helper, true))
        .await
        .unwrap();
    // A folder it only reads is made one it may change as it goes on; one that cannot be
    // given to it says why.
    *fixture.linux.share_error.lock().unwrap() =
        Some("another folder now sits at /repo; share it again in Claude Manager".into());
    let (answer, is_error) = fixture.call("resume", json!({"job": job})).await;
    assert!(is_error);
    let refusal = answer["error"].as_str().unwrap();
    assert!(refusal.contains("Lucky cannot work in"), "{refusal}");
    assert!(refusal.contains("another folder now sits at"), "{refusal}");
    assert_eq!(fixture.team.job(&job).unwrap().state, TeamJobState::Paused);
    assert!(fixture.claudes.try_recv().is_err(), "nothing ran again");
}

#[tokio::test]
async fn a_working_folder_is_checked_as_written_before_it_is_opened() {
    let fixture = fixture().await;
    let outside = fixture.root.join("elsewhere");
    let link = fixture.repo.join("src/away");
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    let delegate = json!({"account": "Lucky", "task": "x", "title": "t"});
    for cwd in [link, outside, fixture.root.join("missing")] {
        let caller = Caller::new(fixture.main, cwd.clone(), None);
        let (answer, is_error) = fixture.call_as(&caller, "delegate", delegate.clone()).await;
        assert!(is_error);
        assert_eq!(
            answer["error"],
            format!(
                "{} is not in a folder shared with this account",
                cwd.display()
            )
        );
    }
}

#[tokio::test]
async fn a_call_id_in_flight_cannot_be_reused_and_unknown_tools_are_logged_as_such() {
    let mut fixture = fixture().await;
    let (job, claude) = fixture.started(json!({})).await;
    let (input, mut reads) = mpsc::channel(64);
    let (writes, output) = mpsc::channel(64);
    let cancel = CancellationToken::new();
    let serving = tokio::spawn(super::super::serve(
        Arc::clone(&fixture.team),
        fixture.main,
        fixture.repo.join("src"),
        None,
        false,
        GuestPipe { input, output },
        cancel.clone(),
    ));
    let send = |message: Value| {
        let writes = writes.clone();
        async move {
            writes
                .send(Bytes::from(format!("{message}\n")))
                .await
                .unwrap();
        }
    };
    let mut answer = async || -> Value {
        let Some(ToGuest::Data(bytes)) = reads.recv().await else {
            panic!("expected an answer");
        };
        serde_json::from_slice(&bytes).unwrap()
    };
    let wait = json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call",
        "params": {"name": "wait", "arguments": {"jobs": [job], "wait_ms": 20000}}});
    send(wait.clone()).await;
    send(wait).await;
    let refused = answer().await;
    assert_eq!(refused["id"], 7);
    assert_eq!(refused["error"]["code"], -32600, "{refused}");
    send(json!({"jsonrpc": "2.0", "id": 8, "method": "tools/call",
        "params": {"name": "evil\tname\nhere", "arguments": {}}}))
    .await;
    let unknown = answer().await;
    assert_eq!(unknown["id"], 8);
    assert_eq!(unknown["result"]["isError"], true);
    claude.say(result("report", false)).await;
    claude.exit(0).await;
    let waited = answer().await;
    assert_eq!(waited["id"], 7);
    let log = std::fs::read_to_string(
        super::super::report::folder(&fixture.instances, fixture.main).join("calls.log"),
    )
    .unwrap();
    assert!(log.contains("\tMain\tunknown\t"), "{log}");
    assert!(!log.contains("evil"), "{log}");
    cancel.cancel();
    serving.await.unwrap();
}

#[tokio::test]
async fn a_cancel_made_while_claude_code_starts_is_not_lost() {
    let fixture = fixture().await;
    for (wished, expected, state) in [
        (Wish::Cancel, Signal::Term, TeamJobState::Cancelled),
        (Wish::Shutdown, Signal::Int, TeamJobState::Paused),
    ] {
        let (_wishes, mut wish) = watch::channel(wished);
        let (input, mut inputs) = mpsc::channel(64);
        let (outputs, output) = mpsc::channel(64);
        let process = Process {
            input,
            output,
            ending: None,
            terminate: CancellationToken::new(),
            _keep: Box::new(()),
        };
        let task = Task {
            leader: fixture.main,
            leader_name: "Main".into(),
            git: fixture.main,
            git_name: "Main".into(),
            doer: super::super::runner::Doer::Account(fixture.helper),
            helper_name: "Lucky".into(),
            helper_slug: "lucky".into(),
            branch: "cm/lucky/t0000a".into(),
            worktree: fixture.repo.join(".claude/worktrees/cm-lucky-t0000a"),
            repository: fixture.repo.clone(),
            base_folder: fixture.repo.clone(),
            base: "abc".into(),
            session: Some(SESSION.into()),
            model: None,
            effort: None,
            origin: "team:t0000a".into(),
            kept_task: None,
            brief: None,
        };
        let team = Arc::clone(&fixture.team);
        let supervising = tokio::spawn(async move {
            super::super::supervise::supervise(
                &team,
                "t0000a",
                &task,
                process,
                super::super::live::feed::Feed::Text("go".into()),
                super::super::output::Parser::claude(),
                &mut wish,
            )
            .await
        });
        let signal = loop {
            match inputs.recv().await.unwrap() {
                SessionInput::Signal(signal) => break signal,
                _ => continue,
            }
        };
        assert_eq!(signal, expected);
        outputs
            .send(SessionOutput::Exit(cm_proto::ExitStatus::Code(143)))
            .await
            .unwrap();
        assert_eq!(supervising.await.unwrap().state, state);
    }
}

#[tokio::test]
async fn pruning_keeps_a_task_that_runs_again() {
    let mut fixture = fixture().await;
    let (job, claude) = fixture.started(json!({})).await;
    done(&fixture, &job, claude).await;
    fixture
        .team
        .reply(&job, "and the docs".into())
        .await
        .unwrap();
    let _again = fixture.claudes.recv().await.unwrap();
    // The database has not caught up with the reply yet, and 50 newer tasks finished.
    let mut stale = fixture.team.board().get(&job).unwrap().record();
    stale.state = "done".into();
    stale.updated_at = Timestamp::UNIX_EPOCH;
    let mut newer = Vec::new();
    for n in 0..50 {
        let mut record = stale.clone();
        record.id = format!("tp{n:03}");
        record.updated_at = Timestamp::now();
        newer.push(record);
    }
    fixture
        .store
        .call(move |store| {
            store.save_team_job(&stale)?;
            for record in &newer {
                store.save_team_job(record)?;
            }
            Ok(())
        })
        .await
        .unwrap();
    fixture.team.prune(fixture.main).await;
    assert_eq!(fixture.team.job(&job).unwrap().state, TeamJobState::Working);
    let stored = fixture
        .store
        .call(|store| store.list_team_jobs())
        .await
        .unwrap();
    let row = stored
        .iter()
        .find(|row| row.id == job)
        .expect("its row is back");
    assert_eq!(row.state, "working");
}

#[tokio::test]
async fn a_message_a_pause_kept_from_the_helper_goes_with_the_next_resume() {
    let mut fixture = fixture().await;
    let (job, claude) = fixture.started(json!({})).await;
    done(&fixture, &job, claude).await;
    let booting = Arc::new(tokio::sync::Semaphore::new(0));
    *fixture.linux.booting.lock().unwrap() = Some(Arc::clone(&booting));
    fixture
        .team
        .reply(&job, "Look at b.rs again".into())
        .await
        .unwrap();
    fixture.team.pause(&job).await.unwrap();
    fixture
        .until(&job, |job| job.state == TeamJobState::Paused)
        .await;
    *fixture.linux.booting.lock().unwrap() = None;
    fixture.team.resume(&job, None).await.unwrap();
    let mut again = fixture.claudes.recv().await.unwrap();
    assert_eq!(again.read_input().await, "Look at b.rs again");
    drop(booting);
}

#[tokio::test]
async fn only_the_first_init_of_a_run_counts() {
    let mut fixture = fixture().await;
    let mut events = fixture.events.subscribe();
    let (job, claude) = fixture.started(json!({})).await;
    while events.try_recv().is_ok() {}
    for n in 0..20 {
        claude
            .say(json!({"type": "system", "subtype": "init", "session_id": format!("s-{n}"), "model": "x"}))
            .await;
    }
    claude
        .say(tool_use("a", "Read", json!({"file_path": "a.rs"})))
        .await;
    fixture
        .until(&job, |job| job.step.as_deref() == Some("Read a.rs"))
        .await;
    let session = fixture.team.board().get(&job).unwrap().session.clone();
    assert_eq!(session.as_deref(), Some(SESSION));
    assert_eq!(
        fixture.team.job(&job).unwrap().model.as_deref(),
        Some("claude-opus-4-1")
    );
    let mut count = 0;
    while events.try_recv().is_ok() {
        count += 1;
    }
    assert!(count <= 2, "{count} events");
}

#[tokio::test]
async fn a_helper_keeps_its_team_tools_closed_until_its_linux_restarts() {
    let mut fixture = fixture().await;
    let (helper, other) = (fixture.helper, fixture.other);
    fixture
        .store
        .call(move |store| {
            store.set_team_settings(&TeamSettingsRecord {
                instance: helper,
                enabled: true,
                helpers: vec![other],
                agents: Vec::new(),
                factory_running: true,
            })
        })
        .await
        .unwrap();
    let (job, claude) = fixture.started(json!({})).await;
    done(&fixture, &job, claude).await;
    let refused = fixture.team.admits(fixture.helper).await.unwrap_err();
    assert!(
        refused.contains("since its Linux last started"),
        "{refused}"
    );
    assert!(fixture.team.admits(fixture.main).await.is_ok());
    *fixture.linux.started.lock().unwrap() = Some(Timestamp::now());
    assert!(fixture.team.admits(fixture.helper).await.is_ok());
}

#[tokio::test]
async fn a_taken_branch_moves_the_task_to_the_next_name() {
    let mut fixture = fixture().await;
    *fixture.linux.is_first_branch_taken.lock().unwrap() = true;
    let (job, claude) = fixture.started(json!({})).await;
    let moved = fixture.team.job(&job).unwrap();
    assert_eq!(moved.branch, format!("cm/lucky/{job}-2"));
    assert!(moved.worktree.ends_with(&format!("cm-lucky-{job}-2")));
    assert!(moved.note.unwrap().contains("already existed"));
    assert!(
        claude
            .option("--append-system-prompt")
            .unwrap()
            .contains(&format!("cm/lucky/{job}-2"))
    );
    assert!(claude.cwd.ends_with(format!("cm-lucky-{job}-2")));
}

#[tokio::test]
async fn the_report_is_kept_as_soon_as_it_arrives() {
    let mut fixture = fixture().await;
    let (job, claude) = fixture.started(json!({})).await;
    claude.say(result("## What I did\nKept", false)).await;
    let file =
        super::super::report::folder(&fixture.instances, fixture.main).join(format!("{job}.md"));
    for _ in 0..500 {
        if file.is_file() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "## What I did\nKept"
    );
    assert_eq!(fixture.team.job(&job).unwrap().state, TeamJobState::Working);
    claude.exit(0).await;
}

#[tokio::test]
async fn the_app_reads_notes_in_its_language_and_the_main_account_in_english() {
    let mut fixture = fixture().await;
    let (job, mut claude) = fixture.started(json!({})).await;
    fixture.team.pause(&job).await.unwrap();
    assert_eq!(claude.signal().await, Some(Signal::Int));
    claude.exit(130).await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Paused)
        .await;
    *fixture.language.lock().unwrap() = cm_model::Language::ZhTw;
    assert_eq!(
        fixture.team.job(&job).unwrap().note.as_deref(),
        Some("在一步完成後暫停。")
    );
    let listed = fixture.team.jobs();
    assert_eq!(listed[0].note.as_deref(), Some("在一步完成後暫停。"));
    let snapshot = fixture.waited(&job).await;
    assert_eq!(snapshot["note"], "Paused after a step finished.");
    assert_eq!(snapshot["base"], super::super::testing::COMMIT);
    let stored = fixture
        .store
        .call(|store| store.list_team_jobs())
        .await
        .unwrap();
    assert_eq!(
        stored[0].note.as_deref(),
        Some(r#"{"kind":"paused","step":null,"hostJobs":[]}"#)
    );
}

#[tokio::test]
async fn a_helper_with_its_own_git_identity_commits_as_itself() {
    let mut fixture = fixture().await;
    *fixture.linux.has_git_identity.lock().unwrap() = true;
    let (_job, claude) = fixture.started(json!({})).await;
    assert!(claude.env.is_empty(), "{:?}", claude.env);
}

#[tokio::test]
async fn a_base_that_is_not_a_commit_is_refused_at_once() {
    let fixture = fixture().await;
    let (answer, is_error) = fixture
        .call(
            "delegate",
            json!({"account": "Lucky", "task": "x", "title": "t", "base": "nope"}),
        )
        .await;
    assert!(is_error);
    assert!(
        answer["error"]
            .as_str()
            .unwrap()
            .contains("nope is not a commit")
    );
    assert!(fixture.team.jobs().is_empty());
}
