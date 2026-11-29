use cm_model::{Folder, FolderId, FolderIdentity, InstanceId};
use cm_proto::{HostAgentKind, TeamEligibility, TeamJobState, TeamPriority, TeamWorkerKind};
use cm_store::FolderRecord;
use jiff::Timestamp;
use tokio::sync::watch;

use super::super::super::board::tests::{FIXED, entry};
use super::super::super::board::{Entry, Wish};
use super::super::super::limits::Limit;
use super::super::rest::Rest;
use super::*;

const REPO: &str = "/Users/me/repo";

pub(super) struct Bench {
    pub(super) board: Board,
    pub(super) world: World,
    pub(super) leader: InstanceId,
    pub(super) lucky: InstanceId,
    pub(super) other: InstanceId,
}

pub(super) fn bench() -> Bench {
    let (leader, lucky, other) = (
        InstanceId::generate(),
        InstanceId::generate(),
        InstanceId::generate(),
    );
    let mut world = World {
        folders: vec![FolderRecord {
            folder: Folder {
                id: FolderId::generate(),
                path: REPO.into(),
                identity: FolderIdentity {
                    file_id: 1,
                    birth_ns: 1,
                },
                created_at: Timestamp::UNIX_EPOCH,
            },
            instances: vec![leader, lucky, other],
            read_only: Vec::new(),
        }],
        ..World::default()
    };
    for (id, name) in [(lucky, "Lucky"), (other, "Other")] {
        world.accounts.insert(
            id,
            Account {
                name: name.into(),
                slug: name.to_lowercase(),
                limit: Limit::Total(1),
                sub_sessions: 0,
                is_sign_in_ended: false,
                connections: Connections::default(),
                capacity: None,
            },
        );
    }
    world.leaders.insert(leader, view(vec![lucky, other]));
    Bench {
        board: Board::default(),
        world,
        leader,
        lucky,
        other,
    }
}

fn view(helpers: Vec<InstanceId>) -> Leader {
    Leader {
        is_on: true,
        factory_running: true,
        helpers,
        agents: Vec::new(),
        caps: FIXED,
        sub_sessions: 0,
        starts_left: 100,
    }
}

/// A task waiting for its first start, created `age` seconds after the epoch.
pub(super) fn queued(
    board: &mut Board,
    id: &str,
    leader: InstanceId,
    priority: TeamPriority,
    age: i64,
) {
    let mut entry = Entry::new_waiting(id.into(), leader, Timestamp::UNIX_EPOCH);
    entry.job.priority = priority;
    entry.job.rank = age * 1024;
    entry.job.folder = REPO.into();
    entry.job.title = id.into();
    board.insert(entry);
}

/// A task running on `helper`, started `at` seconds after the epoch.
fn running(
    board: &mut Board,
    id: &str,
    leader: InstanceId,
    helper: InstanceId,
    priority: TeamPriority,
    at: i64,
) {
    let mut entry = entry(id, leader, helper, TeamJobState::Working);
    entry.job.priority = priority;
    entry.job.run_started_at = Some(Timestamp::from_second(at).unwrap());
    entry.wish = Some(watch::channel(Wish::Run).0);
    board.insert(entry);
}

pub(super) fn started(plan: &Plan) -> Vec<(&str, &WorkerKey)> {
    plan.starts
        .iter()
        .map(|planned| (planned.job.as_str(), &planned.worker))
        .collect()
}

pub(super) fn reason(board: &Board, id: &str) -> Option<TeamWaitReason> {
    board
        .get(id)
        .and_then(|entry| entry.job.waiting.as_ref())
        .map(|waiting| waiting.reason)
}

