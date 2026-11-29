//! The queue: where tasks start, merge order, conflicts and their integration tasks, merge and
//! final checks, syncing the work branch, races on the branch, and a restart.

use cm_proto::{
    TaskSize, TeamCheckOutcome, TeamCheckWhen, TeamIntegrateCause, TeamIntegrationProblem,
    TeamIntegrationState, TeamJobState, TeamMergeItem, TeamMergeState, TeamPriority, WorkKind,
};
use jiff::Timestamp;
use pretty_assertions::assert_eq;

use super::{Bench, check_def, git, item, result, state_of};

/// The first parent's subjects of the integration branch, newest first.
fn subjects(bench: &Bench) -> Vec<String> {
    bench
        .git(&["log", "--first-parent", "--format=%s", "cm/goal/oabc12"])
        .lines()
        .map(str::to_owned)
        .collect()
}

fn parents(bench: &Bench, commit: &str) -> usize {
    bench
        .git(&["rev-list", "--parents", "-n", "1", commit])
        .split_whitespace()
        .count()
        - 1
}

#[tokio::test]
async fn the_first_task_to_start_makes_the_branch_and_starts_from_it() {
    let bench = Bench::new().await;
    bench
        .task("t0001", "Codec", &[], TeamJobState::Queued)
        .await;
    let base = bench.team.start_from("t0001", "HEAD").await;
    assert_eq!(base, bench.start, "from the work branch's commit");
    let made = bench.read().await.unwrap();
    assert_eq!(made.branch, "cm/goal/oabc12");
    assert_eq!(made.base, bench.start);
    assert_eq!(made.head.as_deref(), Some(bench.start.as_str()));
    assert_eq!(made.work_branch.as_deref(), Some("main"));
    assert_eq!(made.synced.as_deref(), Some(bench.start.as_str()));
    assert_eq!(made.state, TeamIntegrationState::Idle);
    assert_eq!(bench.branch_head(), bench.start);
    // A base of its own, or the default of another task: unchanged.
    assert_eq!(bench.team.start_from("t0001", "abc123").await, "abc123");

    // 監工's own work on main comes in before the next task starts: a fast-forward.
    let on_main = bench.commit_on_main("lead.txt", "lead\n");
    bench.task("t0002", "Docs", &[], TeamJobState::Queued).await;
    assert_eq!(bench.team.start_from("t0002", "HEAD").await, on_main);
    assert_eq!(
        bench.read().await.unwrap().synced.as_deref(),
        Some(on_main.as_str())
    );
}

#[tokio::test]
async fn a_folder_on_no_branch_still_gets_a_branch_but_no_sync() {
    let bench = Bench::new().await;
    bench.git(&["checkout", "-q", "--detach"]);
    bench
        .task("t0001", "Codec", &[], TeamJobState::Queued)
        .await;
    assert_eq!(bench.team.start_from("t0001", "HEAD").await, bench.start);
    let made = bench.read().await.unwrap();
    assert_eq!(made.work_branch, None);
    assert_eq!(made.synced, None);
}

#[tokio::test]
async fn accepted_tasks_merge_one_at_a_time_dependencies_first() {
    let bench = Bench::new().await;
    for (id, title, file) in [
        ("t0001", "Parser", "parser.rs"),
        ("t0002", "Lexer", "lexer.rs"),
        ("t0003", "Docs", "docs.md"),
    ] {
        let depends: &[&str] = if id == "t0001" { &["t0002"] } else { &[] };
        bench.task(id, title, depends, TeamJobState::Done).await;
        bench.commit_on(&format!("cm/lucky/{id}"), file, &format!("{title}\n"));
    }
    // Accepted in this order; the parser waits for the lexer it depends on.
    let mut integration = bench.team.ensure(&bench.key, "gabc12", None).await.unwrap();
    for (second, id) in [(1, "t0001"), (2, "t0002"), (3, "t0003")] {
        let commit = bench.git(&["rev-parse", &format!("cm/lucky/{id}")]);
        integration.items.push(TeamMergeItem {
            job: id.into(),
            state: TeamMergeState::Queued,
            commit,
            queued_at: Timestamp::from_second(second).unwrap(),
            at: Timestamp::from_second(second).unwrap(),
            conflict_files: Vec::new(),
            integration_job: None,
            rounds: 0,
            merge_commit: None,
            note: None,
        });
    }
    bench
        .team
        .keep(&mut integration, &["t0001", "t0002", "t0003"])
        .await;
    bench.team.wake_integration(&bench.key);
    let merged = bench
        .until("everything merged", |found| {
            found
                .items
                .iter()
                .all(|item| item.state == TeamMergeState::Merged)
        })
        .await;
    assert_eq!(
        subjects(&bench),
        [
            "Merge \"Docs\"",
            "Merge \"Parser\"",
            "Merge \"Lexer\"",
            "Start"
        ],
        "the lexer first, then the parser that waited for it; no task numbers"
    );
    let head = bench.branch_head();
    assert_eq!(merged.head.as_deref(), Some(head.as_str()));
    assert_eq!(parents(&bench, &head), 2, "a merge commit of two parents");
    assert_eq!(
        item(&merged, "t0003").merge_commit.as_deref(),
        Some(head.as_str())
    );
    let body = bench.git(&["log", "-1", "--format=%b", &head]);
    assert!(
        body.starts_with("Claude Manager merged cm/lucky/t0003 ("),
        "{body}"
    );
    let author = bench.git(&["log", "-1", "--format=%an <%ae>", &head]);
    assert_eq!(
        author,
        "Claude Manager <integration@claude-manager.invalid>"
    );
    // Each task shows its merge, and its history keeps it.
    let place = bench.team.job("t0002").unwrap().place.unwrap();
    assert_eq!(place.flow.merge.unwrap().state, TeamMergeState::Merged);
    let history = bench.team.history_entries("t0002").await.unwrap();
    assert!(history.iter().any(|entry| matches!(
        entry,
        cm_proto::TeamHistoryEntry::Merge(record) if record.outcome == TeamMergeState::Merged
    )));
}

