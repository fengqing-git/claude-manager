//! A worker's profile as routing and scoring read it (`docs/team-dispatch.md`〈能力檔案〉): the
//! person's setting for it, else the defaults of its engine and of the model its assignment
//! runs on (`roles::choice::resolve`'s order); with its record (`docs/team-dispatch.md`〈成績〉),
//! which can make it able to do a kind it is not strong at, and the platforms it can build and
//! test for (`docs/team-dispatch.md`〈平台〉).

use std::collections::HashMap;

use cm_proto::{
    CAPABLE_BY_RECORD, HostAgentKind, ProfileClass, TaskPlatform, TeamMemberRef, TeamProfileCustom,
    TeamWork, TeamWorkerProfile, WorkKind, WorkPlatform, WorkerEngine,
};
use cm_store::{TeamOutcomeRecord, TeamWorkerRecord};
use jiff::Timestamp;

use super::super::scheduler::plan::{WorkerKey, World};
use crate::teams::outcomes::{NOT_STRONG, Record, STRONG};
use crate::teams::profiles::{WorkerFacts, effective, engine_of, this_platform};

#[derive(Debug, Clone)]
struct Known {
    facts: WorkerFacts,
    custom: Option<TeamProfileCustom>,
}

/// Every worker the profiles list, by worker.
#[derive(Debug, Clone, Default)]
pub(in crate::team) struct Profiles {
    known: HashMap<WorkerKey, Known>,
    /// As `teams.profiles` lists them: accounts, then agents.
    listed: Vec<TeamWorkerProfile>,
}

impl Profiles {
    /// From `teams.profiles`' list; `agent_model` gives an agent's own default model.
    pub(in crate::team) fn of(
        listed: &[TeamWorkerProfile],
        agent_model: impl Fn(&str) -> Option<String>,
    ) -> Self {
        let known = listed
            .iter()
            .map(|profile| {
                let model = match &profile.worker {
                    TeamMemberRef::Agent(agent) => agent_model(agent),
                    TeamMemberRef::Account(_) => None,
                };
                let facts = WorkerFacts {
                    worker: profile.worker.clone(),
                    name: profile.name.clone(),
                    engine: profile.engine,
                    model,
                    builds_on_host: matches!(profile.worker, TeamMemberRef::Account(_))
                        && profile.platforms.contains(&this_platform()),
                };
                (
                    WorkerKey::from(&profile.worker),
                    Known {
                        facts,
                        custom: profile.custom.clone(),
                    },
                )
            })
            .collect();
        Self {
            known,
            listed: listed.to_vec(),
        }
    }

    /// Every worker with its own default profile, accounts first.
    pub(in crate::team) fn listed(&self) -> &[TeamWorkerProfile] {
        &self.listed
    }

    /// Sets the person's own profile of `worker`. Tests only.
    #[cfg(test)]
    pub(in crate::team) fn set(
        &mut self,
        worker: &WorkerKey,
        engine: WorkerEngine,
        custom: TeamProfileCustom,
    ) {
        let worker_ref = TeamMemberRef::from(worker);
        let builds_on_host = self
            .known
            .get(worker)
            .is_some_and(|known| known.facts.builds_on_host);
        self.known.insert(
            worker.clone(),
            Known {
                facts: WorkerFacts {
                    worker: worker_ref,
                    name: String::new(),
                    engine,
                    model: None,
                    builds_on_host,
                },
                custom: Some(custom),
            },
        );
    }

    /// Lets the account `worker` build and test on this computer (`buildPlace: host`). Tests
    /// only.
    #[cfg(all(test, unix))]
    pub(in crate::team) fn set_host_builds(&mut self, worker: &WorkerKey) {
        let known = self.known.entry(worker.clone()).or_insert_with(|| Known {
            facts: WorkerFacts {
                worker: TeamMemberRef::from(worker),
                name: String::new(),
                engine: WorkerEngine::Claude,
                model: None,
                builds_on_host: false,
            },
            custom: None,
        });
        known.facts.builds_on_host = true;
    }

