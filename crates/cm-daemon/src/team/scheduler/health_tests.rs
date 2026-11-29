//! Accounts held without an end (`health`): signed out, or out of room for MCP connections.
//! Their tasks wait, saying why, handed to them by name or not, and start once that ends.

use cm_proto::{TeamJobState, TeamPriority, TeamRestReason, TeamWaitReason, TeamWaiting};
use jiff::Timestamp;

use super::super::super::board::Entry;
use super::super::super::board::tests::entry;
use super::super::super::limits::Limit;
use super::super::health::SESSION_ROOM;
use super::super::rest::Rest;
use super::tests::{Bench, bench, queued, started};
use super::*;
use crate::mcp::limits::MAX_CONNECTIONS;

const REPO: &str = "/Users/me/repo";

/// A task handed to Lucky by name just now, as `delegate` makes it.
fn handed(bench: &mut Bench, id: &str) {
    let mut handed = Entry::new_waiting(id.into(), bench.leader, Timestamp::UNIX_EPOCH);
    handed.job.folder = REPO.into();
    handed.job.helper = Some(bench.lucky);
    handed.job.helper_name = "Lucky".into();
    handed.is_handed_now = true;
    bench.board.insert(handed);
}

fn waiting(bench: &Bench, id: &str) -> Option<TeamWaiting> {
    bench
        .board
        .get(id)
        .and_then(|entry| entry.job.waiting.clone())
}

fn held(reason: TeamRestReason) -> Option<TeamWaiting> {
    Some(TeamWaiting {
        reason: TeamWaitReason::WorkerResting,
        jobs: Vec::new(),
        until: None,
        rest: Some(reason),
        window: None,
        worker: None,
    })
}

fn lucky(bench: &mut Bench) -> &mut Account {
    let lucky = bench.lucky;
    bench.world.accounts.get_mut(&lucky).unwrap()
}

/// Lucky alone takes Main's tasks.
fn only_lucky(bench: &mut Bench) {
    let (leader, lucky) = (bench.leader, bench.lucky);
    bench.world.leaders.get_mut(&leader).unwrap().helpers = vec![lucky];
}

#[test]
fn a_signed_out_account_takes_nothing_and_its_tasks_wait_saying_why() {
    let mut bench = bench();
    let (leader, other) = (bench.leader, bench.other);
    lucky(&mut bench).is_sign_in_ended = true;
    queued(&mut bench.board, "t0any", leader, TeamPriority::Normal, 1);
    handed(&mut bench, "t0dlg");
    let plan_one = plan(&mut bench.board, &bench.world);
    assert_eq!(
        started(&plan_one),
        [("t0any", &WorkerKey::Account(other))],
        "a task anyone may do goes to the account that works"
    );
    assert_eq!(
        waiting(&bench, "t0dlg"),
        held(TeamRestReason::SignInEnded),
        "one handed to it by name waits, and does not fail"
    );
    assert_eq!(
        bench.board.get("t0dlg").unwrap().job.state,
        TeamJobState::Queued
    );

    lucky(&mut bench).is_sign_in_ended = false;
    let plan_two = plan(&mut bench.board, &bench.world);
    assert_eq!(
        started(&plan_two),
        [("t0dlg", &WorkerKey::Account(bench.lucky))],
        "signed in again, it takes the task by itself"
    );
    assert_eq!(waiting(&bench, "t0dlg"), None);
}

#[test]
fn a_signed_out_account_holds_even_what_its_failed_starts_would_let_through() {
    let mut bench = bench();
    only_lucky(&mut bench);
    let lucky_key = WorkerKey::Account(bench.lucky);
    bench.world.resting.insert(
        lucky_key.clone(),
        Rest {
            until: Timestamp::from_second(1_000).unwrap(),
            reason: TeamRestReason::StartFailures,
            window: None,
        },
    );
    handed(&mut bench, "t0dlg");
    lucky(&mut bench).is_sign_in_ended = true;
    assert!(plan(&mut bench.board, &bench.world).starts.is_empty());
    assert_eq!(waiting(&bench, "t0dlg"), held(TeamRestReason::SignInEnded));

    // Without the sign-in in the way, a task handed out by name goes past failed starts.
    lucky(&mut bench).is_sign_in_ended = false;
    assert_eq!(
        started(&plan(&mut bench.board, &bench.world)),
        [("t0dlg", &lucky_key)]
    );
}