#[tokio::test]
async fn a_task_already_on_the_branch_is_merged_without_a_commit() {
    let bench = Bench::new().await;
    bench
        .task("t0001", "Research", &[], TeamJobState::Done)
        .await;
    bench.git(&["branch", "cm/lucky/t0001", &bench.start]);
    bench.team.enqueue_merge("t0001").await;
    let merged = bench
        .until("merged", |found| {
            found
                .items
                .first()
                .is_some_and(|item| item.state == TeamMergeState::Merged)
        })
        .await;
    assert_eq!(merged.head.as_deref(), Some(bench.start.as_str()));
    assert_eq!(bench.branch_head(), bench.start);
}

#[tokio::test]
async fn a_conflict_stops_the_queue_and_the_lead_hears_when_no_task_is_handed_out() {
    let bench = Bench::new().await;
    for (id, title, file, text) in [
        ("t0001", "First", "notes.txt", "one\nTWO\nthree\n"),
        ("t0002", "Second", "notes.txt", "one\n2\nthree\n"),
        ("t0003", "Third", "other.txt", "other\n"),
    ] {
        bench.task(id, title, &[], TeamJobState::Done).await;
        bench.commit_on(&format!("cm/lucky/{id}"), file, text);
    }
    bench.accept("t0001").await;
    bench
        .until("the first merged", |found| {
            found
                .items
                .first()
                .is_some_and(|item| item.state == TeamMergeState::Merged)
        })
        .await;
    let head = bench.branch_head();
    bench.accept("t0002").await;
    let stopped = bench
        .until("a conflict", |found| {
            found.state == TeamIntegrationState::Conflict
        })
        .await;
    let second = item(&stopped, "t0002");
    assert_eq!(second.state, TeamMergeState::Conflict);
    assert_eq!(second.conflict_files, ["notes.txt"]);
    assert_eq!(
        second.integration_job, None,
        "spawn_task refused until part B2 lands"
    );
    assert_eq!(bench.branch_head(), head, "the branch did not move");
    bench.accept("t0003").await;
    let waiting = bench
        .until("the third queued", |found| {
            state_of(found, "t0003").is_some()
        })
        .await;
    assert_eq!(
        item(&waiting, "t0003").state,
        TeamMergeState::Queued,
        "the queue stops"
    );
    let news: Vec<_> = bench
        .news()
        .await
        .into_iter()
        .filter(|note| note.text.contains("could not hand out a task"))
        .collect();
    assert_eq!(news.len(), 1, "{news:#?}");
    assert_eq!(news[0].job, "t0002");
    assert_eq!(
        bench
            .team
            .job("t0002")
            .unwrap()
            .place
            .unwrap()
            .flow
            .merge
            .unwrap()
            .state,
        TeamMergeState::Conflict
    );
}

