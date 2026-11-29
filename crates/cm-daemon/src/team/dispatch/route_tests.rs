//! The fallback chain without a daemon (`docs/team-dispatch.md`〈遞補〉、〈建議卡怎麼選〉): a
//! team with every preset role and no members, the accounts Zed (監工), Opus and Sonnet, and
//! Codex and Gemini on this computer; each test gives the roles their members.
#![cfg(unix)]

use cm_model::InstanceId;
use cm_proto::{
    CostPreference, HostAgentKind, ProfileClass, TaskSize, Team as RoleTeam, TeamDispatchPolicy,
    TeamEligibility, TeamFallbackStep, TeamJobPlace, TeamMember, TeamMemberRef, TeamPlacement,
    TeamProfileCustom, TeamRisk, TeamRole, TeamRolePreset, TeamSuggestionAction, TeamWork,
    TeamWorkerProfile, WorkKind, WorkerEngine,
};
use jiff::Timestamp;

use super::profile::Profiles;
use super::route::Chain;
use super::{RouteAsk, Routed};
use crate::team::board::{Board, Entry};
use crate::team::limits::Limit;
use crate::team::scheduler::health::Connections;
use crate::team::scheduler::plan::{Account, AgentSlot, WorkerKey, World};
use crate::team::scheduler::roles::{Tally, TeamView};
use crate::teams::profiles::{WorkerFacts, effective, engine_of};

pub(in crate::team) const TEAM: &str = "gdsp01";
pub(in crate::team) const CODEX: &str = "a0cdx";
pub(in crate::team) const GEMINI: &str = "a0gem";
pub(in crate::team) const REPO: &str = "/Users/me/repo";

pub(in crate::team) struct Lab {
    pub(in crate::team) team: RoleTeam,
    pub(in crate::team) world: World,
    pub(in crate::team) board: Board,
    pub(in crate::team) lead: InstanceId,
    pub(in crate::team) opus: InstanceId,
    pub(in crate::team) sonnet: InstanceId,
    pub(in crate::team) listed: Vec<TeamWorkerProfile>,
}

pub(in crate::team) fn codex() -> WorkerKey {
    WorkerKey::Agent(CODEX.into())
}

pub(in crate::team) fn gemini() -> WorkerKey {
    WorkerKey::Agent(GEMINI.into())
}