#[test]
fn a_task_that_goes_on_with_a_signed_out_account_waits_for_it() {
    let mut bench = bench();
    let (leader, lucky_id) = (bench.leader, bench.lucky);
    bench.board.insert(entry(
        "t0bak",
        leader,
        lucky_id,
        TeamJobState::ChangesRequested,
    ));
    lucky(&mut bench).is_sign_in_ended = true;
    assert!(plan(&mut bench.board, &bench.world).starts.is_empty());
    assert_eq!(
        waiting(&bench, "t0bak"),
        held(TeamRestReason::SignInEnded),
        "it stays with its account rather than fail or move"
    );
    lucky(&mut bench).is_sign_in_ended = false;
    let plan = plan(&mut bench.board, &bench.world);
    assert_eq!(started(&plan), [("t0bak", &WorkerKey::Account(lucky_id))]);
    assert!(!plan.starts[0].is_fresh, "in its own conversation");
}

#[test]
fn a_full_account_holds_its_tasks_handed_by_name_too_until_room_frees() {
    let mut bench = bench();
    only_lucky(&mut bench);
    lucky(&mut bench).connections = Connections {
        open: MAX_CONNECTIONS - SESSION_ROOM + 1,
        connecting: 0,
    };
    handed(&mut bench, "t0dlg");
    queued(
        &mut bench.board,
        "t0any",
        bench.leader,
        TeamPriority::Normal,
        1,
    );
    assert!(plan(&mut bench.board, &bench.world).starts.is_empty());
    for id in ["t0dlg", "t0any"] {
        assert_eq!(
            waiting(&bench, id),
            held(TeamRestReason::ConnectionsFull),
            "{id}"
        );
    }

    lucky(&mut bench).connections.open = MAX_CONNECTIONS - SESSION_ROOM;
    assert_eq!(
        started(&plan(&mut bench.board, &bench.world)),
        [("t0dlg", &WorkerKey::Account(bench.lucky))],
        "room for one more session: one starts"
    );
}

#[test]
fn starts_in_one_pass_and_runs_still_connecting_each_take_a_sessions_room() {
    let mut bench = bench();
    only_lucky(&mut bench);
    lucky(&mut bench).limit = Limit::Open;
    lucky(&mut bench).connections = Connections {
        open: MAX_CONNECTIONS - 3 * SESSION_ROOM,
        connecting: 1,
    };
    for (index, id) in ["t0one", "t0two", "t0thr"].into_iter().enumerate() {
        let age = i64::try_from(index).unwrap() + 1;
        queued(
            &mut bench.board,
            id,
            bench.leader,
            TeamPriority::Normal,
            age,
        );
    }
    let plan_one = plan(&mut bench.board, &bench.world);
    assert_eq!(
        started(&plan_one),
        [
            ("t0one", &WorkerKey::Account(bench.lucky)),
            ("t0two", &WorkerKey::Account(bench.lucky)),
        ],
        "a run still connecting and the two that start fill the room"
    );
    assert_eq!(
        waiting(&bench, "t0thr"),
        held(TeamRestReason::ConnectionsFull)
    );
    assert_eq!(
        bench.world.holds(&bench.board).get(&bench.lucky),
        Some(&TeamRestReason::ConnectionsFull),
        "what the app is told"
    );

    // The two opened their sessions and the first run holds its connections now.
    for id in ["t0one", "t0two"] {
        bench.board.get_mut(id).unwrap().job.state = TeamJobState::Working;
    }
    lucky(&mut bench).connections = Connections {
        open: MAX_CONNECTIONS - 4 * SESSION_ROOM,
        connecting: 0,
    };
    assert_eq!(
        started(&plan(&mut bench.board, &bench.world)),
        [("t0thr", &WorkerKey::Account(bench.lucky))]
    );
    assert!(bench.world.holds(&bench.board).is_empty());
}

#[test]
fn a_task_anyone_may_do_names_the_hold_that_passes_by_itself() {
    let mut bench = bench();
    let (leader, other) = (bench.leader, bench.other);
    lucky(&mut bench).is_sign_in_ended = true;
    bench
        .world
        .accounts
        .get_mut(&other)
        .unwrap()
        .connections
        .open = MAX_CONNECTIONS;
    queued(&mut bench.board, "t0any", leader, TeamPriority::Normal, 1);
    assert!(plan(&mut bench.board, &bench.world).starts.is_empty());
    assert_eq!(
        waiting(&bench, "t0any"),
        held(TeamRestReason::ConnectionsFull)
    );
    let holds = bench.world.holds(&bench.board);
    assert_eq!(holds.get(&bench.lucky), Some(&TeamRestReason::SignInEnded));
    assert_eq!(holds.get(&other), Some(&TeamRestReason::ConnectionsFull));
}