/// The full path once a task can be handed out: the integration task brings the commit in,
/// Claude Manager checks and accepts it, and the branch fast-forwards to it; the queue goes on.
#[tokio::test]
async fn an_integration_task_resolves_the_conflict_and_the_branch_fast_forwards() {
    let bench = Bench::new().await;
    bench.hand_out();
    for (id, title, file, text) in [
        ("t0001", "First", "notes.txt", "one\nTWO\nthree\n"),
        ("t0002", "Second", "notes.txt", "one\n2\nthree\n"),
        ("t0003", "Third", "other.txt", "other\n"),
    ] {
        bench.task(id, title, &[], TeamJobState::Done).await;
        bench.commit_on(&format!("cm/lucky/{id}"), file, text);
    }
    bench.accept("t0001").await;
    bench
        .until("the first merged", |found| {
            !found.items.is_empty() && found.items[0].state == TeamMergeState::Merged
        })
        .await;
    bench.accept("t0002").await;
    let stopped = bench
        .until("a conflict", |found| {
            found.state == TeamIntegrationState::Conflict
        })
        .await;
    bench.accept("t0003").await;
    let second = item(&stopped, "t0002").clone();
    let handed_id = second.integration_job.clone().expect("an integration task");
    assert_eq!(second.rounds, 1);
    let asks = bench.handed();
    let ask = &asks[0];
    assert_eq!(ask.title, "Integrate \"Second\"");
    assert!(matches!(
        bench.team.board().get("t0002").unwrap().note,
        Some(crate::team::note::Note::MergeConflict { ref files, ref integration, .. })
            if files == &["notes.txt"] && integration.as_deref() == Some("Integrate \"Second\"")
    ));
    assert_eq!(ask.work.kind, Some(WorkKind::Chores));
    assert_eq!(ask.work.size, Some(TaskSize::Small));
    assert_eq!(ask.priority, TeamPriority::High);
    assert_eq!(ask.continues.as_deref(), Some("t0002"));
    assert_eq!(ask.base, stopped.head);
    assert_eq!(ask.role.as_deref(), Some("coding"));
    let integrates = ask.flow.integrates.clone().unwrap();
    assert_eq!(
        (integrates.job.as_str(), integrates.cause, integrates.round),
        ("t0002", TeamIntegrateCause::Conflict, 1)
    );
    assert!(
        ask.task
            .contains(&format!("git merge --no-ff {}", second.commit)),
        "{}",
        ask.task
    );
    assert!(ask.task.contains("<integration-data-"), "{}", ask.task);
    assert!(ask.criteria.as_deref().unwrap().contains("notes.txt"));

    // The member merges with markers left in: sent back.
    let branch = format!("cm/lucky/{handed_id}");
    let worktree = bench.fixture.root.join("wt-integration");
    let place = worktree.display().to_string();
    bench.git(&[
        "worktree",
        "add",
        "-q",
        "-b",
        &branch,
        &place,
        stopped.head.as_deref().unwrap(),
    ]);
    let merging = cm_platform::std_child_output(
        std::process::Command::new("/usr/bin/git")
            .args([
                "-c",
                "user.name=T",
                "-c",
                "user.email=t@x.invalid",
                "merge",
                "--no-ff",
                "-q",
            ])
            .arg(&second.commit)
            .current_dir(&worktree),
    )
    .unwrap();
    assert!(!merging.status.success(), "it conflicts");
    git(&worktree, &["add", "notes.txt"]);
    git(&worktree, &["commit", "-q", "--no-edit"]);
    bench
        .team
        .change(&handed_id, true, |entry| {
            entry.job.state = TeamJobState::Review
        })
        .await;
    assert!(bench.team.integration_reported(&handed_id).await);
    let history = bench.team.history_entries(&handed_id).await.unwrap();
    assert!(
        history.iter().any(|entry| matches!(
            entry,
            cm_proto::TeamHistoryEntry::Review(review)
                if review.verdict == cm_proto::TeamVerdict::SentBack
                    && review.by == cm_proto::TeamSpeaker::Check
                    && review.text.contains("notes.txt")
        )),
        "conflict markers are still in: {history:#?}"
    );

    // Resolved: accepted by Claude Manager, and the branch fast-forwards to it.
    std::fs::write(worktree.join("notes.txt"), "one\nTWO and 2\nthree\n").unwrap();
    git(&worktree, &["commit", "-q", "-am", "Resolve"]);
    let tip = git(&worktree, &["rev-parse", "HEAD"]);
    bench
        .team
        .change(&handed_id, true, |entry| {
            entry.job.state = TeamJobState::Review
        })
        .await;
    assert!(bench.team.integration_reported(&handed_id).await);
    assert_eq!(
        bench.team.job(&handed_id).unwrap().state,
        TeamJobState::Done
    );
    let merged = bench
        .until("everything merged", |found| {
            found.items.len() == 3
                && found
                    .items
                    .iter()
                    .all(|item| item.state == TeamMergeState::Merged)
        })
        .await;
    assert_eq!(
        item(&merged, "t0002").merge_commit.as_deref(),
        Some(tip.as_str())
    );
    assert_eq!(
        bench.git(&["rev-parse", "cm/goal/oabc12~1"]),
        tip,
        "fast-forwarded to the integration task, then the third merged"
    );
    assert_eq!(
        merged.state,
        TeamIntegrationState::Passed,
        "nothing of the goal is open: the final checks ran"
    );
    assert_eq!(
        bench.team.job("t0002").unwrap().note_kind,
        None,
        "merged: its conflict note is gone"
    );
}