fn preset_role(preset: TeamRolePreset) -> TeamRole {
    TeamRole {
        id: preset.id().into(),
        preset: Some(preset),
        name: None,
        duty: None,
        avatar: preset.default_avatar(),
        model: None,
        effort: None,
        rules: cm_proto::TeamRoleRules::default(),
        kinds: preset.default_kinds().to_vec(),
        has_own_kinds: false,
        members: Vec::new(),
    }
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

fn agent(id: &str, name: &str, kind: HostAgentKind) -> AgentSlot {
    AgentSlot {
        id: id.into(),
        name: name.into(),
        kind,
        model: None,
        effort: None,
        concurrency: 2,
        is_available: true,
    }
}

pub(in crate::team) fn lab() -> Lab {
    let (lead, opus, sonnet) = (
        InstanceId::generate(),
        InstanceId::generate(),
        InstanceId::generate(),
    );
    let mut team = RoleTeam {
        id: TEAM.into(),
        name: Some("Editor".into()),
        from_account: None,
        folders: vec![REPO.into()],
        rules: cm_proto::TeamRules::default(),
        factory_running: true,
        roles: TeamRolePreset::ALL.into_iter().map(preset_role).collect(),
        dispatch: TeamDispatchPolicy::default(),
        created_at: Timestamp::UNIX_EPOCH,
        updated_at: Timestamp::UNIX_EPOCH,
    };
    team.roles[0]
        .members
        .push(team_member(&WorkerKey::Account(lead), "Zed", 1));
    let mut world = World {
        now: Timestamp::from_second(2_000_000_000).unwrap(),
        ..World::default()
    };
    for (id, name) in [(lead, "Zed"), (opus, "Opus"), (sonnet, "Sonnet")] {
        world.accounts.insert(id, account(name));
    }
    for slot in [
        agent(CODEX, "Codex", HostAgentKind::Codex),
        agent(GEMINI, "Gemini", HostAgentKind::Gemini),
    ] {
        world.agents.insert(slot.id.clone(), slot);
    }
    world.folders = vec![folder(&[lead])];
    let facts = [
        (TeamMemberRef::Account(lead), "Zed", WorkerEngine::Claude),
        (TeamMemberRef::Account(opus), "Opus", WorkerEngine::Claude),
        (
            TeamMemberRef::Account(sonnet),
            "Sonnet",
            WorkerEngine::Claude,
        ),
        (
            TeamMemberRef::Agent(CODEX.into()),
            "Codex",
            engine_of(HostAgentKind::Codex),
        ),
        (
            TeamMemberRef::Agent(GEMINI.into()),
            "Gemini",
            engine_of(HostAgentKind::Gemini),
        ),
    ];
    let listed: Vec<TeamWorkerProfile> = facts
        .into_iter()
        .map(|(worker, name, engine)| {
            effective(
                &WorkerFacts {
                    worker,
                    name: name.into(),
                    engine,
                    model: None,
                    builds_on_host: false,
                },
                None,
                None,
            )
        })
        .collect();
    world.profiles = Profiles::of(&listed, |_| None);
    let mut lab = Lab {
        team,
        world,
        board: Board::default(),
        lead,
        opus,
        sonnet,
        listed,
    };
    lab.refresh();
    lab
}

pub(in crate::team) fn folder(accounts: &[InstanceId]) -> cm_store::FolderRecord {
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

fn team_member(worker: &WorkerKey, name: &str, concurrency: u32) -> TeamMember {
    TeamMember {
        worker: worker.into(),
        name: name.into(),
        concurrency,
        running: 0,
        model: None,
        effort: None,
    }
}

impl Lab {
    pub(in crate::team) fn name(&self, worker: &WorkerKey) -> String {
        match worker {
            WorkerKey::Account(account) => self.world.accounts[account].name.clone(),
            WorkerKey::Agent(agent) => self.world.agents[agent].name.clone(),
        }
    }

    pub(in crate::team) fn role_mut(&mut self, role: &str) -> &mut TeamRole {
        self.team
            .roles
            .iter_mut()
            .find(|found| found.id == role)
            .unwrap()
    }

    /// Adds `worker` last to `role`, running `model` there when given.
    pub(in crate::team) fn add(&mut self, role: &str, worker: &WorkerKey, model: Option<&str>) {
        let name = self.name(worker);
        let mut member = team_member(worker, &name, 1);
        member.model = model.map(str::to_owned);
        self.role_mut(role).members.push(member);
        self.refresh();
    }

    /// Sets the kinds `role` covers, as the person would.
    pub(in crate::team) fn kinds(&mut self, role: &str, kinds: &[WorkKind]) {
        let found = self.role_mut(role);
        found.kinds = kinds.to_vec();
        found.has_own_kinds = true;
        self.refresh();
    }

    /// The scheduler's view again, after the team changed.
    pub(in crate::team) fn refresh(&mut self) {
        let mut view = TeamView::of(&self.team);
        view.starts_left = 100;
        self.world.teams.insert(TEAM.into(), view);
    }

    pub(in crate::team) fn set_profile(
        &mut self,
        worker: &WorkerKey,
        strengths: &[WorkKind],
        cost: Option<cm_proto::CostTier>,
    ) {
        let engine = match worker {
            WorkerKey::Account(_) => WorkerEngine::Claude,
            WorkerKey::Agent(agent) => engine_of(self.world.agents[agent].kind),
        };
        self.world.profiles.set(
            worker,
            engine,
            TeamProfileCustom {
                strengths: Some(strengths.to_vec()),
                cost,
            },
        );
        for profile in &mut self.listed {
            if WorkerKey::from(&profile.worker) == *worker {
                profile.strengths = strengths.to_vec();
                if let Some(cost) = cost {
                    profile.cost = cost;
                }
            }
        }
    }

    /// Lets the account `worker` build and test on this computer (`buildPlace: host`).
    pub(in crate::team) fn host_builds(&mut self, worker: &WorkerKey) {
        self.world.profiles.set_host_builds(worker);
        let here = crate::teams::profiles::this_platform();
        for profile in &mut self.listed {
            if WorkerKey::from(&profile.worker) == *worker && !profile.platforms.contains(&here) {
                profile.platforms.push(here);
            }
        }
    }

    /// Gives `worker` a record of `tasks` tasks of `kind` on `class` today, `first_pass` of
    /// them accepted at once and the others failed.
    pub(in crate::team) fn record(
        &mut self,
        worker: &WorkerKey,
        class: ProfileClass,
        kind: WorkKind,
        tasks: u32,
        first_pass: u32,
    ) {
        self.record_days_ago(worker, class, kind, (tasks, first_pass), 0);
    }

    /// [`Lab::record`] of `(tasks, first_pass)` kept `days` days ago, as it weighs now.
    pub(in crate::team) fn record_days_ago(
        &mut self,
        worker: &WorkerKey,
        class: ProfileClass,
        kind: WorkKind,
        (tasks, first_pass): (u32, u32),
        days: i64,
    ) {
        let unit = cm_store::OUTCOME_UNIT;
        let kept = self.world.now - jiff::SignedDuration::from_hours(24 * days);
        let stored = cm_store::TeamOutcomeRecord {
            worker: match worker {
                WorkerKey::Account(account) => cm_store::TeamWorkerRecord::Account(*account),
                WorkerKey::Agent(agent) => cm_store::TeamWorkerRecord::Agent(agent.clone()),
            },
            class: crate::teams::convert::word(&class),
            kind: crate::teams::convert::word(&kind),
            tasks: i64::from(tasks) * unit,
            accepted: i64::from(first_pass) * unit,
            first_pass: i64::from(first_pass) * unit,
            rounds: i64::from(tasks) * unit,
            seconds: 0,
            count: tasks,
            decayed_at: kept,
            updated_at: kept,
        };
        let record = crate::teams::outcomes::Record::of(&stored, self.world.now);
        self.world
            .outcomes
            .insert(worker.clone(), class, kind, record);
    }

    pub(in crate::team) fn route(&self, ask: &RouteAsk<'_>) -> Result<Routed, String> {
        let tally = Tally::of(&self.board);
        Chain::new(&self.team, &self.world, &tally, &self.board, &self.listed).route(ask, None)
    }

    pub(in crate::team) fn route_again(&self, ask: &RouteAsk<'_>, from: &str) -> Routed {
        let tally = Tally::of(&self.board);
        Chain::new(&self.team, &self.world, &tally, &self.board, &self.listed)
            .route(ask, Some(from))
            .unwrap()
    }

    /// A task of `role` waiting on the board, with `work` and `placement`.
    pub(in crate::team) fn queued(
        &mut self,
        id: &str,
        role: &str,
        work: Option<TeamWork>,
        placement: Option<TeamPlacement>,
    ) {
        let mut entry = Entry::new_waiting(id.into(), self.lead, Timestamp::UNIX_EPOCH);
        entry.job.folder = REPO.into();
        entry.job.title = id.into();
        entry.job.rank = i64::from(u8::try_from(self.board.entries().count()).unwrap_or(0));
        entry.job.place = Some(TeamJobPlace {
            team: TEAM.into(),
            role: Some(role.into()),
            goal: None,
            progress: None,
            handovers: 0,
            is_legacy: false,
            work,
            placement,
            flow: cm_proto::TeamJobFlow::default(),
        });
        self.board.insert(entry);
    }
}

pub(in crate::team) fn work(kind: WorkKind) -> TeamWork {
    TeamWork {
        kind: Some(kind),
        ..TeamWork::default()
    }
}

pub(in crate::team) fn ask(work: Option<&TeamWork>) -> RouteAsk<'_> {
    RouteAsk {
        role: None,
        worker: None,
        work,
        risk: TeamRisk::Normal,
        eligibility: None,
        model: None,
        is_from_lead: false,
    }
}

fn placed(routed: Result<Routed, String>) -> TeamPlacement {
    match routed {
        Ok(Routed::Placed(placement)) => placement,
        other => panic!("not placed: {other:?}"),
    }
}

fn card(routed: Result<Routed, String>) -> (TeamPlacement, TeamSuggestionAction) {
    match routed {
        Ok(Routed::NeedsOwner { placement, ask }) => (placement, ask.action),
        other => panic!("no card: {other:?}"),
    }
}

#[test]
fn a_named_role_with_a_member_takes_it_and_one_without_routes_on_by_kind() {
    let mut lab = lab();
    lab.add("coding", &codex(), None);
    let algorithm = work(WorkKind::Algorithm);
    let named = |role| RouteAsk {
        role: Some(role),
        ..ask(Some(&algorithm))
    };
    let placement = placed(lab.route(&named("coding")));
    assert_eq!(placement.step, TeamFallbackStep::Named);
    assert_eq!(placement.role.as_deref(), Some("coding"));
    assert_eq!(placement.kind, Some(WorkKind::Algorithm));
    assert_eq!(placement.from_role, None);

    // 調研 has nobody: its kind decides, and the named role is kept as where it came from.
    let placement = placed(lab.route(&named("research")));
    assert_eq!(placement.step, TeamFallbackStep::Role);
    assert_eq!(placement.role.as_deref(), Some("coding"));
    assert_eq!(placement.from_role.as_deref(), Some("research"));

    // Without a kind, the named role's main kind: UI design, which coding covers as related.
    let placement = placed(lab.route(&RouteAsk {
        role: Some("ui_design"),
        ..ask(None)
    }));
    assert_eq!(placement.step, TeamFallbackStep::RelatedRole);
    assert_eq!(placement.role.as_deref(), Some("coding"));
    assert_eq!(placement.kind, Some(WorkKind::UiDesign));
    assert_eq!(placement.from_role.as_deref(), Some("ui_design"));

    for refused in ["lead", "nope"] {
        assert!(lab.route(&named(refused)).is_err(), "{refused}");
    }
    let error = lab.route(&ask(None)).unwrap_err();
    assert!(error.contains("give the task a kind"), "{error}");
}

#[test]
fn a_named_role_without_members_or_kinds_goes_straight_to_the_person() {
    let mut lab = lab();
    lab.add("coding", &codex(), None);
    lab.kinds("research", &[]);
    let (placement, action) = card(lab.route(&RouteAsk {
        role: Some("research"),
        ..ask(None)
    }));
    assert_eq!(placement.step, TeamFallbackStep::NeedsOwner);
    assert_eq!(placement.role.as_deref(), Some("research"));
    assert_eq!(placement.from_role.as_deref(), Some("research"));
    assert_eq!(placement.kind, None);
    let TeamSuggestionAction::AddMember { role, .. } = action else {
        panic!("{action:?}");
    };
    assert_eq!(role, "research");
}

#[test]
fn roles_covering_a_kind_tie_on_its_place_then_their_size_then_the_team_order() {
    let mut lab = lab();
    for role in ["docs", "testing", "debugging", "acceptance"] {
        lab.add(role, &WorkerKey::Account(lab.opus), None);
    }
    let testing = work(WorkKind::Testing);
    // Its place in the role's list: second in docs, first in testing.
    lab.kinds("docs", &[WorkKind::Docs, WorkKind::Testing]);
    lab.kinds("testing", &[WorkKind::Testing, WorkKind::Docs]);
    lab.kinds("debugging", &[WorkKind::Testing]);
    lab.kinds("acceptance", &[WorkKind::Testing]);
    // Debugging covers fewer kinds than testing; acceptance ties with it, later in the team.
    let placement = placed(lab.route(&ask(Some(&testing))));
    assert_eq!(placement.role.as_deref(), Some("debugging"));
    lab.kinds("debugging", &[WorkKind::Testing, WorkKind::Docs]);
    let placement = placed(lab.route(&ask(Some(&testing))));
    assert_eq!(placement.role.as_deref(), Some("acceptance"));
    lab.kinds("acceptance", &[WorkKind::Docs, WorkKind::Testing]);
    let placement = placed(lab.route(&ask(Some(&testing))));
    assert_eq!(
        placement.role.as_deref(),
        Some("testing"),
        "the first in the team of those ranking it first with two kinds"
    );
}

#[test]
fn related_roles_go_in_the_kinds_order() {
    let mut lab = lab();
    lab.kinds("coding", &[WorkKind::Chores]);
    lab.add("coding", &codex(), None);
    lab.kinds("operations", &[WorkKind::Systems]);
    lab.add("operations", &codex(), None);
    lab.kinds("architecture", &[WorkKind::Backend]);
    lab.add("architecture", &codex(), None);
    let algorithm = work(WorkKind::Algorithm);
    // Algorithm's related kinds: performance, backend, systems.
    let placement = placed(lab.route(&ask(Some(&algorithm))));
    assert_eq!(placement.step, TeamFallbackStep::RelatedRole);
    assert_eq!(placement.role.as_deref(), Some("architecture"));
    lab.kinds("debugging", &[WorkKind::Performance]);
    lab.add("debugging", &codex(), None);
    let placement = placed(lab.route(&ask(Some(&algorithm))));
    assert_eq!(placement.role.as_deref(), Some("debugging"));
}

#[test]
fn the_engine_a_task_asks_for_is_a_hard_condition() {
    let mut lab = lab();
    lab.add("coding", &WorkerKey::Account(lab.opus), None);
    let mut algorithm = work(WorkKind::Algorithm);
    algorithm.engine = Some(WorkerEngine::Codex);
    let (placement, action) = card(lab.route(&ask(Some(&algorithm))));
    assert_eq!(placement.role.as_deref(), Some("coding"));
    let TeamSuggestionAction::AddMember { role, worker } = action else {
        panic!("{action:?}");
    };
    assert_eq!((role.as_str(), worker.name.as_str()), ("coding", "Codex"));
    lab.add("coding", &codex(), None);
    let placement = placed(lab.route(&ask(Some(&algorithm))));
    assert_eq!(placement.role.as_deref(), Some("coding"));
    assert_eq!(placement.step, TeamFallbackStep::Role);

    // A named member must run the engine asked for, whatever else it can do.
    let opus = TeamMemberRef::Account(lab.opus);
    let error = lab
        .route(&RouteAsk {
            worker: Some(&opus),
            ..ask(Some(&algorithm))
        })
        .unwrap_err();
    assert!(error.contains("codex"), "{error}");
    let docs = work(WorkKind::Docs);
    let placement = placed(lab.route(&RouteAsk {
        worker: Some(&opus),
        ..ask(Some(&docs))
    }));
    assert_eq!(placement.step, TeamFallbackStep::Named);
    assert_eq!(placement.worker.unwrap().name, "Opus");
}

#[test]
fn borrowing_lends_only_a_free_member_able_to_do_it_that_its_role_does_not_need() {
    let mut lab = lab();
    // Nobody covers UI design or its related kind (frontend).
    lab.kinds("coding", &[WorkKind::Algorithm]);
    lab.add(
        "product",
        &WorkerKey::Account(lab.sonnet),
        Some("claude-sonnet-4-5"),
    );
    let design = work(WorkKind::UiDesign);
    // Sonnet cannot do UI design: nobody to lend.
    let (_, action) = card(lab.route(&ask(Some(&design))));
    assert!(
        matches!(action, TeamSuggestionAction::AddMember { .. }),
        "{action:?}"
    );

    lab.add("product", &WorkerKey::Account(lab.opus), None);
    let placement = placed(lab.route(&ask(Some(&design))));
    assert_eq!(placement.step, TeamFallbackStep::Borrowed);
    assert_eq!(placement.role.as_deref(), Some("product"));
    assert_eq!(placement.worker.as_ref().unwrap().name, "Opus");

    // Not while it is paused.
    lab.world.held.insert(WorkerKey::Account(lab.opus));
    assert!(matches!(
        lab.route(&ask(Some(&design))),
        Ok(Routed::NeedsOwner { .. })
    ));
    lab.world.held.clear();

    // Not while its role has a task of its own waiting that it could take.
    lab.queued("t0own", "product", None, None);
    assert!(matches!(
        lab.route(&ask(Some(&design))),
        Ok(Routed::NeedsOwner { .. })
    ));
    // One waiting on another task does not count.
    lab.queued("t0dep", "product", None, None);
    lab.board.get_mut("t0own").unwrap().job.depends_on = vec!["t0dep".into()];
    lab.board.get_mut("t0dep").unwrap().job.state = cm_proto::TeamJobState::Working;
    lab.board.get_mut("t0dep").unwrap().job.helper = Some(lab.sonnet);
    let placement = placed(lab.route(&ask(Some(&design))));
    assert_eq!(placement.worker.as_ref().unwrap().name, "Opus");

    // Not without room in its assignment.
    let mut busy = Entry::new_waiting("t0run".into(), lab.lead, Timestamp::UNIX_EPOCH);
    busy.job.state = cm_proto::TeamJobState::Working;
    busy.job.helper = Some(lab.opus);
    busy.job.place = lab.board.get("t0own").unwrap().job.place.clone();
    lab.board.insert(busy);
    assert!(matches!(
        lab.route(&ask(Some(&design))),
        Ok(Routed::NeedsOwner { .. })
    ));

    // Nor when the team does not allow it.
    lab.board = Board::default();
    lab.team.dispatch.allow_borrowing = false;
    assert!(matches!(
        lab.route(&ask(Some(&design))),
        Ok(Routed::NeedsOwner { .. })
    ));
}

#[test]
fn of_several_members_to_lend_the_best_score_goes_then_the_earlier_role() {
    let mut lab = lab();
    // Nobody covers chores or its related kinds (bulk, frontend, backend, docs).
    lab.kinds("coding", &[WorkKind::Algorithm]);
    lab.kinds("docs", &[]);
    let chores = work(WorkKind::Chores);
    lab.add("research", &WorkerKey::Account(lab.opus), None);
    lab.set_profile(
        &WorkerKey::Account(lab.opus),
        &[WorkKind::Chores],
        Some(cm_proto::CostTier::Low),
    );
    lab.add("product", &gemini(), None);
    // The same score: 調研 comes before 產品規劃 in the team.
    let placement = placed(lab.route(&ask(Some(&chores))));
    assert_eq!(placement.worker.as_ref().unwrap().name, "Opus");
    assert_eq!(placement.role.as_deref(), Some("research"));
    // Opus costs more now, and the team saves: Gemini's score wins.
    lab.set_profile(
        &WorkerKey::Account(lab.opus),
        &[WorkKind::Chores],
        Some(cm_proto::CostTier::High),
    );
    lab.team.dispatch.cost = CostPreference::Saving;
    let placement = placed(lab.route(&ask(Some(&chores))));
    assert_eq!(placement.worker.as_ref().unwrap().name, "Gemini");
    assert_eq!(placement.role.as_deref(), Some("product"));
}

#[test]
fn lead_does_it_itself_only_for_its_own_small_low_risk_short_work() {
    let mut lab = lab();
    let mut small = work(WorkKind::Docs);
    small.size = Some(TaskSize::Small);
    small.estimate_minutes = Some(5);
    fn from_lead(work: &TeamWork) -> RouteAsk<'_> {
        RouteAsk {
            risk: TeamRisk::Low,
            is_from_lead: true,
            ..ask(Some(work))
        }
    }
    let routed = lab.route(&from_lead(&small)).unwrap();
    let Routed::Lead(placement) = routed else {
        panic!("{routed:?}");
    };
    assert_eq!(placement.step, TeamFallbackStep::Lead);
    assert_eq!(placement.kind, Some(WorkKind::Docs));

    let waits =
        |lab: &Lab, ask: RouteAsk<'_>| matches!(lab.route(&ask), Ok(Routed::NeedsOwner { .. }));
    assert!(
        waits(
            &lab,
            RouteAsk {
                is_from_lead: false,
                ..from_lead(&small)
            }
        ),
        "only 監工's"
    );
    assert!(
        waits(
            &lab,
            RouteAsk {
                risk: TeamRisk::Normal,
                ..from_lead(&small)
            }
        ),
        "low risk said"
    );
    let mut medium = small.clone();
    medium.size = None;
    assert!(waits(&lab, from_lead(&medium)), "small");
    let mut long = small.clone();
    long.estimate_minutes = Some(11);
    assert!(waits(&lab, from_lead(&long)), "short enough");
    long.estimate_minutes = None;
    assert!(waits(&lab, from_lead(&long)), "an estimate given");
    lab.team.dispatch.lead_max_minutes = 30;
    long.estimate_minutes = Some(25);
    assert!(matches!(lab.route(&from_lead(&long)), Ok(Routed::Lead(_))));
    lab.team.dispatch.lead_does_small = false;
    assert!(waits(&lab, from_lead(&small)), "the team allows it");

    // Someone who can take it does.
    lab.team.dispatch.lead_does_small = true;
    lab.add("docs", &WorkerKey::Account(lab.sonnet), None);
    assert!(matches!(
        lab.route(&from_lead(&small)),
        Ok(Routed::Placed(_))
    ));
}

