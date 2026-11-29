//! Area locks on a board of tasks put straight on it.
#![cfg(unix)]

use std::collections::HashSet;

use cm_model::InstanceId;
use cm_proto::{
    TeamIntegrateCause, TeamIntegrates, TeamJobState, TeamMergeItem, TeamMergeState,
    TeamReviewTarget, TeamWaitReason, TeamWork,
};
use jiff::Timestamp;

use super::*;
use crate::team::board::tests::entry;
use crate::team::roles::pack::tests::place;

fn areas(list: &[&str]) -> Vec<String> {
    list.iter().map(|area| (*area).to_owned()).collect()
}

#[test]
fn areas_overlap_by_whole_segments_in_any_case() {
    assert!(overlaps(&areas(&["src/a"]), &areas(&["src/a/b"])));
    assert!(overlaps(&areas(&["src/a/b"]), &areas(&["src/a"])));
    assert!(overlaps(&areas(&["src/a"]), &areas(&["src/a"])));
    assert!(!overlaps(&areas(&["src/a"]), &areas(&["src/ab"])));
    assert!(!overlaps(&areas(&["src/ab"]), &areas(&["src/a"])));
    assert!(overlaps(&areas(&["Src/Codec"]), &areas(&["src/codec/mp4"])));
    assert!(overlaps(
        &areas(&["docs", "ui"]),
        &areas(&["web", "UI/theme"])
    ));
    assert!(!overlaps(&areas(&["docs"]), &areas(&[])));
}

struct Bench {
    board: Board,
    leader: InstanceId,
    helper: InstanceId,
}

fn bench() -> Bench {
    Bench {
        board: Board::default(),
        leader: InstanceId::generate(),
        helper: InstanceId::generate(),
    }
}

impl Bench {
    /// A team task of the repository with `areas`, in `state`; one that never started has no
    /// worktree.
    fn task(&mut self, id: &str, state: TeamJobState, list: &[&str], started: i64) {
        let mut task = entry(id, self.leader, self.helper, state);
        task.job.folder = "/repo".into();
        let mut place = place(Some("coding"));
        place.work = Some(TeamWork {
            areas: areas(list),
            ..TeamWork::default()
        });
        task.job.place = Some(place);
        task.job.run_started_at = Some(Timestamp::from_second(started).unwrap());
        if state == TeamJobState::Queued && started == 0 {
            task.job.worktree = String::new();
            task.job.run_started_at = None;
        }
        self.board.insert(task);
    }

    fn change(&mut self, id: &str, change: impl FnOnce(&mut Entry)) {
        change(self.board.get_mut(id).unwrap());
    }

    fn wait(&self, id: &str) -> Option<Vec<String>> {
        self.wait_with(id, &HashSet::new())
    }

    fn wait_with(&self, id: &str, starting: &HashSet<String>) -> Option<Vec<String>> {
        area_wait(&self.board, id, starting).map(|waiting| {
            assert_eq!(waiting.reason, TeamWaitReason::AreaLocked);
            waiting.jobs
        })
    }
}

#[test]
fn every_state_of_a_started_task_holds_its_areas() {
    for state in [
        TeamJobState::Starting,
        TeamJobState::Working,
        TeamJobState::Pausing,
        TeamJobState::Paused,
        TeamJobState::WaitingAnswer,
        TeamJobState::Review,
        TeamJobState::ChangesRequested,
        TeamJobState::Queued,
    ] {
        let mut bench = bench();
        bench.task("t0001", state, &["src/codec"], 10);
        bench.task("t0002", TeamJobState::Queued, &["src/codec/mp4"], 0);
        assert_eq!(
            bench.wait("t0002"),
            Some(vec!["t0001".to_owned()]),
            "{state:?}"
        );
    }
    for state in [
        TeamJobState::Failed,
        TeamJobState::Cancelled,
        TeamJobState::Done,
    ] {
        let mut bench = bench();
        bench.task("t0001", state, &["src/codec"], 10);
        bench.task("t0002", TeamJobState::Queued, &["src/codec"], 0);
        assert_eq!(bench.wait("t0002"), None, "{state:?}");
    }
}

#[test]
fn an_accepted_task_holds_until_it_is_merged() {
    let mut bench = bench();
    bench.task("t0001", TeamJobState::Done, &["src"], 10);
    bench.task("t0002", TeamJobState::Queued, &["src/ui"], 0);
    let item = |state| TeamMergeItem {
        job: "t0001".into(),
        state,
        commit: "a".repeat(40),
        queued_at: Timestamp::UNIX_EPOCH,
        at: Timestamp::UNIX_EPOCH,
        conflict_files: Vec::new(),
        integration_job: None,
        rounds: 0,
        merge_commit: None,
        note: None,
    };
    for state in [
        TeamMergeState::Queued,
        TeamMergeState::Merging,
        TeamMergeState::Checking,
        TeamMergeState::Conflict,
        TeamMergeState::CheckFailed,
        TeamMergeState::Failed,
    ] {
        bench.change("t0001", |entry| {
            entry.job.place.as_mut().unwrap().flow.merge = Some(item(state));
        });
        assert_eq!(
            bench.wait("t0002"),
            Some(vec!["t0001".to_owned()]),
            "{state:?}"
        );
    }
    bench.change("t0001", |entry| {
        entry.job.place.as_mut().unwrap().flow.merge = Some(item(TeamMergeState::Merged));
    });
    assert_eq!(bench.wait("t0002"), None, "merged: B starts");
}