    /// Where `worker` runs and what it can build and test for: an account in its Linux, and on
    /// this computer too with host builds; an agent on this computer. A fact, never the
    /// person's setting.
    pub(in crate::team) fn platforms(
        &self,
        worker: &WorkerKey,
    ) -> (WorkPlatform, Vec<WorkPlatform>) {
        match worker {
            WorkerKey::Account(_) => {
                let builds_here = self
                    .known
                    .get(worker)
                    .is_some_and(|known| known.facts.builds_on_host);
                let mut platforms = vec![WorkPlatform::Linux];
                if builds_here {
                    platforms.push(this_platform());
                }
                (WorkPlatform::Linux, platforms)
            }
            WorkerKey::Agent(_) => (this_platform(), vec![this_platform()]),
        }
    }

    /// `worker`'s profile running `model` (its own default when `None`); one not listed (an
    /// agent registered since, or a test's) starts from `engine`'s defaults.
    pub(in crate::team) fn effective(
        &self,
        worker: &WorkerKey,
        engine: WorkerEngine,
        own_model: Option<&str>,
        model: Option<&str>,
    ) -> TeamWorkerProfile {
        match self.known.get(worker) {
            Some(known) => effective(&known.facts, model, known.custom.as_ref()),
            None => effective(
                &WorkerFacts {
                    worker: TeamMemberRef::from(worker),
                    name: String::new(),
                    engine,
                    model: own_model.map(str::to_owned),
                    builds_on_host: false,
                },
                model,
                None,
            ),
        }
    }
}

/// The model a member's runs in a role start on, for its class: what its assignment sets,
/// else what the task asked for, else the role's (a role's model names Claude's models), else
/// its own (`None`).
pub(in crate::team) fn model_for<'a>(
    assignment: Option<&'a str>,
    asked: Option<&'a str>,
    role: Option<&'a str>,
    engine: WorkerEngine,
) -> Option<&'a str> {
    assignment
        .or(asked)
        .or_else(|| role.filter(|_| engine == WorkerEngine::Claude))
}

/// What a task needs of whoever takes it beyond its eligibility: the engine it asks for and the
/// platform it must work on. Both are hard conditions (`docs/team-dispatch.md`〈平台〉).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::team) struct Needs {
    pub(in crate::team) engine: Option<WorkerEngine>,
    pub(in crate::team) platform: TaskPlatform,
}

impl Needs {
    pub(in crate::team) fn of(work: Option<&TeamWork>) -> Self {
        Self {
            engine: work.and_then(|work| work.engine),
            platform: work.and_then(|work| work.platform).unwrap_or_default(),
        }
    }

    /// Whether `worker` runs the engine asked for and can build and test for the platform.
    pub(in crate::team) fn are_met_by(&self, world: &World, worker: &WorkerKey) -> bool {
        self.engine
            .is_none_or(|wanted| engine(world, worker) == Some(wanted))
            && super::platform::serves(self.platform, &world.profiles.platforms(worker).1)
    }
}

/// The engine of `worker` as the pass sees it; `None` for an agent that is not registered.
pub(in crate::team) fn engine(world: &World, worker: &WorkerKey) -> Option<WorkerEngine> {
    match worker {
        WorkerKey::Account(_) => Some(WorkerEngine::Claude),
        WorkerKey::Agent(agent) => world.agents.get(agent).map(|slot| engine_of(slot.kind)),
    }
}

/// An agent's kind as eligibility reads it.
pub(in crate::team) fn agent_kind(world: &World, worker: &WorkerKey) -> Option<HostAgentKind> {
    match worker {
        WorkerKey::Agent(agent) => world.agents.get(agent).map(|slot| slot.kind),
        WorkerKey::Account(_) => None,
    }
}

/// Every worker's records, decayed to when they were read, by worker, then by model class and
/// kind (`docs/team-dispatch.md`〈成績〉: read once a pass, the table is small).
#[derive(Debug, Clone, Default)]
pub(in crate::team) struct Records {
    by_worker: HashMap<WorkerKey, HashMap<(ProfileClass, WorkKind), Record>>,
}

impl Records {
    /// The stored records as they weigh at `now`; one naming a class or kind this daemon does
    /// not know is left out.
    pub(in crate::team) fn of(stored: &[TeamOutcomeRecord], now: Timestamp) -> Self {
        let mut records = Self::default();
        for record in stored {
            let class = crate::teams::convert::from_word::<ProfileClass>(&record.class);
            let kind = crate::teams::convert::from_word::<WorkKind>(&record.kind);
            let (Some(class), Some(kind)) = (class, kind) else {
                continue;
            };
            let worker = match &record.worker {
                TeamWorkerRecord::Account(account) => WorkerKey::Account(*account),
                TeamWorkerRecord::Agent(agent) => WorkerKey::Agent(agent.clone()),
            };
            records.insert(worker, class, kind, Record::of(record, now));
        }
        records
    }

