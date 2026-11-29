//! The member a task leaves: tried again once nobody else can take the task, so a task never
//! waits forever for a role's only member; kept out while anyone else fits when a person
//! moved the task off it.

use super::*;

/// A task `work` worked on and that left it for `cause`, as `finish.rs` leaves it.
fn left_for(bench: &mut Bench, id: &str, cause: Option<TeamHandoverCause>) {
    let work = bench.work;
    bench.worked(id, "coding", work, "Work");
    let entry = bench.board.get_mut(id).unwrap();
    entry.avoid = Some(WorkerKey::Account(work));
    entry.avoid_cause = cause;
}

#[test]
fn a_task_left_by_the_roles_only_member_goes_back_to_it_once_it_can() {
    for cause in [
        TeamHandoverCause::SignInEnded,
        TeamHandoverCause::WeeklyLimit,
        TeamHandoverCause::FiveHourLimit,
        TeamHandoverCause::MemberRemoved,
    ] {
        let mut bench = bench();
        let work = bench.work;
        bench.set_members("coding", &[(work, "Work", 1)]);
        left_for(&mut bench, "t0solo", Some(cause));
        // While Work still cannot, the task says it waits for Work and why.
        bench
            .world
            .accounts
            .get_mut(&work)
            .unwrap()
            .is_sign_in_ended = true;
        assert!(bench.plan().starts.is_empty(), "{cause:?}");
        let waiting = bench.waiting("t0solo");
        assert_eq!(waiting.reason, TeamWaitReason::WorkerResting, "{cause:?}");
        assert_eq!(waiting.rest, Some(TeamRestReason::SignInEnded), "{cause:?}");
        assert_eq!(waiting.worker.unwrap().name, "Work", "{cause:?}");

        bench
            .world
            .accounts
            .get_mut(&work)
            .unwrap()
            .is_sign_in_ended = false;
        let plan = bench.plan();
        assert_eq!(
            started(&plan),
            [("t0solo", &WorkerKey::Account(work))],
            "{cause:?}"
        );
        let planned = &plan.starts[0];
        assert!(planned.handover.is_none(), "{cause:?}: it stays with Work");
        assert!(!planned.is_fresh, "{cause:?}: in its own conversation");
    }
}

#[test]
fn a_task_left_for_a_limit_waits_for_the_member_saying_until_when() {
    let mut bench = bench();
    let work = bench.work;
    bench.set_members("coding", &[(work, "Work", 1)]);
    left_for(&mut bench, "t0wk", Some(TeamHandoverCause::WeeklyLimit));
    bench.world.quota.insert(
        work,
        standing(Some((TeamQuotaWindow::Weekly, WEEK)), None, 100),
    );
    assert!(bench.plan().starts.is_empty());
    let waiting = bench.waiting("t0wk");
    assert_eq!(waiting.reason, TeamWaitReason::WorkerResting);
    assert_eq!(waiting.until, Some(Timestamp::from_second(WEEK).unwrap()));
    assert_eq!(waiting.window, Some(TeamQuotaWindow::Weekly));
    assert_eq!(waiting.worker.unwrap().name, "Work");
}

#[test]
fn the_member_a_task_left_comes_last_after_everyone_else() {
    let mut bench = bench();
    let (work, home) = (bench.work, bench.home);
    bench.set_members("coding", &[(work, "Work", 1), (home, "Home", 1)]);
    left_for(&mut bench, "t0back", Some(TeamHandoverCause::SignInEnded));
    // Home has room: it takes the task over.
    let plan = bench.plan();
    assert_eq!(started(&plan), [("t0back", &WorkerKey::Account(home))]);

    // Home is full: Work, signed in again, goes on with it rather than it waiting.
    let mut bench = super::super::tests::bench();
    let (work, home) = (bench.work, bench.home);
    bench.set_members("coding", &[(work, "Work", 1), (home, "Home", 1)]);
    left_for(&mut bench, "t0back", Some(TeamHandoverCause::SignInEnded));
    bench.running("t0home", "coding", home);
    let plan = bench.plan();
    assert_eq!(started(&plan), [("t0back", &WorkerKey::Account(work))]);
    assert!(plan.starts[0].handover.is_none());

    // Home rests until later: the same.
    let mut bench = super::super::tests::bench();
    let (work, home) = (bench.work, bench.home);
    bench.set_members("coding", &[(work, "Work", 1), (home, "Home", 1)]);
    left_for(&mut bench, "t0back", Some(TeamHandoverCause::SignInEnded));
    bench.world.quota.insert(
        home,
        standing(Some((TeamQuotaWindow::FiveHour, 3600)), None, 100),
    );
    assert_eq!(
        started(&bench.plan()),
        [("t0back", &WorkerKey::Account(work))]
    );
}

#[test]
fn a_task_a_person_moved_off_a_member_goes_back_only_when_nobody_else_fits() {
    let mut bench = bench();
    let (work, home) = (bench.work, bench.home);
    bench.set_members("coding", &[(work, "Work", 1), (home, "Home", 1)]);
    left_for(&mut bench, "t0moved", None);
    // Home is busy: the task waits for it, not for Work it was moved off.
    bench.running("t0home", "coding", home);
    assert!(bench.plan().starts.is_empty());
    assert_eq!(bench.waiting("t0moved").reason, TeamWaitReason::WorkersBusy);

    // Home leaves the role: Work is the only one left, and takes it again.
    bench.set_members("coding", &[(work, "Work", 1)]);
    assert_eq!(
        started(&bench.plan()),
        [("t0moved", &WorkerKey::Account(work))]
    );
}

#[test]
fn members_that_failed_on_a_task_stay_out_even_last() {
    let mut bench = bench();
    let (work, home) = (bench.work, bench.home);
    bench.set_members("coding", &[(work, "Work", 1), (home, "Home", 1)]);
    left_for(&mut bench, "t0f", Some(TeamHandoverCause::Failures));
    let entry = bench.board.get_mut("t0f").unwrap();
    entry.failed_members = [WorkerKey::Account(work)].into();
    bench.running("t0home", "coding", home);
    assert!(bench.plan().starts.is_empty(), "Work failed on it");
    assert_eq!(bench.waiting("t0f").reason, TeamWaitReason::WorkersBusy);
}
