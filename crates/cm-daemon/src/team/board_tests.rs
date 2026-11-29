use jiff::Timestamp;

use super::super::limits::{Caps, Limit};
use super::*;

/// The automatic limits: 4 running and 10 a minute for the main account, none of its
/// own for a helper account.
pub(in crate::team) const FIXED: Caps = Caps {
    active: Limit::Role(4),
    per_minute: 10,
};
pub(in crate::team) const AUTOMATIC: Room = Room {
    caps: FIXED,
    leader_sub_sessions: 0,
    helper: Limit::Open,
    helper_sub_sessions: 0,
};

/// An agent that takes `concurrency` tasks at once, for a main account with `caps`.
fn agent(concurrency: usize, caps: Caps) -> Room {
    Room {
        caps,
        helper: Limit::Role(concurrency),
        ..AUTOMATIC
    }
}

pub(in crate::team) fn entry(
    id: &str,
    leader: InstanceId,
    helper: InstanceId,
    state: TeamJobState,
) -> Entry {
    let mut entry = Entry::from_record(TeamJobRecord {
        id: id.into(),
        leader,
        helper: Some(helper),
        agent: None,
        helper_name: "Helper".into(),
        title: "Task".into(),
        state: state_name(state).into(),
        branch: format!("cm/h/{id}"),
        worktree: format!("/Users/me/repo/.claude/worktrees/cm-h-{id}"),
        base: "abc".into(),
        session_id: Some("s".into()),
        model: None,
        effort: None,
        summary: None,
        note: None,
        changed_files: None,
        timeout_minutes: 60,
        worked_seconds: 5,
        outcome: None,
        pending_message: None,
        task: None,
        cleaned: false,
        run_started_at: None,
        run_ended_at: None,
        created_at: Timestamp::UNIX_EPOCH,
        updated_at: Timestamp::UNIX_EPOCH,
        parent_conversation: None,
        parent_desktop: false,
        number: 1,
        priority: "normal".into(),
        rank: 0,
        eligibility: "{}".into(),
        depends_on: "[]".into(),
        folder: String::new(),
        origin_cwd: None,
        base_ref: None,
        spec: None,
        criteria: None,
        round: 0,
        avoid_worker: None,
        team: None,
        role: None,
        goal: None,
        is_legacy: false,
        handovers: 0,
        avoid_cause: None,
        failed_members: None,
        asked_model: None,
        asked_effort: None,
    });
    entry.job.state = state;
    entry
}

#[test]
fn records_round_trip_and_name_their_repository() {
    let (leader, helper) = (InstanceId::generate(), InstanceId::generate());
    let mut entry = entry("t0001", leader, helper, TeamJobState::Paused);
    entry.order.model = Some("opus".into());
    let record = entry.record();
    assert_eq!(record.state, "paused");
    assert_eq!(record.worked_seconds, 5);
    assert_eq!(
        (
            record.asked_model.as_deref(),
            record.asked_effort.as_deref()
        ),
        (Some("opus"), None),
        "what it asked for, apart from what it ran on"
    );
    let again = Entry::from_record(record);
    assert_eq!(again.job, entry.job);
    assert_eq!(again.order, entry.order);
    assert_eq!(again.repository().unwrap(), PathBuf::from("/Users/me/repo"));
    assert_eq!(parse_state("garbage"), TeamJobState::Failed);
}

#[test]
fn why_a_task_moved_and_who_failed_on_it_survive_a_restart() {
    use crate::team::scheduler::plan::WorkerKey;
    let (leader, helper) = (InstanceId::generate(), InstanceId::generate());
    let mut entry = entry("t0001", leader, helper, TeamJobState::Queued);
    entry.avoid = Some(WorkerKey::Account(helper));
    entry.avoid_cause = Some(cm_proto::TeamHandoverCause::Failures);
    entry.failed_members = [WorkerKey::Account(helper), WorkerKey::Agent("codex".into())].into();
    let record = entry.record();
    assert_eq!(record.avoid_cause.as_deref(), Some("failures"));
    let again = Entry::from_record(record);
    assert_eq!(again.avoid, entry.avoid);
    assert_eq!(
        again.avoid_cause,
        Some(cm_proto::TeamHandoverCause::Failures)
    );
    assert_eq!(again.failed_members, entry.failed_members);
    // Nothing kept: nothing restored, and an unreadable column is no member.
    let mut plain = entry.record();
    plain.avoid_cause = None;
    plain.failed_members = Some("not json".into());
    let again = Entry::from_record(plain);
    assert!(again.avoid_cause.is_none() && again.failed_members.is_empty());
    assert_eq!(
        Entry::from_record(entry.record()).record().failed_members,
        entry.record().failed_members
    );
}