#[test]
fn higher_priority_first_then_the_oldest() {
    let mut bench = bench();
    let leader = bench.leader;
    queued(&mut bench.board, "t0low", leader, TeamPriority::Low, 1);
    queued(&mut bench.board, "t0new", leader, TeamPriority::Normal, 5);
    queued(&mut bench.board, "t0old", leader, TeamPriority::Normal, 2);
    queued(&mut bench.board, "t0urg", leader, TeamPriority::Urgent, 9);
    let plan = plan(&mut bench.board, &bench.world);
    // Two accounts that take one task each.
    assert_eq!(
        plan.starts
            .iter()
            .map(|planned| planned.job.as_str())
            .collect::<Vec<_>>(),
        ["t0urg", "t0old"]
    );
    assert!(plan.starts.iter().all(|planned| planned.is_fresh));
    assert_eq!(
        bench.board.get("t0urg").unwrap().job.state,
        TeamJobState::Starting
    );
    assert_eq!(
        reason(&bench.board, "t0new"),
        Some(TeamWaitReason::WorkersBusy)
    );
    assert_eq!(
        reason(&bench.board, "t0low"),
        Some(TeamWaitReason::WorkersBusy)
    );
    assert!(plan.changed.contains(&"t0new".to_owned()));
}

#[test]
fn a_new_task_goes_to_the_least_busy_eligible_worker() {
    let mut bench = bench();
    let (leader, lucky, other) = (bench.leader, bench.lucky, bench.other);
    for account in [lucky, other] {
        bench.world.accounts.get_mut(&account).unwrap().limit = Limit::Open;
    }
    running(
        &mut bench.board,
        "t0run",
        leader,
        lucky,
        TeamPriority::Normal,
        1,
    );
    queued(&mut bench.board, "t0new", leader, TeamPriority::Normal, 2);
    let plan = plan(&mut bench.board, &bench.world);
    assert_eq!(started(&plan), [("t0new", &WorkerKey::Account(other))]);
    assert_eq!(plan.starts[0].name, "Other");
    assert_eq!(plan.starts[0].slug, "other");
}

#[test]
fn eligibility_names_accounts_agents_or_kinds() {
    let mut bench = bench();
    let leader = bench.leader;
    bench.world.leaders.get_mut(&leader).unwrap().agents = vec![AgentSlot {
        id: "a0001".into(),
        name: "Codex".into(),
        kind: HostAgentKind::Codex,
        model: None,
        effort: None,
        concurrency: 2,
        is_available: true,
    }];
    queued(&mut bench.board, "t0cdx", leader, TeamPriority::Normal, 1);
    bench.board.get_mut("t0cdx").unwrap().job.eligibility = TeamEligibility {
        kinds: vec![TeamWorkerKind::Codex],
        ..TeamEligibility::default()
    };
    queued(&mut bench.board, "t0oth", leader, TeamPriority::Normal, 2);
    bench.board.get_mut("t0oth").unwrap().job.eligibility = TeamEligibility {
        accounts: vec![bench.other],
        ..TeamEligibility::default()
    };
    queued(&mut bench.board, "t0gem", leader, TeamPriority::Normal, 3);
    bench.board.get_mut("t0gem").unwrap().job.eligibility = TeamEligibility {
        kinds: vec![TeamWorkerKind::Gemini],
        ..TeamEligibility::default()
    };
    let plan = plan(&mut bench.board, &bench.world);
    assert_eq!(
        started(&plan),
        [
            ("t0cdx", &WorkerKey::Agent("a0001".into())),
            ("t0oth", &WorkerKey::Account(bench.other)),
        ]
    );
    assert_eq!(
        reason(&bench.board, "t0gem"),
        Some(TeamWaitReason::NoEligibleWorker)
    );
}

#[test]
fn a_task_waits_until_what_it_depends_on_is_accepted() {
    let mut bench = bench();
    let leader = bench.leader;
    queued(&mut bench.board, "t0dep", leader, TeamPriority::Normal, 1);
    bench.board.get_mut("t0dep").unwrap().job.state = TeamJobState::Review;
    queued(&mut bench.board, "t0aft", leader, TeamPriority::High, 2);
    bench.board.get_mut("t0aft").unwrap().job.depends_on = vec!["t0dep".into()];
    let first = plan(&mut bench.board, &bench.world);
    assert!(first.starts.is_empty());
    let waiting = |bench: &Bench| {
        bench
            .board
            .get("t0aft")
            .unwrap()
            .job
            .waiting
            .clone()
            .unwrap()
    };
    assert_eq!(waiting(&bench).reason, TeamWaitReason::Dependencies);
    assert_eq!(waiting(&bench).jobs, ["t0dep"]);

    // One that is gone was never accepted (an accepted one leaves the list as it goes), and
    // one cancelled will not be: both hold it up for someone to decide.
    bench.board.get_mut("t0aft").unwrap().job.depends_on = vec!["t0dep".into(), "t0gon".into()];
    plan(&mut bench.board, &bench.world);
    assert_eq!(waiting(&bench).reason, TeamWaitReason::DependencyDropped);
    assert_eq!(waiting(&bench).jobs, ["t0gon"]);
    bench.board.get_mut("t0aft").unwrap().job.depends_on = vec!["t0dep".into()];
    bench.board.get_mut("t0dep").unwrap().job.state = TeamJobState::Cancelled;
    plan(&mut bench.board, &bench.world);
    assert_eq!(waiting(&bench).reason, TeamWaitReason::DependencyDropped);

    bench.board.get_mut("t0dep").unwrap().job.state = TeamJobState::Done;
    let second = plan(&mut bench.board, &bench.world);
    assert_eq!(second.starts.len(), 1);
    assert_eq!(bench.board.get("t0aft").unwrap().job.waiting, None);
}