#[test]
fn the_card_adds_a_member_able_to_do_it_to_the_role_covering_the_kind() {
    let lab = lab();
    let algorithm = work(WorkKind::Algorithm);
    let (placement, action) = card(lab.route(&ask(Some(&algorithm))));
    assert_eq!(placement.step, TeamFallbackStep::NeedsOwner);
    assert_eq!(placement.role.as_deref(), Some("coding"));
    assert_eq!(
        action,
        TeamSuggestionAction::AddMember {
            role: "coding".into(),
            worker: cm_proto::TeamMemberName {
                worker: TeamMemberRef::Agent(CODEX.into()),
                name: "Codex".into(),
            },
        }
    );
    // Small chores under saving: the cheapest able one, Gemini.
    let mut lab = lab;
    lab.team.dispatch.cost = CostPreference::Saving;
    let mut chores = work(WorkKind::Chores);
    chores.size = Some(TaskSize::Small);
    let (_, action) = card(lab.route(&ask(Some(&chores))));
    let TeamSuggestionAction::AddMember { worker, .. } = action else {
        panic!("{action:?}");
    };
    assert_eq!(worker.name, "Gemini");
}

#[test]
fn the_card_adds_the_preset_role_back_when_the_team_has_none_for_the_kind() {
    let mut lab = lab();
    lab.team.roles.retain(|role| role.id != "ui_design");
    lab.refresh();
    let design = work(WorkKind::UiDesign);
    let (placement, action) = card(lab.route(&ask(Some(&design))));
    assert_eq!(
        placement.role.as_deref(),
        Some("ui_design"),
        "waits for the role to come"
    );
    let TeamSuggestionAction::AddRole { preset, worker } = action else {
        panic!("{action:?}");
    };
    assert_eq!(preset, TeamRolePreset::UiDesign);
    assert_eq!(
        worker.unwrap().name,
        "Opus",
        "strong at it, by name before Sonnet and Zed"
    );
}

