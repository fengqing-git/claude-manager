//! Scheduling tasks of a team's roles, without a daemon: who takes a task, in which order, how
//! many at once, and who it goes to when its member cannot go on.

use cm_model::InstanceId;
use cm_proto::{
    HostAgentKind, TeamHandoverCause, TeamJobPlace, TeamJobState, TeamPriority, TeamQuotaWindow,
    TeamWaitReason,
};
use jiff::Timestamp;

use super::super::super::board::tests::entry;
use super::super::super::board::{Board, Entry};
use super::super::super::limits::Limit;
use super::super::health::Connections;
use super::super::plan::{Account, AgentSlot, Plan, WorkerKey, World, plan};
use super::*;

#[path = "roles_git_tests.rs"]
mod git;
#[path = "roles_leave_tests.rs"]
mod leave;
#[path = "roles_pass_tests.rs"]
mod pass;
#[path = "roles_urgent_tests.rs"]
mod urgent;

const TEAM: &str = "g00001";
const REPO: &str = "/Users/me/repo";

struct Bench {
    board: Board,
    world: World,
    lead: InstanceId,
    work: InstanceId,
    home: InstanceId,
    lab: InstanceId,
}

fn account(name: &str) -> Account {
    Account {
        name: name.into(),
        slug: name.to_lowercase(),
        limit: Limit::Open,
        sub_sessions: 0,
        is_sign_in_ended: false,
        connections: Connections::default(),
        capacity: None,
    }
}

fn member(key: &WorkerKey, name: &str, concurrency: usize) -> MemberSlot {
    MemberSlot {
        key: key.clone(),
        name: name.into(),
        concurrency,
        model: None,
    }
}

/// Work, Home and Lab are accounts; the team has 程式設計 (`coding`) and 運維 (`operations`)
/// roles, members set by each test.
fn bench() -> Bench {
    let (lead, work, home, lab) = (
        InstanceId::generate(),
        InstanceId::generate(),
        InstanceId::generate(),
        InstanceId::generate(),
    );
    let mut world = World::default();
    for (id, name) in [(lead, "Lead"), (work, "Work"), (home, "Home"), (lab, "Lab")] {
        world.accounts.insert(id, account(name));
    }
    let team = TeamView {
        factory_running: true,
        roles: [
            ("coding".to_owned(), role(Vec::new())),
            ("operations".to_owned(), role(Vec::new())),
        ]
        .into(),
        starts_left: 100,
        // The lead account is the team's 監工: git for agents runs there while it can.
        accounts: vec![lead],
        policy: cm_proto::TeamDispatchPolicy::default(),
        budget_until: None,
    };
    world.teams.insert(TEAM.into(), team);
    Bench {
        board: Board::default(),
        world,
        lead,
        work,
        home,
        lab,
    }
}

fn role(members: Vec<MemberSlot>) -> RoleView {
    RoleView {
        members,
        five_hour_switches: false,
        failures_switch: true,
        failures_before_switch: 3,
        model: None,
    }
}

impl Bench {
    fn set_members(&mut self, role_id: &str, members: &[(InstanceId, &str, usize)]) {
        let slots = members
            .iter()
            .map(|(id, name, concurrency)| member(&WorkerKey::Account(*id), name, *concurrency))
            .collect();
        self.role_mut(role_id).members = slots;
    }

    fn role_mut(&mut self, role_id: &str) -> &mut RoleView {
        self.world
            .teams
            .get_mut(TEAM)
            .unwrap()
            .roles
            .get_mut(role_id)
            .unwrap()
    }

    /// A task of `role` waiting for its first start, `age` seconds after the epoch.
    fn queued(&mut self, id: &str, role: &str, age: i64) {
        let mut entry = Entry::new_waiting(id.into(), self.lead, Timestamp::UNIX_EPOCH);
        entry.job.rank = age * 1024;
        entry.job.folder = REPO.into();
        entry.job.title = id.into();
        entry.job.place = Some(place(role));
        self.board.insert(entry);
    }