    pub(in crate::team) fn insert(
        &mut self,
        worker: WorkerKey,
        class: ProfileClass,
        kind: WorkKind,
        record: Record,
    ) {
        self.by_worker
            .entry(worker)
            .or_default()
            .insert((class, kind), record);
    }

    pub(in crate::team) fn get(
        &self,
        worker: &WorkerKey,
        class: ProfileClass,
        kind: WorkKind,
    ) -> Option<&Record> {
        self.by_worker.get(worker)?.get(&(class, kind))
    }
}

/// What a worker's record says of a kind, once enough tasks count: the capability part C that
/// replaces Phase 1's 1000 or 450, and what a `record` reason shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::team) struct Learned {
    pub(in crate::team) capability: u32,
    pub(in crate::team) first_pass_percent: u8,
    pub(in crate::team) tasks: u32,
}

impl Learned {
    /// Good enough to be named as the reason (`record`); below it neither `record` nor
    /// `strength` is.
    pub(in crate::team) fn is_shown(&self) -> bool {
        self.capability >= CAPABLE_BY_RECORD
    }
}

/// One member of a role as routing and scoring see it: its profile for the model it would
/// run a task on, and its records on that model's class.
#[derive(Debug, Clone)]
pub(in crate::team) struct Ability<'a> {
    pub(in crate::team) profile: TeamWorkerProfile,
    worker: WorkerKey,
    records: &'a Records,
}

impl Ability<'_> {
    /// Strong at `kind`, or able by its record (`Record::is_capable`).
    pub(in crate::team) fn can_do(&self, kind: WorkKind) -> bool {
        let is_strong = self.is_strong(kind);
        self.record(kind)
            .map_or(is_strong, |record| record.is_capable(is_strong))
    }

    pub(in crate::team) fn is_strong(&self, kind: WorkKind) -> bool {
        self.profile.strengths.contains(&kind)
    }

    /// What its record says of `kind`, from [`cm_proto::MIN_OUTCOME_SAMPLE`] tasks on.
    pub(in crate::team) fn learned(&self, kind: WorkKind) -> Option<Learned> {
        let record = self.record(kind)?;
        let default = if self.is_strong(kind) {
            STRONG
        } else {
            NOT_STRONG
        };
        Some(Learned {
            capability: record.capability(default)?,
            first_pass_percent: record.first_pass_percent(),
            tasks: record.count,
        })
    }

    fn record(&self, kind: WorkKind) -> Option<&Record> {
        self.records.get(&self.worker, self.profile.class, kind)
    }
}

/// Whether the worker of `profile` (its own default profile, as `teams.profiles` lists it) can
/// do `kind`: strong at it, or able by its record on that profile's class.
pub(in crate::team) fn profile_can_do(
    world: &World,
    profile: &TeamWorkerProfile,
    kind: WorkKind,
) -> bool {
    let is_strong = profile.strengths.contains(&kind);
    world
        .outcomes
        .get(&WorkerKey::from(&profile.worker), profile.class, kind)
        .map_or(is_strong, |record| record.is_capable(is_strong))
}

/// What `worker` is good at as an assignment that sets `assignment`, in a role whose default
/// is `role_model`, for a task asking for `asked`; `None` for an agent that is not registered.
pub(in crate::team) fn ability<'a>(
    world: &'a World,
    worker: &WorkerKey,
    assignment: Option<&str>,
    role_model: Option<&str>,
    asked: Option<&str>,
) -> Option<Ability<'a>> {
    let engine = engine(world, worker)?;
    let own = match worker {
        WorkerKey::Agent(agent) => world
            .agents
            .get(agent)
            .and_then(|slot| slot.model.as_deref()),
        WorkerKey::Account(_) => None,
    };
    let model = model_for(assignment, asked, role_model, engine);
    Some(Ability {
        profile: world.profiles.effective(worker, engine, own, model),
        worker: worker.clone(),
        records: &world.outcomes,
    })
}