#[test]
fn limits_count_running_tasks_and_keep_paused_ones() {
    let (leader, other) = (InstanceId::generate(), InstanceId::generate());
    let helpers: Vec<InstanceId> = (0..4).map(|_| InstanceId::generate()).collect();
    let mut board = Board::default();
    board.insert(entry("t0001", leader, helpers[0], TeamJobState::Working));
    board.insert(entry("t0002", leader, helpers[0], TeamJobState::Pausing));
    assert!(
        board
            .may_run(leader, Worker::Account(helpers[0]), &AUTOMATIC)
            .is_ok(),
        "a helper on automatic follows the main account"
    );
    assert!(
        board
            .may_run(other, Worker::Account(helpers[0]), &AUTOMATIC)
            .is_ok(),
        "for any main account"
    );
    let numbered = Room {
        helper: Limit::Total(2),
        ..AUTOMATIC
    };
    assert!(
        board
            .may_run(other, Worker::Account(helpers[0]), &numbered)
            .is_err(),
        "one set to 2 takes two, for all main accounts together"
    );
    assert!(
        board
            .may_run(leader, Worker::Account(helpers[1]), &AUTOMATIC)
            .is_ok()
    );
    board.insert(entry("t0003", leader, helpers[1], TeamJobState::Starting));
    board.insert(entry("t0004", leader, helpers[2], TeamJobState::Working));
    assert!(
        board
            .may_run(leader, Worker::Account(helpers[3]), &AUTOMATIC)
            .is_err(),
        "four per main account"
    );
    board.get_mut("t0004").unwrap().job.state = TeamJobState::Paused;
    assert!(
        board
            .may_run(leader, Worker::Account(helpers[3]), &AUTOMATIC)
            .is_ok(),
        "paused ones do not run"
    );
    for n in 5..=13 {
        board.insert(entry(
            &format!("t00{n:02}"),
            leader,
            helpers[3],
            TeamJobState::Paused,
        ));
    }
    assert!(
        board
            .may_run(leader, Worker::Account(helpers[3]), &AUTOMATIC)
            .is_ok(),
        "paused tasks never count, however many"
    );
    board.insert(entry("t0099", other, helpers[3], TeamJobState::Done));
    assert!(board.is_helping(helpers[0]));
    assert!(!board.is_helping(helpers[3]));
}

#[test]
fn agents_run_as_many_tasks_as_the_user_allows() {
    let leader = InstanceId::generate();
    let mut board = Board::default();
    let mut running = entry("t0001", leader, leader, TeamJobState::Working);
    running.job.helper = None;
    running.job.agent = Some("a0001".into());
    board.insert(running);
    assert!(
        board
            .may_run(leader, Worker::Agent("a0001"), &agent(1, FIXED))
            .is_err()
    );
    assert!(
        board
            .may_run(leader, Worker::Agent("a0001"), &agent(2, FIXED))
            .is_ok()
    );
    assert!(
        board
            .may_run(leader, Worker::Agent("a0002"), &agent(1, FIXED))
            .is_ok()
    );
    assert_eq!(board.active_for_agent("a0001"), 1);
    assert!(
        !board.is_helping(leader),
        "an agent's task keeps no account busy"
    );
    let entry = board.get("t0001").unwrap();
    assert_eq!(entry.worker(), Worker::Agent("a0001"));
    assert!(!entry.can_continue() || entry.session.is_some());
}

#[test]
fn a_main_account_with_big_agents_runs_more_at_once() {
    let leader = InstanceId::generate();
    let mut board = Board::default();
    for n in 0..10 {
        let mut running = entry(&format!("t00{n:02}"), leader, leader, TeamJobState::Working);
        running.job.helper = None;
        running.job.agent = Some("a0001".into());
        board.insert(running);
    }
    assert!(
        board
            .may_run(leader, Worker::Agent("a0001"), &agent(40, FIXED))
            .is_err()
    );
    let big = super::super::limits::caps(None, [], [40]);
    assert!(
        board
            .may_run(leader, Worker::Agent("a0001"), &agent(40, big))
            .is_ok()
    );
    assert!(
        board
            .may_run(leader, Worker::Agent("a0001"), &agent(10, big))
            .is_err(),
        "its own limit"
    );
}

#[test]
fn each_state_allows_only_what_makes_sense() {
    use TeamJobState::*;
    assert!(may_pause(Working).is_ok());
    for state in [Starting, Pausing, Paused, Done, Failed, Cancelled] {
        assert!(may_pause(state).is_err(), "{state:?}");
    }
    assert!(may_resume(Paused).is_ok());
    for state in [Starting, Working, Pausing, Done, Failed, Cancelled] {
        assert!(may_resume(state).is_err(), "{state:?}");
    }
    for state in [Done, Paused, Failed] {
        assert!(may_reply(state, true).is_ok(), "{state:?}");
        assert!(may_reply(state, false).is_err(), "{state:?}");
    }
    for state in [Starting, Working, Pausing, Cancelled] {
        assert!(may_reply(state, true).is_err(), "{state:?}");
    }
    for state in [Starting, Working, Pausing, Paused] {
        assert!(may_cancel(state).is_ok(), "{state:?}");
    }
    for state in [Done, Failed, Cancelled] {
        assert!(may_cancel(state).is_err(), "{state:?}");
    }
    assert!(is_settled(Paused) && is_settled(Done) && !is_settled(Pausing));
}
