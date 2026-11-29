//! A pass counts what runs where once and keeps the counts as it plans, so it stays linear in
//! the number of waiting tasks; the counts agree with the board's own.

use super::super::super::tally::Tally;
use super::*;

#[test]
fn the_pass_counts_agree_with_the_board() {
    let mut bench = with_limit(4);
    let (work, home, lab) = (bench.work, bench.home, bench.lab);
    bench.set_members("coding", &[(work, "Work", 3), (home, "Home", 1)]);
    bench.running("t0run1", "coding", work);
    bench.running("t0run2", "coding", home);
    let mut starting = entry("t0start", bench.lead, work, TeamJobState::Starting);
    starting.job.place = Some(place("operations"));
    bench.board.insert(starting);
    // An old task Work does for Lab, and one Lab hands out and does itself.
    for (id, helper) in [("t0old1", work), ("t0old2", lab)] {
        let mut old = entry(id, lab, helper, TeamJobState::Working);
        old.job.place = Some(TeamJobPlace {
            is_legacy: true,
            role: None,
            ..place("coding")
        });
        bench.board.insert(old);
    }
    let tally = Tally::of(&bench.board);
    for (role, member) in [
        ("coding", member(&WorkerKey::Account(work), "Work", 3)),
        ("coding", member(&WorkerKey::Account(home), "Home", 1)),
        ("operations", member(&WorkerKey::Account(work), "Work", 1)),
        ("coding", member(&WorkerKey::Account(lab), "Lab", 5)),
    ] {
        let room = room_of(&bench.world, &member.key);
        assert_eq!(
            tally.assignment(TEAM, role, &member.key),
            bench.board.assignment_running(TEAM, role, &member.key),
            "{role} {}",
            member.name
        );
        assert_eq!(
            tally.may_run_role(TEAM, role, &member, &room, None),
            bench.board.may_run_role(TEAM, role, &member, &room),
            "{role} {}",
            member.name
        );
    }
    for account in [work, home, lab] {
        assert_eq!(
            tally.starting(account),
            super::super::super::health::starting(&bench.board, account)
        );
    }
    // As if Work's coding task paused: one more coding task fits it.
    let freed = bench.board.get("t0run1");
    let work_coding = member(&WorkerKey::Account(work), "Work", 1);
    let room = room_of(&bench.world, &work_coding.key);
    assert!(
        tally
            .may_run_role(TEAM, "coding", &work_coding, &room, None)
            .is_err()
    );
    assert!(
        tally
            .may_run_role(TEAM, "coding", &work_coding, &room, freed)
            .is_ok()
    );
}

/// Measured at 6,000 waiting tasks: a quarter of a second before, when every task counted
/// the board again. The bound is far above a linear pass, and far below the old one.
#[test]
fn a_pass_over_many_waiting_tasks_stays_quick() {
    let mut bench = bench();
    let (work, home, lab) = (bench.work, bench.home, bench.lab);
    bench.set_members(
        "coding",
        &[(work, "Work", 1), (home, "Home", 1), (lab, "Lab", 1)],
    );
    for (id, worker) in [("t0w", work), ("t0h", home), ("t0l", lab)] {
        bench.running(id, "coding", worker);
    }
    for index in 0..30_000 {
        bench.queued(&format!("t{index:05}"), "coding", index);
    }
    let started = std::time::Instant::now();
    let plan = bench.plan();
    let took = started.elapsed();
    assert!(plan.starts.is_empty());
    assert_eq!(bench.waiting("t29999").reason, TeamWaitReason::WorkersBusy);
    assert!(took < std::time::Duration::from_secs(3), "{took:?}");
}