#[test]
fn limits_of_the_main_account_and_the_worker_hold() {
    let mut bench = bench();
    let (leader, lucky, other) = (bench.leader, bench.lucky, bench.other);
    running(
        &mut bench.board,
        "t0run",
        leader,
        lucky,
        TeamPriority::Normal,
        1,
    );
    queued(&mut bench.board, "t0one", leader, TeamPriority::Normal, 2);
    queued(&mut bench.board, "t0two", leader, TeamPriority::Normal, 3);
    let plan_one = plan(&mut bench.board, &bench.world);
    assert_eq!(
        started(&plan_one),
        [("t0one", &WorkerKey::Account(other))],
        "Lucky takes one at a time and has one"
    );
    assert_eq!(
        reason(&bench.board, "t0two"),
        Some(TeamWaitReason::WorkersBusy)
    );

    // The main account's own number: 2 at once, and 2 run.
    let mut bench = self::bench();
    let (leader, lucky) = (bench.leader, bench.lucky);
    bench.world.leaders.get_mut(&leader).unwrap().caps.active = Limit::Total(2);
    for account in bench.world.accounts.values_mut() {
        account.limit = Limit::Open;
    }
    running(
        &mut bench.board,
        "t0ra",
        leader,
        lucky,
        TeamPriority::Normal,
        1,
    );
    running(
        &mut bench.board,
        "t0rb",
        leader,
        lucky,
        TeamPriority::Normal,
        2,
    );
    queued(&mut bench.board, "t0new", leader, TeamPriority::Normal, 3);
    assert!(plan(&mut bench.board, &bench.world).starts.is_empty());
}

#[test]
fn an_urgent_task_pauses_the_lowest_priority_newest_run_once() {
    let mut bench = bench();
    let (leader, lucky, other) = (bench.leader, bench.lucky, bench.other);
    running(
        &mut bench.board,
        "t0hig",
        leader,
        lucky,
        TeamPriority::High,
        1,
    );
    running(
        &mut bench.board,
        "t0low",
        leader,
        other,
        TeamPriority::Low,
        2,
    );
    queued(&mut bench.board, "t0urg", leader, TeamPriority::Urgent, 3);
    queued(&mut bench.board, "t0nor", leader, TeamPriority::Normal, 4);
    let first = plan(&mut bench.board, &bench.world);
    assert!(first.starts.is_empty());
    assert_eq!(first.yields, [("t0low".to_owned(), "t0urg".to_owned())]);
    assert_eq!(
        bench.board.get("t0low").unwrap().yielding_to.as_deref(),
        Some("t0urg")
    );
    assert_eq!(
        bench.board.get("t0low").unwrap().job.state,
        TeamJobState::Working,
        "it pauses at the end of its step, never cancelled"
    );
    let waiting = bench
        .board
        .get("t0urg")
        .unwrap()
        .job
        .waiting
        .clone()
        .unwrap();
    assert_eq!(
        (waiting.reason, waiting.jobs),
        (TeamWaitReason::WorkersBusy, vec!["t0low".to_owned()]),
        "it says which run makes room for it"
    );
    let again = plan(&mut bench.board, &bench.world);
    assert!(
        again.yields.is_empty(),
        "one at a time for the same urgent task"
    );
    assert_eq!(
        bench
            .board
            .get("t0urg")
            .unwrap()
            .job
            .waiting
            .as_ref()
            .unwrap()
            .jobs,
        ["t0low"],
        "still, on later passes"
    );
    assert!(
        bench
            .board
            .get("t0nor")
            .unwrap()
            .job
            .waiting
            .as_ref()
            .unwrap()
            .jobs
            .is_empty(),
        "only for the task it yields to"
    );

    // Paused: the urgent task takes its place, the paused one waits.
    bench.board.get_mut("t0low").unwrap().job.state = TeamJobState::Queued;
    bench.board.get_mut("t0low").unwrap().yielding_to = None;
    let after = plan(&mut bench.board, &bench.world);
    assert_eq!(started(&after), [("t0urg", &WorkerKey::Account(other))]);
}

