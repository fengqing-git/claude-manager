//! Landing a goal (`teams.landGoal`) and trying a merge again (`teams.retryMerge`): each
//! refusal leaves the folder as it was; git only ever runs the fixed commands, and never
//! pushes.

use cm_proto::{ErrorCode, TeamIntegrationState, TeamJobState, TeamMergeState, TeamSpeaker};
use pretty_assertions::assert_eq;

use super::{Bench, GOAL, item};

/// A goal with task t0001 (`notes.txt`'s second line) merged into its branch.
async fn merged_goal() -> Bench {
    let bench = Bench::new().await;
    bench.task("t0001", "Codec", &[], TeamJobState::Done).await;
    bench.commit_on("cm/lucky/t0001", "notes.txt", "one\nTWO\nthree\n");
    bench.accept("t0001").await;
    bench
        .until("merged", |found| {
            found
                .items
                .first()
                .is_some_and(|item| item.state == TeamMergeState::Merged)
        })
        .await;
    bench
}

async fn refusal(bench: &Bench) -> (String, cm_proto::ApiError) {
    let error = bench
        .team
        .land_goal(GOAL, &bench.key.repository)
        .await
        .unwrap_err();
    (error.param("reason").unwrap_or_default().to_owned(), error)
}

/// Every git command the queue ran is one of the fixed table's, with hooks off; none pushes.
pub(super) fn only_fixed_commands(bench: &Bench) {
    const ALLOWED: [&str; 13] = [
        "rev-parse",
        "symbolic-ref",
        "update-ref",
        "merge-base",
        "merge-tree",
        "commit-tree",
        "worktree",
        "checkout",
        "grep",
        "status",
        "merge",
        "config",
        "check-ignore",
    ];
    for argv in bench.linux.argvs() {
        assert!(!argv.iter().any(|arg| arg == "push"), "{argv:?}");
        if argv[0] != "git" {
            continue;
        }
        let mut words = argv[1..].iter().map(String::as_str).peekable();
        let mut has_no_hooks = false;
        loop {
            match words.peek() {
                Some(&"-c") => {
                    words.next();
                    has_no_hooks |= words.next() == Some("core.hooksPath=/dev/null");
                }
                Some(&"--literal-pathspecs" | &"--no-optional-locks") => {
                    words.next();
                }
                _ => break,
            }
        }
        let command = words.next().unwrap_or_default();
        assert!(ALLOWED.contains(&command), "{argv:?}");
        // The task worktrees' own helpers, which run no hook: who commits, the exclude file,
        // the worktree list and their removal.
        let is_helper = matches!(command, "config" | "check-ignore" | "worktree")
            || (command == "rev-parse" && words.next() == Some("--git-path"));
        assert!(has_no_hooks || is_helper, "{argv:?}");
    }
}

#[tokio::test]
async fn landing_fast_forwards_the_work_branch() {
    let bench = merged_goal().await;
    let head = bench.branch_head();
    let landed = bench
        .team
        .land_goal(GOAL, &bench.key.repository)
        .await
        .unwrap();
    assert_eq!(landed.state, TeamIntegrationState::Landed);
    let landing = landed.landed.unwrap();
    assert_eq!(
        (landing.into.as_str(), landing.commit.as_str()),
        ("main", head.as_str())
    );
    assert!(landing.is_fast_forward);
    assert_eq!(bench.git(&["rev-parse", "main"]), head);
    assert_eq!(
        std::fs::read_to_string(bench.repo.join("notes.txt")).unwrap(),
        "one\nTWO\nthree\n"
    );
    assert_eq!(landed.synced.as_deref(), Some(head.as_str()));
    let (reason, _) = refusal(&bench).await;
    assert_eq!(reason, "nothing_to_land");
    only_fixed_commands(&bench);
}

#[tokio::test]
async fn landing_after_the_work_branch_moved_makes_a_merge_commit() {
    let bench = merged_goal().await;
    let head = bench.branch_head();
    bench.commit_on_main("lead.txt", "lead\n");
    let landed = bench
        .team
        .land_goal(GOAL, &bench.key.repository)
        .await
        .unwrap();
    let landing = landed.landed.unwrap();
    assert!(!landing.is_fast_forward);
    assert_eq!(landing.commit, head);
    let main = bench.git(&["rev-parse", "main"]);
    assert_eq!(
        bench.git(&["log", "-1", "--format=%s", "main"]),
        "Merge cm/goal/oabc12: Ship the editor"
    );
    assert_eq!(bench.git(&["rev-parse", "main^2"]), head);
    assert_eq!(
        landed.head.as_deref(),
        Some(main.as_str()),
        "the next round starts from it"
    );
    assert_eq!(bench.branch_head(), main);
    assert!(bench.repo.join("lead.txt").exists() && bench.repo.join("notes.txt").exists());
    only_fixed_commands(&bench);
}