#[tokio::test]
async fn integration_tasks_run_out_after_three_rounds() {
    let bench = Bench::new().await;
    for (id, text) in [("t0001", "one\nTWO\nthree\n"), ("t0002", "one\n2\nthree\n")] {
        bench.task(id, id, &[], TeamJobState::Done).await;
        bench.commit_on(&format!("cm/lucky/{id}"), "notes.txt", text);
    }
    bench.accept("t0001").await;
    bench
        .until("merged", |found| {
            !found.items.is_empty() && found.items[0].state == TeamMergeState::Merged
        })
        .await;
    bench.accept("t0002").await;
    let mut stopped = bench
        .until("a conflict", |found| {
            found.state == TeamIntegrationState::Conflict
        })
        .await;
    // Three integration tasks came and went; the fourth conflict fails the item.
    stopped.items[1].rounds = 3;
    stopped.items[1].state = TeamMergeState::Queued;
    stopped.state = TeamIntegrationState::Idle;
    bench.team.keep(&mut stopped, &["t0002"]).await;
    bench.team.wake_integration(&bench.key);
    let failed = bench
        .until("failed", |found| {
            state_of(found, "t0002") == Some(TeamMergeState::Failed)
        })
        .await;
    assert!(
        item(&failed, "t0002")
            .note
            .as_deref()
            .unwrap()
            .contains("3 integration tasks")
    );
    assert_eq!(
        failed.state,
        TeamIntegrationState::Idle,
        "a failed item stops nothing else"
    );
    assert!(
        bench
            .news()
            .await
            .iter()
            .any(|note| note.text.contains("after 3 integration tasks"))
    );
}

#[tokio::test]
async fn a_failed_merge_check_leaves_the_branch_where_it_was() {
    let bench = Bench::new().await;
    bench.checks(vec![check_def("unit", true, false)]).await;
    bench.team.integration.stand_in(vec![result(
        "unit",
        TeamCheckOutcome::Failed,
        "assertion failed\n",
    )]);
    bench.task("t0001", "Codec", &[], TeamJobState::Done).await;
    bench.commit_on("cm/lucky/t0001", "codec.rs", "codec\n");
    bench.accept("t0001").await;
    let stopped = bench
        .until("a failed check", |found| {
            found.state == TeamIntegrationState::Conflict
        })
        .await;
    assert_eq!(item(&stopped, "t0001").state, TeamMergeState::CheckFailed);
    assert_eq!(bench.branch_head(), bench.start, "the branch never moved");
    let check = stopped.last_check.clone().unwrap();
    assert_eq!(check.when, TeamCheckWhen::Merge);
    assert_eq!(check.outcome, TeamCheckOutcome::Failed);
    assert_eq!(check.job.as_deref(), Some("t0001"));
    let worktree = bench.repo.join(".claude/worktrees/cm-goal-oabc12");
    assert_eq!(
        stopped.worktree.as_deref(),
        Some(worktree.to_str().unwrap())
    );
    assert_eq!(
        git(&worktree, &["rev-parse", "HEAD"]),
        check.commit,
        "checked at the merge"
    );

    let note = || bench.team.job("t0001").unwrap().note_kind;
    assert_eq!(note(), Some(cm_proto::TeamNoteKind::MergeConflict));
    assert!(matches!(
        bench.team.board().get("t0001").unwrap().note,
        Some(crate::team::note::Note::MergeConflict { ref check, .. }) if check.as_deref() == Some("unit")
    ));

    // Tried again by the person once the check passes: merged, and the note is gone.
    bench
        .team
        .integration
        .stand_in(vec![result("unit", TeamCheckOutcome::Passed, "ok\n")]);
    bench.team.retry_merge("t0001").await.unwrap();
    let merged = bench
        .until("merged", |found| {
            state_of(found, "t0001") == Some(TeamMergeState::Merged)
        })
        .await;
    assert_eq!(merged.head.as_deref(), Some(bench.branch_head().as_str()));
    assert_eq!(note(), None);
}