#[test]
fn the_card_widens_a_role_with_members_when_the_person_took_the_kind_off_its_role() {
    let mut lab = lab();
    lab.kinds("ui_design", &[]);
    lab.add(
        "product",
        &WorkerKey::Account(lab.sonnet),
        Some("claude-sonnet-4-5"),
    );
    let design = work(WorkKind::UiDesign);
    let (placement, action) = card(lab.route(&ask(Some(&design))));
    assert_eq!(
        action,
        TeamSuggestionAction::AddKind {
            role: "product".into(),
            kind: WorkKind::UiDesign,
        },
        "frontend's role (coding) has nobody: the first role with members"
    );
    assert_eq!(placement.role.as_deref(), Some("product"));
    lab.add("coding", &gemini(), None);
    lab.kinds("coding", &[WorkKind::Frontend]);
    let mut asked = work(WorkKind::UiDesign);
    asked.engine = Some(WorkerEngine::Claude);
    let (_, action) = card(lab.route(&ask(Some(&asked))));
    assert_eq!(
        action,
        TeamSuggestionAction::AddKind {
            role: "coding".into(),
            kind: WorkKind::UiDesign,
        },
        "the role with members covering a related kind"
    );
}

#[test]
fn the_card_opens_the_lineup_when_nobody_here_runs_what_it_asks_for() {
    let mut lab = lab();
    lab.team
        .roles
        .iter_mut()
        .for_each(|role| role.members.clear());
    lab.kinds("ui_design", &[]);
    lab.refresh();
    let design = work(WorkKind::UiDesign);
    let (placement, action) = card(lab.route(&ask(Some(&design))));
    assert_eq!(
        action,
        TeamSuggestionAction::OpenLineup {
            role: Some("ui_design".into()),
        },
        "the team has no members at all"
    );
    assert_eq!(placement.role.as_deref(), Some("ui_design"));
    let mut other = work(WorkKind::Algorithm);
    other.engine = Some(WorkerEngine::Other);
    let (_, action) = card(lab.route(&ask(Some(&other))));
    assert_eq!(
        action,
        TeamSuggestionAction::OpenLineup {
            role: Some("coding".into()),
        }
    );
}

