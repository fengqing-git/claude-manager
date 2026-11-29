//! After a task: its session for taking over, the full report with the branch's files (also
//! while the helper is stopped), clean-up of the worktree and branch, and failures in plain
//! words.

use bytes::Bytes;
use cm_proto::{Event, TeamChangedFile, TeamJobState};
use serde_json::json;

use super::super::jobs::Refusal;
use super::{FakeClaude, Fixture, SESSION, fixture, result};
use crate::runtime::SessionOutput;

async fn done(fixture: &Fixture, job: &str, claude: FakeClaude) {
    claude.say(result("## What I did\nIt", false)).await;
    claude.exit(0).await;
    fixture
        .until(job, |job| job.state == TeamJobState::Review)
        .await;
}

fn refusal(refused: Refusal) -> String {
    match refused {
        Refusal::NotNow(reason) | Refusal::Coded { text: reason, .. } => reason,
        Refusal::Unknown => panic!("the task is known"),
    }
}

/// Git commands run since `from`, with the account that ran them.
fn git_since(fixture: &Fixture, from: usize) -> Vec<(cm_model::InstanceId, Vec<String>)> {
    fixture.linux.programs.lock().unwrap()[from..]
        .iter()
        .filter(|(_, argv, _)| argv[0] == "git")
        .map(|(account, argv, _)| (*account, argv[1..].to_vec()))
        .collect()
}

#[tokio::test]
async fn clients_learn_the_helpers_session() {
    let mut fixture = fixture().await;
    let mut events = fixture.events.subscribe();
    let (job, _claude) = fixture.started(json!({})).await;
    assert_eq!(
        fixture.team.job(&job).unwrap().session.as_deref(),
        Some(SESSION)
    );
    assert_eq!(fixture.team.jobs()[0].session.as_deref(), Some(SESSION));
    let mut sessions = Vec::new();
    while let Ok(event) = events.try_recv() {
        if let Event::TeamJob(job) = event {
            sessions.push(job.session.clone());
        }
    }
    assert_eq!(
        sessions.first(),
        Some(&None),
        "none before Claude Code starts"
    );
    assert_eq!(sessions.last(), Some(&Some(SESSION.to_owned())));
}

#[tokio::test]
async fn the_full_report_lists_the_branchs_files_even_while_the_helper_is_stopped() {
    let mut fixture = fixture().await;
    let (job, claude) = fixture.started(json!({})).await;
    done(&fixture, &job, claude).await;
    let report = fixture.team.full_report(&job).await.unwrap();
    assert_eq!(report.report, "## What I did\nIt");
    assert!(report.diff_stat.contains("1 file changed"));
    assert_eq!(report.commits, ["abc1234 Fix the test"]);
    assert_eq!(report.uncommitted, ["?? notes.txt"]);
    let files = vec![
        TeamChangedFile {
            path: "src/a.rs".into(),
            added: Some(1),
            removed: Some(1),
        },
        TeamChangedFile {
            path: "logo.png".into(),
            added: None,
            removed: None,
        },
    ];
    assert_eq!(report.files, files);

    fixture.linux.stopped.lock().unwrap().push(fixture.helper);
    let before = fixture.linux.programs.lock().unwrap().len();
    let offline = fixture.team.full_report(&job).await.unwrap();
    assert_eq!(offline.files, files, "kept when the run ended");
    assert_eq!(offline.report, "## What I did\nIt");
    assert!(
        git_since(&fixture, before).is_empty(),
        "the helper is not started"
    );
    assert_eq!(
        fixture.team.full_report("t9999").await.unwrap_err(),
        Refusal::Unknown
    );
}