    /// A task of `role` that `worker` worked on and that waits to go on (its conversation is
    /// `s`).
    fn worked(&mut self, id: &str, role: &str, worker: InstanceId, name: &str) {
        let mut entry = entry(id, self.lead, worker, TeamJobState::Queued);
        entry.job.place = Some(place(role));
        entry.job.helper_name = name.into();
        self.board.insert(entry);
    }

    fn running(&mut self, id: &str, role: &str, worker: InstanceId) {
        let mut entry = entry(id, self.lead, worker, TeamJobState::Working);
        entry.job.place = Some(place(role));
        self.board.insert(entry);
    }

    fn plan(&mut self) -> Plan {
        plan(&mut self.board, &self.world)
    }

    fn waiting(&self, id: &str) -> cm_proto::TeamWaiting {
        self.board
            .get(id)
            .and_then(|entry| entry.job.waiting.clone())
            .unwrap_or_else(|| panic!("{id} says why it waits"))
    }
}

fn place(role: &str) -> TeamJobPlace {
    TeamJobPlace {
        team: TEAM.into(),
        role: Some(role.into()),
        goal: None,
        progress: None,
        handovers: 0,
        is_legacy: false,
        work: None,
        placement: None,
        flow: cm_proto::TeamJobFlow::default(),
    }
}

fn started(plan: &Plan) -> Vec<(&str, &WorkerKey)> {
    plan.starts
        .iter()
        .map(|planned| (planned.job.as_str(), &planned.worker))
        .collect()
}