#[test]
fn the_card_allows_borrowing_when_it_is_off_and_a_member_elsewhere_could_do_it() {
    let mut lab = lab();
    lab.team.dispatch.allow_borrowing = false;
    // Nobody here is strong at testing by their own models; Sonnet in 文件撰寫 is.
    lab.kinds("debugging", &[]);
    lab.kinds("acceptance", &[]);
    lab.kinds("code_review", &[]);
    lab.add(
        "docs",
        &WorkerKey::Account(lab.sonnet),
        Some("claude-sonnet-4-5"),
    );
    let testing = work(WorkKind::Testing);
    let (placement, action) = card(lab.route(&ask(Some(&testing))));
    assert_eq!(action, TeamSuggestionAction::AllowBorrowing);
    assert_eq!(placement.role.as_deref(), Some("testing"));
    lab.team.dispatch.allow_borrowing = true;
    let placement = placed(lab.route(&ask(Some(&testing))));
    assert_eq!(placement.step, TeamFallbackStep::Borrowed);
    assert_eq!(placement.role.as_deref(), Some("docs"));
}

#[test]
fn a_task_routed_again_starts_from_its_kind_and_never_goes_to_the_lead() {
    let mut lab = lab();
    lab.add("coding", &codex(), None);
    let mut small = work(WorkKind::Docs);
    small.size = Some(TaskSize::Small);
    small.estimate_minutes = Some(3);
    let again = lab.route_again(
        &RouteAsk {
            risk: TeamRisk::Low,
            ..ask(Some(&small))
        },
        "docs",
    );
    let Routed::Placed(placement) = again else {
        panic!("{again:?}");
    };
    assert_eq!(
        placement.step,
        TeamFallbackStep::RelatedRole,
        "chores in coding"
    );
    assert_eq!(placement.from_role.as_deref(), Some("docs"));
    // No kind: the role's main kind.
    let again = lab.route_again(&ask(None), "operations");
    let Routed::Placed(placement) = again else {
        panic!("{again:?}");
    };
    assert_eq!(placement.kind, Some(WorkKind::Devops));
    assert_eq!(placement.role.as_deref(), Some("coding"));
}