#[test]
fn urgent_tasks_never_pause_each_other() {
    let mut bench = bench();
    let (leader, lucky, other) = (bench.leader, bench.lucky, bench.other);
    running(
        &mut bench.board,
        "t0ua",
        leader,
        lucky,
        TeamPriority::Urgent,
        1,
    );
    running(
        &mut bench.board,
        "t0ub",
        leader,
        other,
        TeamPriority::Urgent,
        2,
    );
    queued(&mut bench.board, "t0uc", leader, TeamPriority::Urgent, 3);
    let plan = plan(&mut bench.board, &bench.world);
    assert!(plan.yields.is_empty() && plan.starts.is_empty());
}

#[test]
fn a_paused_factory_starts_nothing() {
    let mut bench = bench();
    let leader = bench.leader;
    bench
        .world
        .leaders
        .get_mut(&leader)
        .unwrap()
        .factory_running = false;
    queued(&mut bench.board, "t0new", leader, TeamPriority::Urgent, 1);
    let plan = plan(&mut bench.board, &bench.world);
    assert!(plan.starts.is_empty() && plan.yields.is_empty());
    assert_eq!(
        reason(&bench.board, "t0new"),
        Some(TeamWaitReason::FactoryPaused)
    );
}

#[test]
fn main_accounts_take_turns_on_a_shared_worker() {
    let mut bench = bench();
    let (first, lucky) = (bench.leader, bench.lucky);
    let second = InstanceId::generate();
    bench.world.leaders.insert(second, view(vec![lucky]));
    bench.world.folders[0].instances.push(second);
    bench.world.accounts.get_mut(&lucky).unwrap().limit = Limit::Total(2);
    bench.world.accounts.remove(&bench.other);
    running(
        &mut bench.board,
        "t0run",
        first,
        lucky,
        TeamPriority::Normal,
        1,
    );
    queued(&mut bench.board, "t0fst", first, TeamPriority::Normal, 2);
    queued(&mut bench.board, "t0sec", second, TeamPriority::Normal, 3);
    let plan = plan(&mut bench.board, &bench.world);
    assert_eq!(
        started(&plan),
        [("t0sec", &WorkerKey::Account(lucky))],
        "the account with nothing running goes first, though its task is newer"
    );
}

#[test]
fn a_task_sent_back_waits_for_its_own_worker() {
    let mut bench = bench();
    let (leader, lucky, other) = (bench.leader, bench.lucky, bench.other);
    running(
        &mut bench.board,
        "t0run",
        leader,
        lucky,
        TeamPriority::Normal,
        1,
    );
    let mut back = entry("t0bak", leader, lucky, TeamJobState::ChangesRequested);
    back.job.priority = TeamPriority::Normal;
    back.job.rank = -5;
    bench.board.insert(back);
    queued(&mut bench.board, "t0new", leader, TeamPriority::Normal, 9);
    let plan_one = plan(&mut bench.board, &bench.world);
    assert_eq!(
        started(&plan_one),
        [("t0new", &WorkerKey::Account(other))],
        "Other has room, but the conversation is Lucky's"
    );
    assert_eq!(
        reason(&bench.board, "t0bak"),
        Some(TeamWaitReason::WorkersBusy)
    );

    bench.board.get_mut("t0run").unwrap().job.state = TeamJobState::Review;
    let plan_two = plan(&mut bench.board, &bench.world);
    assert_eq!(started(&plan_two), [("t0bak", &WorkerKey::Account(lucky))]);
    assert!(
        !plan_two.starts[0].is_fresh,
        "it goes on in its conversation"
    );

    // Its worker stopped being listed.
    let mut bench = self::bench();
    let (leader, lucky) = (bench.leader, bench.lucky);
    bench.world.leaders.get_mut(&leader).unwrap().helpers = vec![bench.other];
    bench.board.insert(entry(
        "t0bak",
        leader,
        lucky,
        TeamJobState::ChangesRequested,
    ));
    plan(&mut bench.board, &bench.world);
    assert_eq!(
        reason(&bench.board, "t0bak"),
        Some(TeamWaitReason::WorkerUnavailable)
    );
}