#[test]
fn a_task_back_in_the_queue_with_its_worktree_holds_and_never_waits() {
    let mut bench = bench();
    bench.task("t0001", TeamJobState::Queued, &["src"], 10);
    bench.task("t0002", TeamJobState::Working, &["src"], 20);
    assert_eq!(
        bench.wait("t0001"),
        None,
        "it has its worktree: it never waits"
    );
    bench.change("t0001", |entry| entry.job.cleaned = true);
    assert_eq!(
        bench.wait("t0001"),
        Some(vec!["t0002".to_owned()]),
        "its worktree is gone: it starts again like a new one"
    );
}

#[test]
fn no_conflict_with_on_either_side_lets_both_run() {
    for side in ["t0001", "t0002"] {
        let mut bench = bench();
        bench.task("t0001", TeamJobState::Working, &["src"], 10);
        bench.task("t0002", TeamJobState::Queued, &["src"], 0);
        let other = if side == "t0001" { "t0002" } else { "t0001" };
        bench.change(side, |entry| {
            let work = entry.job.place.as_mut().unwrap().work.as_mut().unwrap();
            work.no_conflict_with = vec![other.to_owned()];
        });
        assert_eq!(bench.wait("t0002"), None, "{side} names the other");
    }
}

#[test]
fn integration_review_and_arealess_tasks_neither_hold_nor_wait() {
    let mut bench = bench();
    bench.task("t0001", TeamJobState::Working, &["src"], 10);
    bench.task("t0002", TeamJobState::Queued, &["src"], 0);
    bench.task("t0003", TeamJobState::Queued, &[], 0);
    assert_eq!(bench.wait("t0003"), None, "no areas");
    bench.change("t0002", |entry| {
        entry.job.place.as_mut().unwrap().flow.reviews = Some(TeamReviewTarget {
            job: "t0001".into(),
            round: 1,
        });
    });
    assert_eq!(bench.wait("t0002"), None, "a review task");
    bench.change("t0002", |entry| {
        let flow = &mut entry.job.place.as_mut().unwrap().flow;
        flow.reviews = None;
        flow.integrates = Some(TeamIntegrates {
            job: "t0001".into(),
            commit: "a".repeat(40),
            cause: TeamIntegrateCause::Conflict,
            round: 1,
        });
    });
    assert_eq!(bench.wait("t0002"), None, "an integration task");
    bench.task("t0004", TeamJobState::Queued, &["src"], 0);
    bench.change("t0001", |entry| {
        entry.job.place.as_mut().unwrap().flow.integrates = Some(TeamIntegrates {
            job: "t0009".into(),
            commit: "a".repeat(40),
            cause: TeamIntegrateCause::Conflict,
            round: 1,
        });
    });
    assert_eq!(
        bench.wait("t0004"),
        None,
        "an integration task holds nothing"
    );
}

#[test]
fn other_repositories_and_goals() {
    let mut bench = bench();
    bench.task("t0001", TeamJobState::Working, &["src"], 10);
    bench.task("t0002", TeamJobState::Queued, &["src"], 0);
    bench.change("t0001", |entry| {
        entry.job.place.as_mut().unwrap().goal = Some("oaaaaa".into());
    });
    bench.change("t0002", |entry| {
        entry.job.place.as_mut().unwrap().goal = Some("obbbbb".into());
    });
    assert_eq!(
        bench.wait("t0002"),
        Some(vec!["t0001".to_owned()]),
        "another goal of the same repository still locks"
    );
    bench.change("t0001", |entry| entry.job.folder = "/elsewhere".into());
    assert_eq!(bench.wait("t0002"), None, "another repository");
}

#[test]
fn holders_are_named_earliest_first_and_a_start_in_the_same_pass_holds() {
    let mut bench = bench();
    for (index, id) in ["t0003", "t0001", "t0002"].iter().enumerate() {
        let started = [30, 10, 20][index];
        bench.task(id, TeamJobState::Working, &["src"], started);
    }
    bench.task("t0009", TeamJobState::Queued, &["src/a"], 0);
    assert_eq!(
        bench.wait("t0009"),
        Some(vec!["t0001".into(), "t0002".into(), "t0003".into()])
    );
    let mut bench = self::bench();
    bench.task("t0001", TeamJobState::Queued, &["src"], 0);
    bench.task("t0002", TeamJobState::Queued, &["src"], 0);
    let starting = HashSet::from(["t0001".to_owned()]);
    assert_eq!(
        bench.wait_with("t0002", &starting),
        Some(vec!["t0001".to_owned()])
    );
    assert_eq!(bench.wait("t0002"), None);
}

#[test]
fn a_wait_names_at_most_eight_holders() {
    let mut bench = bench();
    for at in 0..12 {
        bench.task(
            &format!("t{at:04}"),
            TeamJobState::Working,
            &["src"],
            i64::from(at) + 1,
        );
    }
    bench.task("t9999", TeamJobState::Queued, &["src"], 0);
    let holders = bench.wait("t9999").unwrap();
    assert_eq!(holders.len(), MAX_HOLDERS);
    assert_eq!(holders[0], "t0000");
}