#[test]
fn eligibility_in_another_role_keeps_only_its_members_and_the_kinds() {
    let mut lab = lab();
    lab.add("coding", &codex(), None);
    let eligibility = TeamEligibility {
        accounts: vec![lab.opus],
        agents: vec![CODEX.into()],
        kinds: Vec::new(),
    };
    let coding = lab
        .team
        .roles
        .iter()
        .find(|role| role.id == "coding")
        .unwrap();
    let kept = super::kinds::eligibility_in(&eligibility, coding);
    assert!(kept.accounts.is_empty());
    assert_eq!(kept.agents, [CODEX]);
    let only_opus = TeamEligibility {
        accounts: vec![lab.opus],
        ..TeamEligibility::default()
    };
    assert!(super::kinds::eligibility_in(&only_opus, coding).is_anyone());
    let opus_or_codex_kind = TeamEligibility {
        accounts: vec![lab.opus],
        kinds: vec![cm_proto::TeamWorkerKind::Codex],
        ..TeamEligibility::default()
    };
    let kept = super::kinds::eligibility_in(&opus_or_codex_kind, coding);
    assert_eq!(kept.kinds, [cm_proto::TeamWorkerKind::Codex]);
    // Routing by kind reads it so: Codex fits in coding.
    let algorithm = work(WorkKind::Algorithm);
    let placement = placed(lab.route(&RouteAsk {
        eligibility: Some(&only_opus),
        ..ask(Some(&algorithm))
    }));
    assert_eq!(placement.role.as_deref(), Some("coding"));
}