#[test]
fn rate_limits_and_resting_workers_hold_tasks_back() {
    let mut bench = bench();
    let leader = bench.leader;
    bench.world.leaders.get_mut(&leader).unwrap().starts_left = 1;
    queued(&mut bench.board, "t0one", leader, TeamPriority::Normal, 1);
    queued(&mut bench.board, "t0two", leader, TeamPriority::Normal, 2);
    let plan_one = plan(&mut bench.board, &bench.world);
    assert_eq!(plan_one.starts.len(), 1);
    assert_eq!(
        reason(&bench.board, "t0two"),
        Some(TeamWaitReason::RateLimited)
    );

    let mut bench = self::bench();
    let leader = bench.leader;
    let soon = Timestamp::from_second(100).unwrap();
    let later = Timestamp::from_second(200).unwrap();
    bench.world.resting.insert(
        WorkerKey::Account(bench.lucky),
        Rest {
            until: later,
            reason: cm_proto::TeamRestReason::StartFailures,
            window: None,
        },
    );
    bench.world.resting.insert(
        WorkerKey::Account(bench.other),
        Rest {
            until: soon,
            reason: cm_proto::TeamRestReason::Quota,
            window: None,
        },
    );
    queued(&mut bench.board, "t0one", leader, TeamPriority::Normal, 1);
    assert!(plan(&mut bench.board, &bench.world).starts.is_empty());
    let waiting = bench
        .board
        .get("t0one")
        .unwrap()
        .job
        .waiting
        .clone()
        .unwrap();
    assert_eq!(
        (waiting.reason, waiting.until, waiting.rest),
        (
            TeamWaitReason::WorkerResting,
            Some(soon),
            Some(cm_proto::TeamRestReason::Quota)
        ),
        "the first one back"
    );
    // Handed out by name just now: it starts anyway.
    bench.board.get_mut("t0one").unwrap().is_handed_now = true;
    assert_eq!(plan(&mut bench.board, &bench.world).starts.len(), 1);
}

#[test]
fn the_order_is_the_same_every_time() {
    let orders: Vec<Vec<String>> = (0..5)
        .map(|_| {
            let mut bench = bench();
            for account in bench.world.accounts.values_mut() {
                account.limit = Limit::Open;
            }
            let leader = bench.leader;
            for (index, priority) in [
                TeamPriority::Low,
                TeamPriority::High,
                TeamPriority::Normal,
                TeamPriority::High,
            ]
            .into_iter()
            .enumerate()
            {
                let age = i64::try_from(index).unwrap();
                queued(
                    &mut bench.board,
                    &format!("t000{index}"),
                    leader,
                    priority,
                    age,
                );
            }
            plan(&mut bench.board, &bench.world)
                .starts
                .into_iter()
                .map(|planned| planned.job)
                .collect()
        })
        .collect();
    assert_eq!(orders[0], ["t0001", "t0003", "t0002", "t0000"]);
    assert!(orders.iter().all(|order| *order == orders[0]));
}

#[test]
fn between_main_accounts_equally_busy_the_older_task_goes_first() {
    let mut bench = bench();
    let (first, lucky) = (bench.leader, bench.lucky);
    let second = InstanceId::generate();
    bench.world.leaders.insert(second, view(vec![lucky]));
    bench.world.folders[0].instances.push(second);
    bench.world.accounts.remove(&bench.other);
    queued(&mut bench.board, "t0aaa", first, TeamPriority::Normal, 10);
    queued(&mut bench.board, "t0zzz", second, TeamPriority::Normal, 5);
    let plan = plan(&mut bench.board, &bench.world);
    assert_eq!(
        started(&plan),
        [("t0zzz", &WorkerKey::Account(lucky))],
        "by rank, not by id"
    );
}