#[tokio::test]
async fn cleaning_waits_for_the_task_and_keeps_uncommitted_work_unless_forced() {
    let mut fixture = fixture().await;
    let (job, claude) = fixture.started(json!({})).await;
    let running = fixture.team.clean(&job, false, false).await.unwrap_err();
    assert!(refusal(running).contains("still running"));
    done(&fixture, &job, claude).await;

    let dirty = fixture.team.clean(&job, false, false).await.unwrap_err();
    assert!(refusal(dirty).contains("not committed"));
    assert_eq!(
        fixture.linux.worktrees.lock().unwrap().len(),
        1,
        "still there"
    );

    let before = fixture.linux.programs.lock().unwrap().len();
    let cleaned = fixture.team.clean(&job, false, true).await.unwrap();
    assert!(cleaned.cleaned);
    let worktree = fixture.team.job(&job).unwrap().worktree;
    let ran = git_since(&fixture, before);
    assert!(
        ran.iter().all(|(account, _)| *account == fixture.main),
        "{ran:?}"
    );
    assert!(
        ran.iter()
            .any(|(_, args)| { *args == ["worktree", "remove", "--force", worktree.as_str()] })
    );
    assert!(fixture.linux.worktrees.lock().unwrap().is_empty());
    let stored = fixture
        .store
        .call(|store| store.list_team_jobs())
        .await
        .unwrap();
    assert!(stored[0].cleaned);
    let gone = fixture.team.reply(&job, "more".into()).await.unwrap_err();
    assert!(refusal(gone).contains("worktree was removed"));
}

/// An agent on Windows wrote CRLF files: git in Linux sees them modified, but nothing real
/// is left. A real change still counts.
#[tokio::test]
async fn line_ending_only_changes_are_not_uncommitted_work() {
    let mut fixture = fixture().await;
    let (job, claude) = fixture.started(json!({})).await;
    *fixture.linux.worktree_status.lock().unwrap() = Some((
        " M src/crlf.rs\n M src/real.rs\n".into(),
        "0\t0\tsrc/crlf.rs\n2\t1\tsrc/real.rs\n".into(),
    ));
    done(&fixture, &job, claude).await;
    let report = fixture.team.full_report(&job).await.unwrap();
    assert_eq!(report.uncommitted, ["M src/real.rs"]);
    let dirty = fixture.team.clean(&job, false, false).await.unwrap_err();
    assert!(refusal(dirty).contains("not committed"));

    *fixture.linux.worktree_status.lock().unwrap() =
        Some((" M src/crlf.rs\n".into(), "0\t0\tsrc/crlf.rs\n".into()));
    let report = fixture.team.full_report(&job).await.unwrap();
    assert!(report.uncommitted.is_empty(), "{:?}", report.uncommitted);
    let before = fixture.linux.programs.lock().unwrap().len();
    let cleaned = fixture.team.clean(&job, false, false).await.unwrap();
    assert!(cleaned.cleaned, "no force needed");
    let worktree = fixture.team.job(&job).unwrap().worktree;
    assert!(
        git_since(&fixture, before)
            .iter()
            .any(|(_, args)| *args == ["worktree", "remove", "--force", worktree.as_str()]),
        "git itself needs --force for the line endings"
    );
}

#[tokio::test]
async fn a_branch_is_deleted_only_once_merged_unless_forced() {
    let mut fixture = fixture().await;
    let (job, claude) = fixture.started(json!({})).await;
    done(&fixture, &job, claude).await;
    *fixture.linux.is_worktree_clean.lock().unwrap() = true;
    let branch = fixture.team.job(&job).unwrap().branch;

    let unmerged = fixture.team.clean(&job, true, false).await.unwrap_err();
    assert!(refusal(unmerged).contains("is not merged"));
    assert_eq!(
        fixture.linux.worktrees.lock().unwrap().len(),
        1,
        "nothing is removed when the branch stays"
    );

    *fixture.linux.is_merged.lock().unwrap() = true;
    let before = fixture.linux.programs.lock().unwrap().len();
    assert!(fixture.team.clean(&job, true, false).await.unwrap().cleaned);
    let ran = git_since(&fixture, before);
    assert!(
        ran.iter()
            .any(|(_, args)| *args == ["branch", "-D", branch.as_str()])
    );
    assert!(
        ran.iter()
            .any(|(_, args)| args.first().map(String::as_str) == Some("merge-base"))
    );

    // Forcing skips the merge check.
    let (other, claude) = fixture.started(json!({})).await;
    done(&fixture, &other, claude).await;
    *fixture.linux.is_merged.lock().unwrap() = false;
    assert!(
        fixture
            .team
            .clean(&other, true, true)
            .await
            .unwrap()
            .cleaned
    );
}

