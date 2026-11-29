//! An urgent task of a role pauses a running one only where that lets it start: a task of a
//! member that could take the urgent one, which would then have room for it.

use tokio::sync::watch;

use super::super::super::super::board::Wish;
use super::*;

/// A running task of `role` on `worker`, started `started` seconds after the epoch, owned by
/// a run that can be asked to pause.
fn working(bench: &mut Bench, id: &str, role: &str, worker: InstanceId, started: i64) {
    let mut entry = entry(id, bench.lead, worker, TeamJobState::Working);
    entry.job.place = Some(place(role));
    entry.job.priority = TeamPriority::Normal;
    entry.job.run_started_at = Some(Timestamp::from_second(started).unwrap());
    entry.wish = Some(watch::channel(Wish::Run).0);
    bench.board.insert(entry);
}

fn urgent(bench: &mut Bench, id: &str) {
    bench.queued(id, "coding", 1);
    bench.board.get_mut(id).unwrap().job.priority = TeamPriority::Urgent;
}

#[test]
fn an_urgent_task_pauses_a_task_of_a_member_that_could_then_take_it() {
    let mut bench = bench();
    let (work, home) = (bench.work, bench.home);
    bench.set_members("coding", &[(work, "Work", 1), (home, "Home", 1)]);
    working(&mut bench, "t0work", "coding", work, 100);
    working(&mut bench, "t0home", "coding", home, 200);
    urgent(&mut bench, "t0urg");
    let plan = bench.plan();
    // The one that started last, on either member.
    assert_eq!(plan.yields, [("t0home".to_owned(), "t0urg".to_owned())]);
    let waiting = bench.waiting("t0urg");
    assert_eq!(waiting.reason, TeamWaitReason::WorkersBusy);
    assert_eq!(waiting.jobs, ["t0home"]);
    // Asked once: the next pass asks no one else.
    assert!(bench.plan().yields.is_empty());
}

#[test]
fn an_urgent_task_never_pauses_a_member_that_could_not_take_it() {
    // Home is close to its 5-hour limit, so it takes no new work: pausing its task frees
    // nothing the urgent task can use.
    let mut bench = bench();
    let (work, home) = (bench.work, bench.home);
    bench.set_members("coding", &[(work, "Work", 1), (home, "Home", 1)]);
    working(&mut bench, "t0work", "coding", work, 100);
    working(&mut bench, "t0home", "coding", home, 200);
    bench.world.quota.insert(
        home,
        standing(None, Some((TeamQuotaWindow::FiveHour, 3600)), 92),
    );
    urgent(&mut bench, "t0urg");
    assert_eq!(
        bench.plan().yields,
        [("t0work".to_owned(), "t0urg".to_owned())]
    );

    // The urgent task may only go to Work.
    let mut bench = super::super::tests::bench();
    let (work, home) = (bench.work, bench.home);
    bench.set_members("coding", &[(work, "Work", 1), (home, "Home", 1)]);
    working(&mut bench, "t0work", "coding", work, 100);
    working(&mut bench, "t0home", "coding", home, 200);
    urgent(&mut bench, "t0urg");
    bench
        .board
        .get_mut("t0urg")
        .unwrap()
        .job
        .eligibility
        .accounts = vec![work];
    assert_eq!(
        bench.plan().yields,
        [("t0work".to_owned(), "t0urg".to_owned())]
    );
}

/// Work runs an urgent task; Home, close to its 5-hour limit, a normal one. Pausing Home's
/// task never helps a second urgent task only Work could take: it must not pause and start
/// it over and over.
#[test]
fn an_urgent_task_does_not_pause_and_restart_an_unrelated_task_in_a_loop() {
    let mut bench = bench();
    let (work, home) = (bench.work, bench.home);
    bench.set_members("coding", &[(work, "Work", 1), (home, "Home", 1)]);
    working(&mut bench, "t0wu", "coding", work, 100);
    bench.board.get_mut("t0wu").unwrap().job.priority = TeamPriority::Urgent;
    working(&mut bench, "t0home", "coding", home, 200);
    bench.world.quota.insert(
        home,
        standing(None, Some((TeamQuotaWindow::FiveHour, 3600)), 92),
    );
    urgent(&mut bench, "t0urg");
    for round in 0..6 {
        let plan = bench.plan();
        assert!(plan.yields.is_empty(), "round {round}: {:?}", plan.yields);
        assert!(plan.starts.is_empty(), "round {round}");
    }
    assert_eq!(bench.waiting("t0urg").reason, TeamWaitReason::WorkersBusy);
}

#[test]
fn an_urgent_task_pauses_nothing_while_its_team_may_start_no_more_this_minute() {
    let mut bench = bench();
    let work = bench.work;
    bench.set_members("coding", &[(work, "Work", 1)]);
    working(&mut bench, "t0work", "coding", work, 100);
    urgent(&mut bench, "t0urg");
    bench.world.teams.get_mut(TEAM).unwrap().starts_left = 0;
    assert!(bench.plan().yields.is_empty());
}

#[test]
fn an_urgent_task_pauses_another_role_s_task_when_that_frees_the_member_s_own_limit() {
    // Work's own limit of 1 counts its operations task: pausing it lets the urgent coding
    // task start, though coding has room of its own.
    let mut bench = bench();
    let work = bench.work;
    bench.world.accounts.get_mut(&work).unwrap().limit = Limit::Total(1);
    bench.set_members("coding", &[(work, "Work", 2)]);
    bench.set_members("operations", &[(work, "Work", 1)]);
    working(&mut bench, "t0ops", "operations", work, 100);
    urgent(&mut bench, "t0urg");
    assert_eq!(
        bench.plan().yields,
        [("t0ops".to_owned(), "t0urg".to_owned())]
    );
}