fn standing(
    limited: Option<(cm_proto::TeamQuotaWindow, i64)>,
    nearly_full: Option<(cm_proto::TeamQuotaWindow, i64)>,
    used: u8,
) -> super::super::super::quota::Standing {
    let at = |seconds: i64| Timestamp::from_second(seconds).unwrap();
    super::super::super::quota::Standing {
        windows: vec![cm_proto::TeamQuotaReading {
            window: cm_proto::TeamQuotaWindow::FiveHour,
            used_percent: Some(used),
            resets_at: Some(at(3600)),
            is_limited: limited.is_some(),
            observed_at: at(0),
        }],
        limited: limited.map(|(window, until)| (window, at(until))),
        nearly_full: nearly_full.map(|(window, resets)| (window, Some(at(resets)))),
    }
}

const WEEK: i64 = 7 * 24 * 3600;

#[test]
fn work_pinned_to_an_account_past_its_weekly_limit_goes_on_with_another() {
    let mut bench = bench();
    let (leader, lucky, other) = (bench.leader, bench.lucky, bench.other);
    let mut pinned = entry("t0pin", leader, lucky, TeamJobState::Queued);
    pinned.job.eligibility = TeamEligibility {
        accounts: vec![lucky],
        ..TeamEligibility::default()
    };
    pinned.job.helper_name = "Lucky".into();
    bench.board.insert(pinned);
    bench.world.quota.insert(
        lucky,
        standing(Some((cm_proto::TeamQuotaWindow::Weekly, WEEK)), None, 100),
    );
    let plan = plan(&mut bench.board, &bench.world);
    assert_eq!(started(&plan), [("t0pin", &WorkerKey::Account(other))]);
    let planned = &plan.starts[0];
    assert!(!planned.is_fresh, "it goes on in Lucky's conversation");
    let handover = planned.handover.as_ref().expect("a handover");
    assert_eq!(handover.from.helper, Some(lucky));
    assert_eq!(handover.from.name, "Lucky");
    assert_eq!(
        handover.cause,
        Some(cm_proto::TeamHandoverCause::WeeklyLimit)
    );
}

#[test]
fn work_on_an_account_past_its_five_hour_limit_waits_for_it() {
    let mut bench = bench();
    let (leader, lucky) = (bench.leader, bench.lucky);
    bench
        .board
        .insert(entry("t0pin", leader, lucky, TeamJobState::Queued));
    bench.world.quota.insert(
        lucky,
        standing(Some((cm_proto::TeamQuotaWindow::FiveHour, 3600)), None, 100),
    );
    assert!(plan(&mut bench.board, &bench.world).starts.is_empty());
    let waiting = bench
        .board
        .get("t0pin")
        .unwrap()
        .job
        .waiting
        .clone()
        .unwrap();
    assert_eq!(waiting.reason, TeamWaitReason::WorkerResting);
    assert_eq!(waiting.rest, Some(cm_proto::TeamRestReason::Quota));
    assert_eq!(waiting.window, Some(cm_proto::TeamQuotaWindow::FiveHour));
    assert_eq!(waiting.until, Timestamp::from_second(3600).ok());
}

#[test]
fn when_no_one_has_room_the_work_waits_for_the_first_back() {
    let mut bench = bench();
    let (leader, lucky, other) = (bench.leader, bench.lucky, bench.other);
    bench
        .board
        .insert(entry("t0pin", leader, lucky, TeamJobState::Queued));
    bench.world.quota.insert(
        lucky,
        standing(Some((cm_proto::TeamQuotaWindow::Weekly, WEEK)), None, 100),
    );
    bench.world.quota.insert(
        other,
        standing(
            Some((cm_proto::TeamQuotaWindow::Weekly, WEEK / 2)),
            None,
            100,
        ),
    );
    assert!(plan(&mut bench.board, &bench.world).starts.is_empty());
    let waiting = bench
        .board
        .get("t0pin")
        .unwrap()
        .job
        .waiting
        .clone()
        .unwrap();
    assert_eq!(waiting.reason, TeamWaitReason::WorkerResting);
    assert_eq!(
        waiting.until,
        Timestamp::from_second(WEEK / 2).ok(),
        "Other is back first"
    );
    assert_eq!(waiting.window, Some(cm_proto::TeamQuotaWindow::Weekly));
}