/// From the moment a task is accepted until its merge is on the branch, tasks that depend on
/// it and tasks that touch its folders wait: before git answers, and while its merge checks
/// run, however long they take.
#[tokio::test]
async fn dependents_and_shared_folders_wait_until_the_merge_is_on_the_branch() {
    let bench = Bench::new().await;
    bench.checks(vec![check_def("unit", true, false)]).await;
    bench
        .team
        .integration
        .stand_in(vec![result("unit", TeamCheckOutcome::Passed, "ok\n")]);
    let gate = std::sync::Arc::new(tokio::sync::Semaphore::new(0));
    *bench.team.integration.gate.lock().unwrap() = Some(std::sync::Arc::clone(&gate));
    bench.task("t0001", "Codec", &[], TeamJobState::Done).await;
    bench.commit_on("cm/lucky/t0001", "codec.rs", "codec\n");
    bench
        .task("t0002", "Docs", &["t0001"], TeamJobState::Queued)
        .await;
    bench
        .task("t0003", "Codec tests", &[], TeamJobState::Queued)
        .await;
    for id in ["t0001", "t0003"] {
        let mut board = bench.team.board();
        let entry = board.get_mut(id).unwrap();
        if id == "t0003" {
            // Not started: no worktree of its own yet.
            entry.job.worktree.clear();
        }
        if let Some(place) = entry.job.place.as_mut() {
            place.work = Some(cm_proto::TeamWork {
                areas: vec!["src/codec".into()],
                ..cm_proto::TeamWork::default()
            });
        }
    }
    let waits = || {
        let board = bench.team.board();
        let dependent = board.get("t0002").unwrap();
        let depends = crate::team::scheduler::plan::dependencies(&board, dependent);
        let area = crate::team::areas::area_wait(&board, "t0003", &Default::default());
        (depends.is_some(), area.is_some())
    };
    assert_eq!(
        waits(),
        (false, false),
        "not accepted yet: t0001 holds nothing"
    );
    bench
        .team
        .change("t0001", true, |entry| entry.job.state = TeamJobState::Done)
        .await;
    bench.team.enqueue_merge("t0001").await;
    assert_eq!(
        bench
            .team
            .job("t0001")
            .unwrap()
            .place
            .unwrap()
            .flow
            .merge
            .unwrap()
            .state,
        TeamMergeState::Queued,
        "shown at once, before git is asked"
    );
    assert_eq!(waits(), (true, true));
    // The pass is busy with the checks: watched without waiting for it to end.
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
    while bench
        .read()
        .await
        .and_then(|found| state_of(&found, "t0001"))
        != Some(TeamMergeState::Checking)
    {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the merge checks never ran"
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(waits(), (true, true), "the checks still run");
    gate.add_permits(1);
    bench
        .until("merged", |found| {
            state_of(found, "t0001") == Some(TeamMergeState::Merged)
        })
        .await;
    assert_eq!(waits(), (false, false));
}

/// Sent back after it was accepted, a task leaves the queue at once, and the branch says so,
/// even while nothing else moves the queue.
#[tokio::test]
async fn a_task_sent_back_before_its_merge_leaves_the_queue() {
    let bench = Bench::new().await;
    bench.team.recover().await;
    bench.task("t0001", "Codec", &[], TeamJobState::Done).await;
    bench
        .task("t0002", "Docs", &["t0001"], TeamJobState::Done)
        .await;
    let mut integration = bench.team.ensure(&bench.key, "gabc12", None).await.unwrap();
    // The codec could not be merged; the docs wait for it, so the queue rests.
    for (second, id, state) in [
        (1, "t0001", TeamMergeState::Failed),
        (2, "t0002", TeamMergeState::Queued),
    ] {
        integration.items.push(TeamMergeItem {
            job: id.into(),
            state,
            commit: bench.start.clone(),
            queued_at: Timestamp::from_second(second).unwrap(),
            at: Timestamp::from_second(second).unwrap(),
            conflict_files: Vec::new(),
            integration_job: None,
            rounds: 0,
            merge_commit: None,
            note: None,
        });
    }
    bench.team.keep(&mut integration, &["t0001", "t0002"]).await;
    bench.team.change("t0002", true, |_| {}).await;
    let mut events = bench.fixture.events.subscribe();
    bench
        .team
        .change("t0002", true, |entry| {
            entry.job.state = TeamJobState::ChangesRequested;
        })
        .await;
    let left = bench
        .until("t0002 left", |found| state_of(found, "t0002").is_none())
        .await;
    assert_eq!(left.items.len(), 1);
    assert_eq!(
        bench.team.job("t0002").unwrap().place.unwrap().flow.merge,
        None
    );
    let mut told = false;
    while let Ok(event) = events.try_recv() {
        if let cm_proto::Event::TeamsIntegration(integration) = event
            && integration.items.iter().all(|item| item.job != "t0002")
        {
            told = true;
        }
    }
    assert!(told, "the branch without it was announced");
}

/// A check that could not run here is not a failure; checks the daemon stopped as it closed
/// leave the item waiting, with nothing held against it.
#[tokio::test]
async fn checks_that_did_not_run_hold_nothing_against_the_work() {
    let bench = Bench::new().await;
    bench.checks(vec![check_def("mac-only", true, false)]).await;
    bench.team.integration.stand_in(vec![result(
        "mac-only",
        TeamCheckOutcome::DidNotRun,
        "this check runs on a Mac\n",
    )]);
    bench.task("t0001", "Codec", &[], TeamJobState::Done).await;
    bench.commit_on("cm/lucky/t0001", "codec.rs", "codec\n");
    bench.accept("t0001").await;
    let merged = bench
        .until("merged", |found| {
            state_of(found, "t0001") == Some(TeamMergeState::Merged)
        })
        .await;
    assert_eq!(merged.last_check.unwrap().outcome, TeamCheckOutcome::Passed);

    bench.team.integration.stand_in(vec![result(
        "mac-only",
        TeamCheckOutcome::Failed,
        "stopped\n",
    )]);
    bench.team.integration.stop();
    bench.task("t0002", "Docs", &[], TeamJobState::Done).await;
    bench.commit_on("cm/lucky/t0002", "docs.md", "docs\n");
    bench.accept("t0002").await;
    let waiting = bench
        .until("t0002 back in the queue", |found| {
            state_of(found, "t0002") == Some(TeamMergeState::Queued)
                && found.state == TeamIntegrationState::Idle
        })
        .await;
    assert_ne!(
        waiting.last_check.unwrap().job.as_deref(),
        Some("t0002"),
        "no result kept for checks that were stopped"
    );
}

/// A stopped item an older daemon left merging is stopped again as it truly was.
#[tokio::test]
async fn recovery_keeps_a_failed_merge_check_a_failed_check() {
    let bench = Bench::new().await;
    for id in ["t0001", "t0002"] {
        bench.task(id, id, &[], TeamJobState::Done).await;
    }
    let mut integration = bench.team.ensure(&bench.key, "gabc12", None).await.unwrap();
    for (id, files) in [("t0001", vec![]), ("t0002", vec!["notes.txt".to_owned()])] {
        integration.items.push(TeamMergeItem {
            job: id.into(),
            state: TeamMergeState::Merging,
            commit: bench.start.clone(),
            queued_at: Timestamp::UNIX_EPOCH,
            at: Timestamp::UNIX_EPOCH,
            conflict_files: files,
            integration_job: Some("t0009".into()),
            rounds: 1,
            merge_commit: None,
            note: None,
        });
    }
    integration.state = TeamIntegrationState::Merging;
    bench.team.keep(&mut integration, &["t0001", "t0002"]).await;
    bench.team.recover_integrations().await;
    let recovered = bench.read().await.unwrap();
    assert_eq!(
        state_of(&recovered, "t0001"),
        Some(TeamMergeState::CheckFailed)
    );
    assert_eq!(
        state_of(&recovered, "t0002"),
        Some(TeamMergeState::Conflict)
    );
    assert_eq!(recovered.state, TeamIntegrationState::Idle);
}

/// A task just accepted shows a queued merge before it is in the queue: the final checks wait
/// for it, so 監工 never hears the goal is ready without it.
#[tokio::test]
async fn the_final_checks_wait_for_a_task_on_its_way_into_the_queue() {
    let bench = Bench::new().await;
    bench.task("t0001", "Codec", &[], TeamJobState::Done).await;
    bench.commit_on("cm/lucky/t0001", "codec.rs", "codec\n");
    bench
        .task("t0002", "Docs", &[], TeamJobState::Working)
        .await;
    bench.commit_on("cm/lucky/t0002", "docs.md", "docs\n");
    bench.accept("t0001").await;
    let first = bench
        .until("merged", |found| {
            state_of(found, "t0001") == Some(TeamMergeState::Merged)
        })
        .await;
    assert_eq!(first.last_check, None, "the docs are still being written");

    // Accepted: shown as queued at once, queued in the store a moment later.
    bench
        .team
        .change("t0002", true, |entry| entry.job.state = TeamJobState::Done)
        .await;
    bench.team.hold_until_queued("t0002");
    bench.team.wake_integration(&bench.key);
    let waiting = bench.quiet().await;
    assert_eq!(waiting.last_check, None, "no final checks without the docs");
    assert_eq!(waiting.state, TeamIntegrationState::Idle);

    bench.team.enqueue_merge("t0002").await;
    let passed = bench
        .until("passed", |found| {
            found.state == TeamIntegrationState::Passed
        })
        .await;
    assert_eq!(passed.last_check.unwrap().commit, bench.branch_head());
    let ready: Vec<_> = bench
        .news()
        .await
        .into_iter()
        .filter(|note| note.text.starts_with("All "))
        .collect();
    assert_eq!(ready.len(), 1, "told once, with both tasks: {ready:#?}");
    assert!(
        ready[0].text.starts_with("All 2 tasks"),
        "{}",
        ready[0].text
    );
}

#[tokio::test]
async fn the_final_checks_pass_once_everything_is_merged() {
    let bench = Bench::new().await;
    bench.task("t0001", "Codec", &[], TeamJobState::Done).await;
    bench.commit_on("cm/lucky/t0001", "codec.rs", "codec\n");
    bench
        .task("t0002", "Docs", &[], TeamJobState::Working)
        .await;
    bench.accept("t0001").await;
    let waiting = bench
        .until("merged", |found| {
            state_of(found, "t0001") == Some(TeamMergeState::Merged)
        })
        .await;
    assert_eq!(waiting.last_check, None, "a task of the goal is still open");
    bench
        .team
        .change("t0002", true, |entry| {
            entry.job.state = TeamJobState::Cancelled
        })
        .await;
    bench.team.wake_integration(&bench.key);
    let passed = bench
        .until("passed", |found| {
            found.state == TeamIntegrationState::Passed
        })
        .await;
    let check = passed.last_check.unwrap();
    assert_eq!(
        (check.when, check.outcome),
        (TeamCheckWhen::Final, TeamCheckOutcome::Passed)
    );
    assert_eq!(Some(check.commit), passed.head);
    assert!(passed.worktree.is_none(), "no checks: no worktree");
    let news = bench.news().await;
    assert_eq!(news.len(), 1);
    assert!(
        news[0]
            .text
            .starts_with("All 1 task of this goal are merged into cm/goal/oabc12"),
        "{}",
        news[0].text
    );
    assert!(news[0].text.contains("the project has none"));
    // Nothing new: the final checks do not run again.
    bench.team.wake_integration(&bench.key);
    assert_eq!(bench.quiet().await.state, TeamIntegrationState::Passed);
    assert_eq!(bench.news().await.len(), 1);
}

#[tokio::test]
async fn failed_final_checks_hand_out_a_fix_three_times_then_ask_the_user() {
    let bench = Bench::new().await;
    bench.hand_out();
    bench.checks(vec![check_def("e2e", false, true)]).await;
    bench.team.integration.stand_in(vec![result(
        "e2e",
        TeamCheckOutcome::Failed,
        "login broke\n",
    )]);
    bench.task("t0001", "Codec", &[], TeamJobState::Done).await;
    bench.commit_on("cm/lucky/t0001", "codec.rs", "codec\n");
    bench.accept("t0001").await;
    let failed = bench
        .until("failed", |found| {
            found.state == TeamIntegrationState::Failed
        })
        .await;
    assert_eq!(failed.final_rounds, 1);
    assert!(
        failed.worktree.is_some(),
        "the final checks ran in the checks worktree"
    );
    let asks = bench.handed();
    assert_eq!(asks.len(), 1);
    assert_eq!(asks[0].title, "Fix the final check \"e2e\"");
    let fix_job = failed.last_check.as_ref().unwrap().job.clone().unwrap();
    assert_eq!(
        bench.team.job(&fix_job).unwrap().title,
        "Fix the final check \"e2e\"",
        "the final check names the task that fixes it"
    );
    assert_eq!(asks[0].work.kind, Some(WorkKind::Debugging));
    assert_eq!(asks[0].base, failed.head);
    assert!(asks[0].task.contains("login broke"));
    let news = bench.news().await;
    assert!(
        news[0].text.contains("handed out \"Fix the final check"),
        "{}",
        news[0].text
    );

    // The third fix did not help either: no fourth, the user decides.
    let fix = bench
        .team
        .board()
        .entries()
        .find(|entry| entry.job.title.starts_with("Fix the final"))
        .map(|entry| entry.job.id.clone())
        .unwrap();
    bench
        .team
        .change(&fix, true, |entry| {
            entry.job.state = TeamJobState::Cancelled
        })
        .await;
    let mut again = bench.read().await.unwrap();
    again.final_rounds = 3;
    again.state = TeamIntegrationState::Idle;
    again.last_check = None;
    bench.team.keep(&mut again, &[]).await;
    bench.team.integration.stand_in(vec![result(
        "e2e",
        TeamCheckOutcome::Failed,
        "still broken\n",
    )]);
    bench.team.wake_integration(&bench.key);
    let gave_up = bench
        .until("failed again", |found| {
            found.state == TeamIntegrationState::Failed && found.last_check.is_some()
        })
        .await;
    assert_eq!(gave_up.final_rounds, 3);
    assert_eq!(bench.handed().len(), 1, "no fourth task");
    assert!(
        bench
            .news()
            .await
            .iter()
            .any(|note| note.text.contains("3 times in a row"))
    );
}

#[tokio::test]
async fn the_work_branch_comes_in_by_merge_and_a_conflict_is_told_once() {
    let bench = Bench::new().await;
    bench.task("t0001", "Codec", &[], TeamJobState::Done).await;
    bench.commit_on("cm/lucky/t0001", "notes.txt", "one\nTWO\nthree\n");
    bench.accept("t0001").await;
    bench
        .until("merged", |found| {
            state_of(found, "t0001") == Some(TeamMergeState::Merged)
        })
        .await;
    // 監工 committed something else on main: merged in before the next merge.
    let lead = bench.commit_on_main("lead.txt", "lead\n");
    bench.task("t0002", "Docs", &[], TeamJobState::Done).await;
    bench.commit_on("cm/lucky/t0002", "docs.md", "docs\n");
    bench.accept("t0002").await;
    let merged = bench
        .until("merged", |found| {
            state_of(found, "t0002") == Some(TeamMergeState::Merged)
        })
        .await;
    assert_eq!(merged.synced.as_deref(), Some(lead.as_str()));
    assert!(subjects(&bench).contains(&"Merge main into cm/goal/oabc12".to_owned()));

    // Then it changes the same line as the first task: not merged, told once.
    bench.commit_on_main("notes.txt", "one\nlead\nthree\n");
    bench.task("t0003", "More", &[], TeamJobState::Done).await;
    bench.commit_on("cm/lucky/t0003", "more.md", "more\n");
    bench.accept("t0003").await;
    let conflicted = bench
        .until("merged", |found| {
            state_of(found, "t0003") == Some(TeamMergeState::Merged)
        })
        .await;
    assert_eq!(
        conflicted.problem,
        Some(TeamIntegrationProblem::SyncConflict)
    );
    assert_eq!(
        conflicted.note.as_deref(),
        Some("notes.txt"),
        "one file a line"
    );
    bench.task("t0004", "Last", &[], TeamJobState::Queued).await;
    bench.team.start_from("t0004", "HEAD").await;
    let told: Vec<_> = bench
        .news()
        .await
        .into_iter()
        .filter(|note| note.text.contains("work branch main"))
        .collect();
    assert_eq!(told.len(), 1, "{told:#?}");
}

#[tokio::test]
async fn a_branch_moved_behind_the_queues_back_is_merged_again() {
    let bench = Bench::new().await;
    bench.task("t0001", "Codec", &[], TeamJobState::Done).await;
    bench.commit_on("cm/lucky/t0001", "codec.rs", "codec\n");
    bench.team.start_from("t0001", "HEAD").await;
    // Someone moves the integration branch while the merge is being made.
    let repo = bench.repo.clone();
    let start = bench.start.clone();
    *bench.linux.before_merge_moves.lock().unwrap() = Some(Box::new(move || {
        let tree = git(&repo, &["rev-parse", &format!("{start}^{{tree}}")]);
        let other = git(
            &repo,
            &["commit-tree", &tree, "-p", &start, "-m", "Someone else"],
        );
        git(&repo, &["update-ref", "refs/heads/cm/goal/oabc12", &other]);
    }));
    bench.accept("t0001").await;
    let merged = bench
        .until("merged", |found| {
            found
                .items
                .first()
                .is_some_and(|item| item.state == TeamMergeState::Merged)
        })
        .await;
    assert_eq!(
        subjects(&bench),
        ["Merge \"Codec\"", "Someone else", "Start"],
        "merged again on the branch as it was"
    );
    assert_eq!(merged.head.as_deref(), Some(bench.branch_head().as_str()));
}

#[tokio::test]
async fn a_restart_takes_up_what_was_merging() {
    let bench = Bench::new().await;
    for (id, file) in [("t0001", "a.rs"), ("t0002", "b.rs")] {
        bench.task(id, id, &[], TeamJobState::Done).await;
        bench.commit_on(&format!("cm/lucky/{id}"), file, "x\n");
    }
    let mut integration = bench.team.ensure(&bench.key, "gabc12", None).await.unwrap();
    // The last daemon merged t0001 (the branch moved) but stopped before it kept that, and
    // was about to merge t0002.
    let first = bench.git(&["rev-parse", "cm/lucky/t0001"]);
    bench.git(&["update-ref", "refs/heads/cm/goal/oabc12", &first]);
    for (second, id, state) in [
        (1, "t0001", TeamMergeState::Checking),
        (2, "t0002", TeamMergeState::Queued),
    ] {
        integration.items.push(TeamMergeItem {
            job: id.into(),
            state,
            commit: bench.git(&["rev-parse", &format!("cm/lucky/{id}")]),
            queued_at: Timestamp::from_second(second).unwrap(),
            at: Timestamp::from_second(second).unwrap(),
            conflict_files: Vec::new(),
            integration_job: None,
            rounds: 0,
            merge_commit: None,
            note: None,
        });
    }
    integration.state = TeamIntegrationState::Checking;
    bench.team.keep(&mut integration, &["t0001", "t0002"]).await;

    let restarted = crate::team::Team::new(
        bench.fixture.store.clone(),
        bench.fixture.events.clone(),
        bench.fixture.instances.clone(),
        std::sync::Arc::clone(&bench.linux) as std::sync::Arc<dyn crate::team::Linux>,
        crate::team::testing::computer(&bench.fixture.root),
        Box::new(|| cm_model::Language::En),
    );
    restarted.recover().await;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
    let done = loop {
        let found = restarted
            .read_integration(&bench.key)
            .await
            .unwrap()
            .unwrap();
        if found
            .items
            .iter()
            .all(|item| item.state == TeamMergeState::Merged)
            && restarted.integration.passes().is_empty()
        {
            break found;
        }
        assert!(tokio::time::Instant::now() < deadline, "{found:#?}");
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    };
    assert_eq!(
        done.state,
        TeamIntegrationState::Passed,
        "merged, then its final checks (none) passed"
    );
    assert_eq!(
        item(&done, "t0001").merge_commit.as_deref(),
        Some(first.as_str()),
        "already on the branch: merged as it is"
    );
    assert_eq!(
        restarted
            .job("t0002")
            .unwrap()
            .place
            .unwrap()
            .flow
            .merge
            .unwrap()
            .state,
        TeamMergeState::Merged
    );
}
