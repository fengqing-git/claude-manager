use cm_model::InstanceId;
use cm_proto::TeamJobState;

use super::super::tests::{AUTOMATIC, FIXED, entry};
use super::*;

fn task(board: &mut Board, id: &str, leader: InstanceId, helper: InstanceId, state: TeamJobState) {
    board.insert(entry(id, leader, helper, state));
}

fn with_helper(helper: Limit, helper_sub_sessions: usize) -> Room {
    Room {
        helper,
        helper_sub_sessions,
        ..AUTOMATIC
    }
}

#[test]
fn a_helper_on_automatic_follows_the_main_account() {
    let (leader, helper, other) = (
        InstanceId::generate(),
        InstanceId::generate(),
        InstanceId::generate(),
    );
    let mut board = Board::default();
    for id in ["t0001", "t0002", "t0003"] {
        task(&mut board, id, other, helper, TeamJobState::Working);
    }
    assert!(
        board
            .may_run(leader, Worker::Account(helper), &AUTOMATIC)
            .is_ok(),
        "no limit of its own: three for another account, and one more"
    );
    // Sub-sessions count for nothing while the limits are automatic.
    let busy = Room {
        leader_sub_sessions: 50,
        ..with_helper(Limit::Open, 50)
    };
    for id in ["t0004", "t0005", "t0006", "t0007"] {
        task(&mut board, id, leader, helper, TeamJobState::Working);
    }
    assert_eq!(
        board.may_run(leader, Worker::Account(helper), &busy),
        Err("this account already has 4 tasks running; wait for one to finish or pause one".into()),
        "the main account's automatic limit decides, worded as before"
    );
    let set = Room {
        caps: Caps {
            active: Limit::Total(6),
            ..FIXED
        },
        ..AUTOMATIC
    };
    assert!(
        board.may_run(leader, Worker::Account(helper), &set).is_ok(),
        "the main account's number decides"
    );
}

#[test]
fn a_number_set_for_a_helper_counts_its_own_work_too() {
    let (leader, helper, third) = (
        InstanceId::generate(),
        InstanceId::generate(),
        InstanceId::generate(),
    );
    let mut board = Board::default();
    task(&mut board, "t0001", leader, helper, TeamJobState::Working);
    // The helper hands out a task of its own, and has one paused.
    task(&mut board, "t0002", helper, third, TeamJobState::Working);
    task(&mut board, "t0003", helper, third, TeamJobState::Paused);
    assert_eq!(
        board.load(helper, 1),
        3,
        "a sub-session and two running tasks"
    );
    let refused = board
        .may_run(
            leader,
            Worker::Account(helper),
            &with_helper(Limit::Total(3), 1),
        )
        .unwrap_err();
    assert_eq!(
        refused,
        "that account runs at most 3 tasks at once, as the user set it, counting its own \
         sub-sessions and tasks, and 3 are running; wait for one to finish or ask another account"
    );
    assert!(
        board
            .may_run(
                leader,
                Worker::Account(helper),
                &with_helper(Limit::Total(4), 1)
            )
            .is_ok()
    );
    assert!(
        board
            .may_run(
                leader,
                Worker::Account(helper),
                &with_helper(Limit::Total(3), 0)
            )
            .is_ok(),
        "once its sub-session closes"
    );
    let one = board
        .may_run(
            leader,
            Worker::Account(third),
            &with_helper(Limit::Total(1), 0),
        )
        .unwrap_err();
    assert!(one.contains("at most 1 task at once"), "{one}");
    assert!(
        board
            .may_run(
                leader,
                Worker::Account(third),
                &with_helper(Limit::Total(5), 0)
            )
            .is_ok(),
        "more than the 2 it takes when automatic"
    );
}

#[test]
fn a_number_set_for_the_main_account_counts_everything_it_runs() {
    let (leader, helper, other) = (
        InstanceId::generate(),
        InstanceId::generate(),
        InstanceId::generate(),
    );
    let set = |limit: usize, sub_sessions: usize| Room {
        caps: Caps {
            active: Limit::Total(limit),
            ..FIXED
        },
        leader_sub_sessions: sub_sessions,
        ..AUTOMATIC
    };
    let mut board = Board::default();
    task(&mut board, "t0001", leader, helper, TeamJobState::Working);
    let refused = board
        .may_run(leader, Worker::Account(other), &set(2, 1))
        .unwrap_err();
    assert_eq!(
        refused,
        "this account runs at most 2 tasks at once, as the user set it, counting its \
         sub-sessions and the tasks it hands over or works on, and 2 are running; wait for one \
         to finish or pause one"
    );
    assert!(
        board
            .may_run(leader, Worker::Account(other), &set(3, 1))
            .is_ok()
    );
    // A task it works on for another account counts as well.
    task(&mut board, "t0002", other, leader, TeamJobState::Working);
    assert!(
        board
            .may_run(leader, Worker::Account(other), &set(3, 1))
            .is_err()
    );
    board.get_mut("t0001").unwrap().job.state = TeamJobState::Paused;
    assert!(
        board
            .may_run(leader, Worker::Account(other), &set(3, 1))
            .is_ok(),
        "paused tasks do not count"
    );
    assert!(
        board
            .may_run(leader, Worker::Account(other), &set(20, 0))
            .is_ok(),
        "beyond the old 4 when helpers can take it"
    );
}

#[test]
fn a_lower_number_stops_new_work_and_leaves_running_work_alone() {
    let (leader, helper) = (InstanceId::generate(), InstanceId::generate());
    let mut board = Board::default();
    for id in ["t0001", "t0002", "t0003"] {
        task(&mut board, id, leader, helper, TeamJobState::Working);
    }
    let lowered = Room {
        caps: Caps {
            active: Limit::Total(1),
            ..FIXED
        },
        ..AUTOMATIC
    };
    let refused = board
        .may_run(leader, Worker::Account(InstanceId::generate()), &lowered)
        .unwrap_err();
    assert!(refused.contains("at most 1 task at once"), "{refused}");
    assert!(refused.contains("and 3 are running"), "{refused}");
    assert!(
        board
            .entries()
            .all(|entry| entry.job.state == TeamJobState::Working),
        "nothing running is stopped"
    );
}