#[test]
fn a_nearly_full_account_takes_no_new_work_but_goes_on_with_its_own() {
    let mut bench = bench();
    let (leader, lucky, other) = (bench.leader, bench.lucky, bench.other);
    bench.world.leaders.get_mut(&leader).unwrap().helpers = vec![lucky];
    bench.world.quota.insert(
        lucky,
        standing(None, Some((cm_proto::TeamQuotaWindow::FiveHour, 3600)), 93),
    );
    queued(&mut bench.board, "t0new", leader, TeamPriority::Normal, 1);
    assert!(plan(&mut bench.board, &bench.world).starts.is_empty());
    let waiting = bench
        .board
        .get("t0new")
        .unwrap()
        .job
        .waiting
        .clone()
        .unwrap();
    assert_eq!(
        (waiting.reason, waiting.rest, waiting.window),
        (
            TeamWaitReason::WorkerResting,
            Some(cm_proto::TeamRestReason::Quota),
            Some(cm_proto::TeamQuotaWindow::FiveHour)
        )
    );

    let mut bench = self::bench();
    let (leader, lucky) = (bench.leader, bench.lucky);
    bench.world.quota.insert(
        lucky,
        standing(None, Some((cm_proto::TeamQuotaWindow::FiveHour, 3600)), 93),
    );
    bench.board.insert(entry(
        "t0own",
        leader,
        lucky,
        TeamJobState::ChangesRequested,
    ));
    let plan = plan(&mut bench.board, &bench.world);
    assert_eq!(started(&plan), [("t0own", &WorkerKey::Account(lucky))]);
    let _ = other;
}

#[test]
fn a_task_handed_by_name_to_an_account_past_a_limit_does_not_start_there() {
    let mut bench = bench();
    let (leader, lucky) = (bench.leader, bench.lucky);
    bench.world.leaders.get_mut(&leader).unwrap().helpers = vec![lucky];
    let mut handed = Entry::new_waiting("t0dlg".into(), leader, Timestamp::UNIX_EPOCH);
    handed.job.folder = REPO.into();
    handed.job.helper = Some(lucky);
    handed.is_handed_now = true;
    bench.board.insert(handed);
    bench.world.quota.insert(
        lucky,
        standing(Some((cm_proto::TeamQuotaWindow::FiveHour, 3600)), None, 100),
    );
    assert!(plan(&mut bench.board, &bench.world).starts.is_empty());
    assert_eq!(
        reason(&bench.board, "t0dlg"),
        Some(TeamWaitReason::WorkerResting)
    );
}

#[test]
fn the_account_with_more_usage_left_goes_first() {
    let mut bench = bench();
    let (leader, lucky, other) = (bench.leader, bench.lucky, bench.other);
    bench.world.quota.insert(lucky, standing(None, None, 80));
    bench.world.quota.insert(other, standing(None, None, 10));
    queued(&mut bench.board, "t0new", leader, TeamPriority::Normal, 1);
    let plan = plan(&mut bench.board, &bench.world);
    assert_eq!(started(&plan), [("t0new", &WorkerKey::Account(other))]);
}

#[test]
fn a_task_handed_over_by_the_person_goes_to_someone_else() {
    let mut bench = bench();
    let (leader, lucky, other) = (bench.leader, bench.lucky, bench.other);
    let mut left = entry("t0re", leader, lucky, TeamJobState::Queued);
    left.job.helper = None;
    left.job.helper_name = "Lucky".into();
    left.job.eligibility = TeamEligibility {
        accounts: vec![lucky],
        ..TeamEligibility::default()
    };
    left.avoid = Some(WorkerKey::Account(lucky));
    bench.board.insert(left);
    let plan = plan(&mut bench.board, &bench.world);
    assert_eq!(started(&plan), [("t0re", &WorkerKey::Account(other))]);
    let planned = &plan.starts[0];
    assert!(!planned.is_fresh);
    let handover = planned.handover.as_ref().unwrap();
    assert_eq!(handover.cause, None);
    assert_eq!(handover.from.name, "Lucky");
}