#[tokio::test]
async fn landing_is_refused_and_the_folder_left_as_it_was() {
    let bench = merged_goal().await;
    let main = bench.git(&["rev-parse", "main"]);

    // Busy while the branch is merging or checking.
    {
        let lock = bench.team.integration.lock(&bench.key);
        let _held = lock.lock().await;
        assert_eq!(refusal(&bench).await.0, "busy");
    }

    // Uncommitted changes, staged or not.
    std::fs::write(bench.repo.join("README.md"), "# Changed\n").unwrap();
    let (reason, error) = refusal(&bench).await;
    assert_eq!(reason, "dirty");
    assert_eq!(error.param("files"), Some("README.md"));
    assert_eq!(error.param("count"), None, "every file is listed");
    std::fs::write(bench.repo.join("notes.txt"), "changed\n").unwrap();
    bench.git(&["add", "notes.txt"]);
    let (_, error) = refusal(&bench).await;
    assert_eq!(
        error.param("files"),
        Some("README.md\nnotes.txt"),
        "one a line, staged too"
    );
    bench.git(&["reset", "-q", "--hard"]);

    // Another branch checked out.
    bench.git(&["checkout", "-q", "-b", "elsewhere"]);
    let (reason, error) = refusal(&bench).await;
    assert_eq!(reason, "branch_changed");
    assert_eq!(error.param("branch"), Some("elsewhere"));
    bench.git(&["checkout", "-q", "main"]);

    // The same line changed on main: a conflict, and the folder untouched.
    let conflicting = bench.commit_on_main("notes.txt", "one\nmain\nthree\n");
    let (reason, error) = refusal(&bench).await;
    assert_eq!(reason, "conflict");
    assert_eq!(error.param("files"), Some("notes.txt"));
    assert_eq!(bench.git(&["rev-parse", "HEAD"]), conflicting);
    assert_eq!(bench.git(&["status", "--porcelain"]), "");
    assert_ne!(conflicting, main);

    let missing = bench
        .team
        .land_goal("ozzzzz", &bench.key.repository)
        .await
        .unwrap_err();
    assert_eq!(missing.code, ErrorCode::NotFound);
    only_fixed_commands(&bench);
}

#[tokio::test]
async fn a_goal_started_on_no_branch_cannot_land() {
    let bench = Bench::new().await;
    bench.git(&["checkout", "-q", "--detach"]);
    bench
        .task("t0001", "Codec", &[], TeamJobState::Queued)
        .await;
    bench.team.start_from("t0001", "HEAD").await;
    assert_eq!(refusal(&bench).await.0, "no_work_branch");
}

#[tokio::test]
async fn trying_a_merge_again_cancels_its_integration_task_and_keeps_its_place() {
    let bench = merged_goal().await;
    bench.hand_out();
    bench.task("t0002", "Second", &[], TeamJobState::Done).await;
    bench.commit_on("cm/lucky/t0002", "notes.txt", "one\n2\nthree\n");
    bench.accept("t0002").await;
    let stopped = bench
        .until("a conflict", |found| {
            found.state == TeamIntegrationState::Conflict
        })
        .await;
    let before = item(&stopped, "t0002").clone();
    let handed = before.integration_job.clone().unwrap();

    let not_found = bench.team.retry_merge("t9999").await.unwrap_err();
    assert_eq!(not_found.code, ErrorCode::NotFound);
    let merged = bench.team.retry_merge("t0001").await.unwrap_err();
    assert_eq!(merged.param("reason"), Some("not_retryable"));

    let job = bench.team.retry_merge("t0002").await.unwrap();
    assert_eq!(job.id, "t0002");
    assert_eq!(
        bench.team.job(&handed).unwrap().state,
        TeamJobState::Cancelled
    );
    let history = bench.team.history_entries(&handed).await.unwrap();
    assert!(history.iter().any(|entry| matches!(
        entry,
        cm_proto::TeamHistoryEntry::Cancelled(cancelled) if cancelled.by == TeamSpeaker::User
    )));
    // It conflicts again at once and gets a fresh round, in its old place.
    let again = bench
        .until("a conflict again", |found| {
            found.state == TeamIntegrationState::Conflict
                && item(found, "t0002").integration_job.as_deref() != Some(handed.as_str())
        })
        .await;
    let after = item(&again, "t0002");
    assert_eq!(after.queued_at, before.queued_at);
    assert_eq!(after.rounds, 1, "counted from none again");
    assert!(
        !bench
            .news()
            .await
            .iter()
            .any(|note| note.text.contains("ended without doing it")),
        "cancelled by the person: 監工 hears nothing of it"
    );
}

#[tokio::test]
async fn landing_takes_the_checks_worktree_away_and_keeps_the_branch() {
    let bench = Bench::new().await;
    bench
        .checks(vec![super::check_def("unit", true, false)])
        .await;
    bench.team.integration.stand_in(vec![super::result(
        "unit",
        cm_proto::TeamCheckOutcome::Passed,
        "ok\n",
    )]);
    bench.task("t0001", "Codec", &[], TeamJobState::Done).await;
    bench.commit_on("cm/lucky/t0001", "codec.rs", "codec\n");
    bench.accept("t0001").await;
    let merged = bench
        .until("merged", |found| {
            super::state_of(found, "t0001") == Some(TeamMergeState::Merged)
        })
        .await;
    let worktree = bench.repo.join(".claude/worktrees/cm-goal-oabc12");
    assert_eq!(merged.worktree.as_deref(), Some(worktree.to_str().unwrap()));
    assert!(worktree.join("codec.rs").exists(), "checked at the merge");
    let landed = bench
        .team
        .land_goal(GOAL, &bench.key.repository)
        .await
        .unwrap();
    assert_eq!(landed.worktree, None);
    assert!(!worktree.exists());
    assert!(!bench.git(&["worktree", "list"]).contains("cm-goal-oabc12"));
    assert_eq!(bench.branch_head(), bench.git(&["rev-parse", "main"]));
    only_fixed_commands(&bench);
}