#[tokio::test]
async fn only_the_worktree_claude_manager_made_is_ever_removed() {
    let mut fixture = fixture().await;
    let (job, claude) = fixture.started(json!({})).await;
    done(&fixture, &job, claude).await;
    *fixture.linux.is_worktree_clean.lock().unwrap() = true;
    let repo = fixture.repo.display().to_string();
    for moved in [
        "/etc/.claude/worktrees/cm-lucky-t0000a".to_owned(),
        format!("{repo}/.claude/worktrees/cm-other-{job}"),
        format!("{repo}/src"),
        // Shaped right, but outside every shared folder.
        format!("/etc/.claude/worktrees/cm-lucky-{job}"),
    ] {
        fixture.team.board().get_mut(&job).unwrap().job.worktree = moved.clone();
        let before = fixture.linux.programs.lock().unwrap().len();
        let refused = refusal(fixture.team.clean(&job, true, true).await.unwrap_err());
        assert!(
            refused.contains("not where Claude Manager put it")
                || refused.contains("no longer in a folder shared"),
            "{moved}: {refused}"
        );
        assert!(git_since(&fixture, before).is_empty(), "{moved}");
    }
}

#[tokio::test]
async fn cleaning_never_starts_an_account() {
    let mut fixture = fixture().await;
    let (job, claude) = fixture.started(json!({})).await;
    done(&fixture, &job, claude).await;
    *fixture.linux.is_worktree_clean.lock().unwrap() = true;
    fixture.linux.stopped.lock().unwrap().push(fixture.main);
    let before = fixture.linux.programs.lock().unwrap().len();
    fixture.team.clean(&job, false, false).await.unwrap();
    let ran = git_since(&fixture, before);
    assert!(!ran.is_empty());
    assert!(ran.iter().all(|(account, _)| *account == fixture.helper));

    let (other, claude) = fixture.started(json!({})).await;
    done(&fixture, &other, claude).await;
    fixture.linux.stopped.lock().unwrap().push(fixture.helper);
    let refused = fixture.team.clean(&other, false, false).await.unwrap_err();
    assert!(refusal(refused).contains("start the main account or the helper"));
}

#[tokio::test]
async fn failures_say_why_in_plain_words() {
    let mut fixture = fixture().await;
    let (job, claude) = fixture.started(json!({})).await;
    claude
        .say(result("Invalid API key · Please run /login", true))
        .await;
    claude.exit(1).await;
    let snapshot = fixture.waited(&job).await;
    assert_eq!(snapshot["state"], "failed");
    assert_eq!(
        snapshot["note"],
        "Lucky's Claude Code is not signed in. Open Lucky and sign in to Claude, then try the task again; it continues without being handed over again."
    );
    assert_eq!(
        fixture.team.job(&job).unwrap().note_kind,
        Some(cm_proto::TeamNoteKind::SignedOut),
        "clients can offer the sign-in"
    );

    let (job, claude) = fixture.started(json!({})).await;
    claude
        .output
        .send(SessionOutput::Stderr(Bytes::from_static(
            "5-hour limit reached ∙ resets 7pm (Asia/Taipei)\n".as_bytes(),
        )))
        .await
        .unwrap();
    claude.exit(1).await;
    *fixture.language.lock().unwrap() = cm_model::Language::ZhTw;
    // Lucky rests until its limit resets and the task waits for a worker (`recovery`).
    fixture
        .until(&job, |job| job.state == TeamJobState::Queued)
        .await;
    let note = fixture.team.job(&job).unwrap().note.unwrap();
    assert!(
        note.starts_with("Lucky 的 5 小時額度已用完，") && note.contains("前不接任務"),
        "{note}"
    );
    fixture
        .team
        .cancel(&job, cm_proto::TeamSpeaker::User)
        .await
        .unwrap();
    // Its 5-hour window resets: a task handed to it by name starts again.
    fixture.team.forget_quota(fixture.helper);

    *fixture.language.lock().unwrap() = cm_model::Language::En;
    let (job, claude) = fixture.started(json!({})).await;
    claude
        .output
        .send(SessionOutput::Stderr(Bytes::from_static(
            b"\nSegmentation fault\n",
        )))
        .await
        .unwrap();
    claude.exit(139).await;
    assert_eq!(
        fixture.waited(&job).await["note"],
        "Claude Code ended without a report (exit code 139): Segmentation fault"
    );
}