#[test]
fn profiles_follow_the_model_an_assignment_runs() {
    let lab = lab();
    let ability = |model: Option<&str>, asked: Option<&str>| {
        super::profile::ability(
            &lab.world,
            &WorkerKey::Account(lab.opus),
            model,
            None,
            asked,
        )
        .unwrap()
        .profile
        .class
    };
    assert_eq!(ability(None, None), ProfileClass::ClaudeOpus);
    assert_eq!(
        ability(None, Some("claude-haiku-4-5")),
        ProfileClass::ClaudeHaiku
    );
    assert_eq!(
        ability(Some("claude-sonnet-4-5"), Some("claude-haiku-4-5")),
        ProfileClass::ClaudeSonnet,
        "the assignment's model before the task's"
    );
    let codex = super::profile::ability(&lab.world, &codex(), None, Some("sonnet"), None).unwrap();
    assert_eq!(
        codex.profile.class,
        ProfileClass::Codex,
        "a role's model is Claude's"
    );
}

#[test]
fn a_member_lent_tasks_that_wait_for_it_is_not_lent_more_than_it_takes() {
    let mut lab = lab();
    lab.kinds("coding", &[WorkKind::Algorithm]);
    lab.add("product", &WorkerKey::Account(lab.opus), None);
    let design = work(WorkKind::UiDesign);
    let lent = placed(lab.route(&ask(Some(&design))));
    assert_eq!(lent.step, TeamFallbackStep::Borrowed);
    // The first one waits for Opus, who takes one at a time: the next is not lent to it.
    lab.queued("t0lent", "product", Some(design.clone()), Some(lent));
    assert!(matches!(
        lab.route(&ask(Some(&design))),
        Ok(Routed::NeedsOwner { .. })
    ));
    // With room for two, it is.
    lab.role_mut("product").members[0].concurrency = 2;
    lab.refresh();
    assert_eq!(
        placed(lab.route(&ask(Some(&design)))).step,
        TeamFallbackStep::Borrowed
    );
}

#[test]
fn the_card_offers_only_someone_the_tasks_eligibility_allows() {
    let lab = lab();
    let algorithm = work(WorkKind::Algorithm);
    let only_gemini = TeamEligibility {
        kinds: vec![cm_proto::TeamWorkerKind::Gemini],
        ..TeamEligibility::default()
    };
    let (_, action) = card(lab.route(&RouteAsk {
        eligibility: Some(&only_gemini),
        ..ask(Some(&algorithm))
    }));
    let TeamSuggestionAction::AddMember { worker, .. } = action else {
        panic!("{action:?}");
    };
    assert_eq!(worker.name, "Gemini", "not Codex, which is stronger at it");
    let only_sonnet = TeamEligibility {
        accounts: vec![lab.sonnet],
        ..TeamEligibility::default()
    };
    let (_, action) = card(lab.route(&RouteAsk {
        eligibility: Some(&only_sonnet),
        ..ask(Some(&algorithm))
    }));
    let TeamSuggestionAction::AddMember { worker, .. } = action else {
        panic!("{action:?}");
    };
    assert_eq!(worker.name, "Sonnet");
}