fn standing(
    limited: Option<(TeamQuotaWindow, i64)>,
    nearly_full: Option<(TeamQuotaWindow, i64)>,
    used: u8,
) -> super::super::super::quota::Standing {
    let at = |seconds: i64| Timestamp::from_second(seconds).unwrap();
    super::super::super::quota::Standing {
        windows: vec![cm_proto::TeamQuotaReading {
            window: TeamQuotaWindow::FiveHour,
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

/// The repository's shared folder, with `accounts`.
fn folder(accounts: &[InstanceId]) -> cm_store::FolderRecord {
    cm_store::FolderRecord {
        folder: cm_model::Folder {
            id: cm_model::FolderId::generate(),
            path: REPO.into(),
            identity: cm_model::FolderIdentity {
                file_id: 1,
                birth_ns: 1,
            },
            created_at: Timestamp::UNIX_EPOCH,
        },
        instances: accounts.to_vec(),
        read_only: Vec::new(),
    }
}

/// The acceptance case of `docs/role-teams.md`〈各部分的驗收〉: each assignment has its own
/// concurrency, and the account's own limit caps them together.
#[test]
fn each_assignment_runs_its_own_number_and_the_account_limit_caps_them_all() {
    let mut bench = bench();
    let work = bench.work;
    bench.set_members("coding", &[(work, "Work", 3)]);
    bench.set_members("operations", &[(work, "Work", 1)]);
    for (index, id) in ["t0c01", "t0c02", "t0c03", "t0c04"].into_iter().enumerate() {
        bench.queued(id, "coding", i64::try_from(index).unwrap());
    }
    bench.queued("t0ops", "operations", 10);
    let plan = bench.plan();
    let mut ids: Vec<&str> = started(&plan).into_iter().map(|(id, _)| id).collect();
    ids.sort_unstable();
    assert_eq!(ids, ["t0c01", "t0c02", "t0c03", "t0ops"]);
    assert!(
        plan.starts
            .iter()
            .all(|planned| planned.worker == WorkerKey::Account(work))
    );
    assert_eq!(bench.waiting("t0c04").reason, TeamWaitReason::WorkersBusy);

    // Work's own limit of 3 counts every task it works on, whatever the role.
    let mut bench = super::super::roles::tests::with_limit(3);
    let plan = bench.plan();
    assert_eq!(plan.starts.len(), 3, "{:?}", started(&plan));
    let waiting: Vec<&str> = ["t0c01", "t0c02", "t0c03", "t0c04", "t0ops"]
        .into_iter()
        .filter(|id| bench.board.get(id).unwrap().job.state == TeamJobState::Queued)
        .collect();
    assert_eq!(waiting.len(), 2);
}

/// The same four coding and one ops task, Work set to run at most `limit` at once.
fn with_limit(limit: usize) -> Bench {
    let mut bench = bench();
    let work = bench.work;
    bench.world.accounts.get_mut(&work).unwrap().limit = Limit::Total(limit);
    bench.set_members("coding", &[(work, "Work", 3)]);
    bench.set_members("operations", &[(work, "Work", 1)]);
    for (index, id) in ["t0c01", "t0c02", "t0c03", "t0c04"].into_iter().enumerate() {
        bench.queued(id, "coding", i64::try_from(index).unwrap());
    }
    bench.queued("t0ops", "operations", 10);
    bench
}

#[test]
fn the_account_limit_counts_old_tasks_and_sub_sessions_too() {
    let mut bench = with_limit(3);
    let work = bench.work;
    bench.world.accounts.get_mut(&work).unwrap().sub_sessions = 1;
    // An old task Work works on for its old main account.
    let mut old = entry("t0old", bench.lab, work, TeamJobState::Working);
    old.job.place = Some(TeamJobPlace {
        is_legacy: true,
        role: None,
        ..place("coding")
    });
    bench.board.insert(old);
    assert_eq!(bench.plan().starts.len(), 1);
}

#[test]
fn a_new_task_goes_to_the_member_running_fewest_then_most_usage_left_then_first() {
    let mut bench = bench();
    let (work, home, lab) = (bench.work, bench.home, bench.lab);
    bench.set_members(
        "coding",
        &[(work, "Work", 2), (home, "Home", 2), (lab, "Lab", 2)],
    );
    bench.running("t0run", "coding", work);
    // Home has used more than Lab: Lab goes first among the idle ones.
    bench.world.quota.insert(home, standing(None, None, 70));
    bench.world.quota.insert(lab, standing(None, None, 20));
    bench.queued("t0new", "coding", 1);
    assert_eq!(
        started(&bench.plan()),
        [("t0new", &WorkerKey::Account(lab))]
    );

    // Readings a few points apart do not reorder the members: Home is first again.
    let mut bench = super::super::roles::tests::bench();
    let (work, home, lab) = (bench.work, bench.home, bench.lab);
    bench.set_members(
        "coding",
        &[(work, "Work", 2), (home, "Home", 2), (lab, "Lab", 2)],
    );
    bench.running("t0run", "coding", work);
    bench.world.quota.insert(home, standing(None, None, 21));
    bench.world.quota.insert(lab, standing(None, None, 24));
    bench.queued("t0new", "coding", 1);
    assert_eq!(
        started(&bench.plan()),
        [("t0new", &WorkerKey::Account(home))]
    );
}

#[test]
fn a_task_goes_on_with_its_member_and_waits_for_it_when_it_is_busy() {
    let mut bench = bench();
    let (work, home) = (bench.work, bench.home);
    bench.set_members("coding", &[(work, "Work", 1), (home, "Home", 1)]);
    bench.running("t0run", "coding", work);
    bench.worked("t0mine", "coding", work, "Work");
    let plan = bench.plan();
    assert!(plan.starts.is_empty(), "Home does not take Work's task");
    assert_eq!(bench.waiting("t0mine").reason, TeamWaitReason::WorkersBusy);
}

#[test]
fn a_weekly_limit_hands_the_task_to_the_next_member_in_the_same_conversation() {
    let mut bench = bench();
    let (work, home, lab) = (bench.work, bench.home, bench.lab);
    // Lab comes first in the role, Home right after Work: the next after Work is Home.
    bench.set_members(
        "coding",
        &[(lab, "Lab", 1), (work, "Work", 1), (home, "Home", 1)],
    );
    bench.worked("t0wk", "coding", work, "Work");
    bench.world.quota.insert(
        work,
        standing(Some((TeamQuotaWindow::Weekly, WEEK)), None, 100),
    );
    let plan = bench.plan();
    assert_eq!(started(&plan), [("t0wk", &WorkerKey::Account(home))]);
    let planned = &plan.starts[0];
    assert!(
        !planned.is_fresh,
        "account to account: the same conversation"
    );
    let handover = planned.handover.as_ref().unwrap();
    assert_eq!(handover.from.helper, Some(work));
    assert_eq!(handover.cause, Some(TeamHandoverCause::WeeklyLimit));
}

#[test]
fn the_next_member_goes_round_to_the_start_of_the_role() {
    let mut bench = bench();
    let (work, home, lab) = (bench.work, bench.home, bench.lab);
    bench.set_members(
        "coding",
        &[(lab, "Lab", 1), (home, "Home", 1), (work, "Work", 1)],
    );
    bench.worked("t0wk", "coding", work, "Work");
    bench.world.quota.insert(
        work,
        standing(Some((TeamQuotaWindow::Weekly, WEEK)), None, 100),
    );
    // Lab, the first, is busy: the one after it in order takes it.
    bench.running("t0lab", "coding", lab);
    assert_eq!(
        started(&bench.plan()),
        [("t0wk", &WorkerKey::Account(home))]
    );
}

#[test]
fn a_five_hour_limit_waits_for_the_member_unless_the_role_switches() {
    let mut bench = bench();
    let (work, home) = (bench.work, bench.home);
    bench.set_members("coding", &[(work, "Work", 1), (home, "Home", 1)]);
    bench.worked("t0fh", "coding", work, "Work");
    bench.world.quota.insert(
        work,
        standing(Some((TeamQuotaWindow::FiveHour, 3600)), None, 100),
    );
    assert!(bench.plan().starts.is_empty());
    let waiting = bench.waiting("t0fh");
    assert_eq!(waiting.reason, TeamWaitReason::WorkerResting);
    assert_eq!(waiting.until, Some(Timestamp::from_second(3600).unwrap()));
    assert_eq!(waiting.window, Some(TeamQuotaWindow::FiveHour));
    let worker = waiting.worker.expect("waits for Work");
    assert_eq!(worker.name, "Work");
    assert_eq!(worker.worker, cm_proto::TeamMemberRef::Account(work));

    bench.role_mut("coding").five_hour_switches = true;
    let plan = bench.plan();
    assert_eq!(started(&plan), [("t0fh", &WorkerKey::Account(home))]);
    assert_eq!(
        plan.starts[0].handover.as_ref().unwrap().cause,
        Some(TeamHandoverCause::FiveHourLimit)
    );
}

#[test]
fn a_held_removed_or_signed_out_member_hands_its_waiting_tasks_on_at_once() {
    for cause in [
        TeamHandoverCause::MemberHeld,
        TeamHandoverCause::MemberRemoved,
        TeamHandoverCause::SignInEnded,
    ] {
        let mut bench = bench();
        let (work, home) = (bench.work, bench.home);
        bench.set_members("coding", &[(work, "Work", 1), (home, "Home", 1)]);
        bench.worked("t0go", "coding", work, "Work");
        match cause {
            TeamHandoverCause::MemberHeld => {
                bench.world.held.insert(WorkerKey::Account(work));
            }
            TeamHandoverCause::MemberRemoved => {
                bench.set_members("coding", &[(home, "Home", 1)]);
            }
            _ => {
                bench
                    .world
                    .accounts
                    .get_mut(&work)
                    .unwrap()
                    .is_sign_in_ended = true
            }
        }
        let plan = bench.plan();
        assert_eq!(
            started(&plan),
            [("t0go", &WorkerKey::Account(home))],
            "{cause:?}"
        );
        assert_eq!(plan.starts[0].handover.as_ref().unwrap().cause, Some(cause));
        // A held member takes no new task either.
        if cause == TeamHandoverCause::MemberHeld {
            bench.queued("t0new", "coding", 9);
            bench.board.get_mut("t0go").unwrap().job.state = TeamJobState::Working;
            assert!(bench.plan().starts.is_empty());
            let waiting = bench.waiting("t0new");
            assert_eq!(waiting.reason, TeamWaitReason::WorkersBusy);
        }
    }
}

#[test]
fn nobody_free_says_whom_the_task_waits_for_and_until_when() {
    let mut bench = bench();
    let (work, home) = (bench.work, bench.home);
    bench.set_members("coding", &[(work, "Work", 1), (home, "Home", 1)]);
    bench.queued("t0new", "coding", 1);
    bench.world.quota.insert(
        work,
        standing(Some((TeamQuotaWindow::FiveHour, 7200)), None, 100),
    );
    bench.world.quota.insert(
        home,
        standing(Some((TeamQuotaWindow::Weekly, WEEK)), None, 100),
    );
    assert!(bench.plan().starts.is_empty());
    let waiting = bench.waiting("t0new");
    assert_eq!(waiting.reason, TeamWaitReason::WorkerResting);
    assert_eq!(waiting.until, Some(Timestamp::from_second(7200).unwrap()));
    assert_eq!(waiting.worker.unwrap().name, "Work");

    // Only paused members: it waits for them, never fails, and says whom to resume.
    let mut bench = super::super::roles::tests::bench();
    let work = bench.work;
    bench.set_members("coding", &[(work, "Work", 1)]);
    bench.world.held.insert(WorkerKey::Account(work));
    bench.queued("t0new", "coding", 1);
    bench.plan();
    let waiting = bench.waiting("t0new");
    assert_eq!(waiting.reason, TeamWaitReason::WorkerResting);
    assert_eq!(waiting.rest, Some(TeamRestReason::Held));
    assert_eq!(waiting.until, None);
    assert_eq!(waiting.worker.unwrap().name, "Work");
    assert_eq!(
        bench.board.get("t0new").unwrap().job.state,
        TeamJobState::Queued,
        "it does not fail"
    );

    // A role with nobody in it: routed again after a while (`docs/team-dispatch.md`).
    let mut bench = super::super::roles::tests::bench();
    bench.queued("t0none", "coding", 1);
    bench.plan();
    let waiting = bench.waiting("t0none");
    assert_eq!(waiting.reason, TeamWaitReason::RoleEmpty);
    assert_eq!(
        waiting.until,
        Some(bench.world.now + jiff::SignedDuration::from_mins(10))
    );
}

#[test]
fn a_weekly_limit_with_nobody_else_waits_for_the_member_until_it_resets() {
    let mut bench = bench();
    let work = bench.work;
    bench.set_members("coding", &[(work, "Work", 1)]);
    bench.worked("t0wk", "coding", work, "Work");
    bench.world.quota.insert(
        work,
        standing(Some((TeamQuotaWindow::Weekly, WEEK)), None, 100),
    );
    assert!(bench.plan().starts.is_empty());
    let waiting = bench.waiting("t0wk");
    assert_eq!(waiting.reason, TeamWaitReason::WorkerResting);
    assert_eq!(waiting.until, Some(Timestamp::from_second(WEEK).unwrap()));
    assert_eq!(waiting.worker.unwrap().name, "Work");
}

#[test]
fn from_an_account_to_an_agent_the_task_starts_over_with_its_pack() {
    let mut bench = bench();
    let work = bench.work;
    let codex = WorkerKey::Agent("a0001".into());
    bench.world.agents.insert(
        "a0001".into(),
        AgentSlot {
            id: "a0001".into(),
            name: "Codex".into(),
            kind: HostAgentKind::Codex,
            model: None,
            effort: None,
            concurrency: 2,
            is_available: true,
        },
    );
    bench.role_mut("coding").members = vec![
        member(&WorkerKey::Account(work), "Work", 1),
        member(&codex, "Codex", 1),
    ];
    // Git in the lead's Linux makes Codex's worktree: the lead can change the folder.
    bench.world.folders = vec![folder(&[bench.lead])];
    bench.worked("t0wk", "coding", work, "Work");
    bench.world.quota.insert(
        work,
        standing(Some((TeamQuotaWindow::Weekly, WEEK)), None, 100),
    );
    let plan = bench.plan();
    assert_eq!(started(&plan), [("t0wk", &codex)]);
    assert!(
        plan.starts[0].is_fresh,
        "an agent cannot take up Work's conversation"
    );
    assert!(plan.starts[0].handover.is_some());
    assert_eq!(plan.starts[0].name, "Codex");
}

#[test]
fn a_task_moved_off_a_member_skips_those_that_failed_on_it() {
    let mut bench = bench();
    let (work, home, lab) = (bench.work, bench.home, bench.lab);
    bench.set_members(
        "coding",
        &[(work, "Work", 1), (home, "Home", 1), (lab, "Lab", 1)],
    );
    bench.worked("t0f", "coding", home, "Home");
    let entry = bench.board.get_mut("t0f").unwrap();
    entry.avoid = Some(WorkerKey::Account(home));
    entry.avoid_cause = Some(TeamHandoverCause::Failures);
    entry.failed_members = [WorkerKey::Account(work), WorkerKey::Account(home)].into();
    let plan = bench.plan();
    assert_eq!(started(&plan), [("t0f", &WorkerKey::Account(lab))]);
    assert_eq!(
        plan.starts[0].handover.as_ref().unwrap().cause,
        Some(TeamHandoverCause::Failures)
    );
}

#[test]
fn a_team_starts_at_most_its_number_a_minute_and_waits_while_its_factory_is_off() {
    let mut bench = bench();
    let work = bench.work;
    bench.set_members("coding", &[(work, "Work", 5)]);
    for (index, id) in ["t0a", "t0b", "t0c"].into_iter().enumerate() {
        bench.queued(id, "coding", i64::try_from(index).unwrap());
    }
    bench.world.teams.get_mut(TEAM).unwrap().starts_left = 2;
    assert_eq!(bench.plan().starts.len(), 2);
    assert_eq!(bench.waiting("t0c").reason, TeamWaitReason::RateLimited);

    let mut bench = super::super::roles::tests::bench();
    let work = bench.work;
    bench.set_members("coding", &[(work, "Work", 5)]);
    bench.queued("t0a", "coding", 1);
    bench.world.teams.get_mut(TEAM).unwrap().factory_running = false;
    assert!(bench.plan().starts.is_empty());
    assert_eq!(bench.waiting("t0a").reason, TeamWaitReason::FactoryPaused);
}

#[test]
fn teams_and_old_queues_take_turns() {
    // An old task of Lab's own queue and a team task both start.
    let mut bench = bench();
    let (work, home, lab) = (bench.work, bench.home, bench.lab);
    bench.set_members("coding", &[(work, "Work", 1)]);
    bench.queued("t0team", "coding", 1);
    bench.world.leaders.insert(
        lab,
        super::super::plan::Leader {
            is_on: true,
            factory_running: true,
            helpers: vec![home],
            agents: Vec::new(),
            caps: super::super::super::board::tests::FIXED,
            sub_sessions: 0,
            starts_left: 10,
        },
    );
    bench.world.folders = vec![folder(&[lab, home])];
    let mut old = Entry::new_waiting("t0old".into(), lab, Timestamp::UNIX_EPOCH);
    old.job.folder = REPO.into();
    old.job.place = Some(TeamJobPlace {
        is_legacy: true,
        role: None,
        ..place("coding")
    });
    old.job.priority = TeamPriority::Normal;
    bench.board.insert(old);
    let plan = bench.plan();
    let mut ids: Vec<(&str, &WorkerKey)> = started(&plan);
    ids.sort();
    assert_eq!(
        ids,
        [
            ("t0old", &WorkerKey::Account(home)),
            ("t0team", &WorkerKey::Account(work))
        ]
    );
}

#[test]
fn an_agent_takes_nothing_where_the_lead_cannot_change_the_folder() {
    let mut bench = bench();
    bench.world.agents.insert(
        "a0001".into(),
        AgentSlot {
            id: "a0001".into(),
            name: "Codex".into(),
            kind: HostAgentKind::Codex,
            model: None,
            effort: None,
            concurrency: 2,
            is_available: true,
        },
    );
    bench.role_mut("coding").members = vec![member(&WorkerKey::Agent("a0001".into()), "Codex", 1)];
    let mut read_only = folder(&[bench.lead]);
    read_only.read_only = vec![bench.lead];
    bench.world.folders = vec![read_only];
    bench.queued("t0new", "coding", 1);
    assert!(bench.plan().starts.is_empty());
    assert_eq!(
        bench.waiting("t0new").reason,
        TeamWaitReason::WorkerUnavailable
    );
}