#[tokio::test]
async fn each_run_has_its_own_start_and_end() {
    let mut fixture = fixture().await;
    let (job, claude) = fixture.started(json!({})).await;
    let first = fixture.team.job(&job).unwrap();
    let started = first.run_started_at.expect("the run started");
    assert!(first.run_ended_at.is_none());
    done(&fixture, &job, claude).await;
    let ended = fixture
        .team
        .job(&job)
        .unwrap()
        .run_ended_at
        .expect("the run ended");
    assert!(ended >= started);

    fixture.team.reply(&job, "more".into()).await.unwrap();
    let again = fixture.team.job(&job).unwrap();
    assert!(again.run_started_at.unwrap() >= ended);
    assert!(again.run_ended_at.is_none(), "a new run clears the end");
    let claude = fixture.claudes.recv().await.unwrap();
    done(&fixture, &job, claude).await;
    *fixture.linux.is_worktree_clean.lock().unwrap() = true;
    let before = fixture.team.job(&job).unwrap();
    fixture.team.clean(&job, false, false).await.unwrap();
    let cleaned = fixture.team.job(&job).unwrap();
    assert_eq!(
        (cleaned.run_started_at, cleaned.run_ended_at),
        (before.run_started_at, before.run_ended_at),
        "cleaning up is not a run"
    );
    let stored = fixture
        .store
        .call(|store| store.list_team_jobs())
        .await
        .unwrap();
    let millis = |time: Option<jiff::Timestamp>| time.map(|time| time.as_millisecond());
    assert_eq!(
        millis(stored[0].run_started_at),
        millis(before.run_started_at)
    );
    assert_eq!(millis(stored[0].run_ended_at), millis(before.run_ended_at));
}

#[tokio::test]
async fn files_not_kept_are_read_in_the_main_accounts_linux() {
    let mut fixture = fixture().await;
    let (job, claude) = fixture.started(json!({})).await;
    done(&fixture, &job, claude).await;
    // As a run from before files were kept left it.
    fixture
        .team
        .board()
        .get_mut(&job)
        .unwrap()
        .outcome
        .as_mut()
        .unwrap()
        .files
        .clear();
    fixture.linux.stopped.lock().unwrap().push(fixture.helper);
    let before = fixture.linux.programs.lock().unwrap().len();
    let report = fixture.team.full_report(&job).await.unwrap();
    assert_eq!(report.files.len(), 2);
    let ran = git_since(&fixture, before);
    assert!(!ran.is_empty());
    assert!(
        ran.iter().all(|(account, _)| *account == fixture.main),
        "{ran:?}"
    );

    // Kept now, so nobody's Linux is asked again; with both stopped the kept files stay.
    fixture.linux.stopped.lock().unwrap().push(fixture.main);
    let before = fixture.linux.programs.lock().unwrap().len();
    assert_eq!(fixture.team.full_report(&job).await.unwrap().files.len(), 2);
    assert!(git_since(&fixture, before).is_empty());
}
