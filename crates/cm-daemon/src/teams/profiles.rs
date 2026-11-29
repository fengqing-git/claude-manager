//! Worker profiles (能力檔案, `docs/team-dispatch.md`〈能力檔案〉): every account and agent on
//! this computer with the strengths and cost the scheduler scores it by (the person's own
//! setting, else the defaults of its engine and model) and where it can work. `teams.profiles`,
//! `teams.setProfile` and the `teams.profiles` event, sent again whenever an account or agent
//! comes, goes, is renamed, changes its model or where its builds run ([`follow`]).

use cm_model::BuildPlace;
use cm_proto::{
    ApiError, CostTier, Event, HostAgentKind, ProfileClass, SetTeamWorkerProfile, TeamMemberRef,
    TeamProfileCustom, TeamWorkerProfile, WorkKind, WorkPlatform, WorkerEngine,
};
use cm_store::TeamWorkerProfileRecord;
use jiff::Timestamp;

use super::convert::{from_word, member_ref, word, worker_record};
use crate::daemon::Daemon;
use crate::events::EventBus;
use crate::store_handle::StoreHandle;

/// What a worker is, for its profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WorkerFacts {
    pub(crate) worker: TeamMemberRef,
    pub(crate) name: String,
    pub(crate) engine: WorkerEngine,
    /// Its own default model; `None` for an account (Claude Code's own default).
    pub(crate) model: Option<String>,
    /// An account whose builds and tests run on this computer (`buildPlace: host`).
    pub(crate) builds_on_host: bool,
}

/// The platform of this computer, where agents run and accounts' host builds go.
pub(crate) fn this_platform() -> WorkPlatform {
    if cfg!(windows) {
        WorkPlatform::Windows
    } else {
        WorkPlatform::Mac
    }
}

pub(crate) fn engine_of(kind: HostAgentKind) -> WorkerEngine {
    match kind {
        HostAgentKind::Codex => WorkerEngine::Codex,
        HostAgentKind::ClaudeCode => WorkerEngine::Claude,
        HostAgentKind::Gemini => WorkerEngine::Gemini,
        HostAgentKind::Antigravity => WorkerEngine::Antigravity,
        HostAgentKind::Custom | HostAgentKind::Cli => WorkerEngine::Other,
    }
}

/// A worker's profile with `model` as the model it runs (an assignment's own model, or its
/// own default when `None`): the person's strengths and cost where set, else the class's.
pub(crate) fn effective(
    facts: &WorkerFacts,
    model: Option<&str>,
    custom: Option<&TeamProfileCustom>,
) -> TeamWorkerProfile {
    let class = ProfileClass::of(facts.engine, model.or(facts.model.as_deref()));
    let runs_on = match facts.worker {
        TeamMemberRef::Account(_) => WorkPlatform::Linux,
        TeamMemberRef::Agent(_) => this_platform(),
    };
    let mut platforms = vec![runs_on];
    if facts.builds_on_host && !platforms.contains(&this_platform()) {
        platforms.push(this_platform());
    }
    TeamWorkerProfile {
        worker: facts.worker.clone(),
        name: facts.name.clone(),
        engine: facts.engine,
        class,
        strengths: custom
            .and_then(|custom| custom.strengths.clone())
            .unwrap_or_else(|| class.strengths().to_vec()),
        cost: custom
            .and_then(|custom| custom.cost)
            .unwrap_or_else(|| class.cost()),
        runs_on,
        platforms,
        custom: custom.cloned(),
    }
}

/// Every account, then every agent, as the store has them, with the person's settings.
pub(crate) async fn read(store: &StoreHandle) -> Result<Vec<TeamWorkerProfile>, ApiError> {
    Ok(known(store)
        .await?
        .iter()
        .map(|(facts, custom)| effective(facts, None, custom.as_ref()))
        .collect())
}

/// What every account, then every agent, is, with the person's setting for it.
pub(crate) async fn known(
    store: &StoreHandle,
) -> Result<Vec<(WorkerFacts, Option<TeamProfileCustom>)>, ApiError> {
    let (instances, agents, customs) = store
        .call(|store| {
            Ok((
                store.list_instances()?,
                store.list_host_agents()?,
                store.team_worker_profiles()?,
            ))
        })
        .await?;
    let custom_of = |worker: &TeamMemberRef| {
        customs
            .iter()
            .find(|record| member_ref(&record.worker) == *worker)
            .map(custom_view)
    };
    let accounts = instances.into_iter().map(|instance| WorkerFacts {
        worker: TeamMemberRef::Account(instance.id),
        name: instance.name.to_string(),
        engine: WorkerEngine::Claude,
        model: None,
        builds_on_host: instance.build_place == BuildPlace::Host,
    });
    let agents = agents.into_iter().filter_map(|agent| {
        let kind = from_word::<HostAgentKind>(&agent.kind)?;
        Some(WorkerFacts {
            worker: TeamMemberRef::Agent(agent.id),
            name: agent.name,
            engine: engine_of(kind),
            model: agent.model,
            builds_on_host: false,
        })
    });
    Ok(accounts
        .chain(agents)
        .map(|facts| {
            let custom = custom_of(&facts.worker);
            (facts, custom)
        })
        .collect())
}

pub(crate) async fn profiles(daemon: &Daemon) -> Result<Vec<TeamWorkerProfile>, ApiError> {
    read(&daemon.store).await
}

/// Keeps the person's setting for one worker and tells everyone the whole list.
pub(crate) async fn set_profile(
    daemon: &Daemon,
    params: SetTeamWorkerProfile,
) -> Result<TeamWorkerProfile, ApiError> {
    if let Some(strengths) = &params.strengths {
        super::dispatch::check_kinds("strengths", strengths)?;
    }
    let record = TeamWorkerProfileRecord {
        worker: worker_record(&params.worker),
        strengths: params
            .strengths
            .as_ref()
            .map(|kinds| kinds.iter().map(word).collect()),
        cost: params.cost.as_ref().map(word),
        updated_at: Timestamp::now(),
    };
    daemon
        .store
        .call(move |store| store.set_team_worker_profile(&record))
        .await?;
    let all = read(&daemon.store).await?;
    let changed = all
        .iter()
        .find(|profile| profile.worker == params.worker)
        .cloned()
        .ok_or_else(|| {
            ApiError::invalid_request("there is no such account or agent")
                .with_param("field", "worker")
        })?;
    daemon.events.publish(Event::TeamsProfiles(all));
    Ok(changed)
}

/// What every worker is and the person's setting for it, as the profiles were last told.
type Known = Vec<(WorkerFacts, Option<TeamProfileCustom>)>;

/// Tells everyone the profiles again when an account or agent changes what they rest on: one
/// added or removed, renamed, another model, or its builds moved; also when that leaves its
/// profile as it was (a Codex agent's model).
pub(crate) fn follow(
    store: StoreHandle,
    events: EventBus,
    shutdown: tokio_util::sync::CancellationToken,
) {
    let mut heard = events.subscribe();
    tokio::spawn(async move {
        let mut told: Option<Known> = known(&store).await.ok();
        loop {
            let event = tokio::select! {
                () = shutdown.cancelled() => return,
                event = heard.recv() => event,
            };
            let is_stale = match &event {
                // Told by `teams.setProfile`, or by this.
                Ok(Event::TeamsProfiles(_)) => {
                    told = known(&store).await.ok();
                    false
                }
                Ok(event) => is_stale_after(event, told.as_deref()),
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => true,
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
            };
            if !is_stale {
                continue;
            }
            match known(&store).await {
                Ok(now) if told.as_ref() != Some(&now) => {
                    let profiles = now
                        .iter()
                        .map(|(facts, custom)| effective(facts, None, custom.as_ref()))
                        .collect();
                    told = Some(now);
                    events.publish(Event::TeamsProfiles(profiles));
                }
                Ok(_) => {}
                Err(error) => {
                    tracing::warn!(code = %error.code, "could not read the worker profiles");
                }
            }
        }
    });
}

/// Whether `event` may change what the profiles last told rest on: an account that is new,
/// renamed or whose builds moved, one removed, or any change to the agents.
fn is_stale_after(
    event: &Event,
    told: Option<&[(WorkerFacts, Option<TeamProfileCustom>)]>,
) -> bool {
    match event {
        Event::InstanceChanged(view) => {
            let instance = &view.instance;
            let worker = TeamMemberRef::Account(instance.id);
            let builds_here = instance.build_place == BuildPlace::Host;
            told.is_none_or(|told| {
                told.iter()
                    .find(|(facts, _)| facts.worker == worker)
                    .is_none_or(|(facts, _)| {
                        facts.name != instance.name.as_str() || facts.builds_on_host != builds_here
                    })
            })
        }
        Event::InstanceRemoved(_) | Event::TeamAgents(_) => true,
        _ => false,
    }
}

fn custom_view(record: &TeamWorkerProfileRecord) -> TeamProfileCustom {
    TeamProfileCustom {
        strengths: record.strengths.as_ref().map(|words| {
            words
                .iter()
                .filter_map(|word| from_word::<WorkKind>(word))
                .collect()
        }),
        cost: record.cost.as_deref().and_then(from_word::<CostTier>),
    }
}

#[cfg(test)]
mod tests {
    use cm_model::InstanceId;

    use super::*;

    fn account() -> WorkerFacts {
        WorkerFacts {
            worker: TeamMemberRef::Account(InstanceId::generate()),
            name: "Work".into(),
            engine: WorkerEngine::Claude,
            model: None,
            builds_on_host: true,
        }
    }

    #[test]
    fn an_assignment_model_picks_the_class_unless_the_person_set_strengths() {
        let facts = account();
        let own = effective(&facts, None, None);
        assert_eq!(own.class, ProfileClass::ClaudeOpus);
        assert_eq!(own.cost, CostTier::High);
        assert_eq!(own.runs_on, WorkPlatform::Linux);
        assert_eq!(own.platforms, [WorkPlatform::Linux, this_platform()]);
        let haiku = effective(&facts, Some("haiku"), None);
        assert_eq!(haiku.strengths, [WorkKind::Chores]);
        let custom = TeamProfileCustom {
            strengths: Some(vec![WorkKind::Docs]),
            cost: None,
        };
        let set = effective(&facts, Some("haiku"), Some(&custom));
        assert_eq!(set.strengths, [WorkKind::Docs]);
        assert_eq!(set.cost, CostTier::Low, "cost still follows the model");
        assert_eq!(set.custom, Some(custom));
    }

    #[test]
    fn agents_run_here_and_other_programs_start_general() {
        let codex = WorkerFacts {
            worker: TeamMemberRef::Agent("a1cx".into()),
            name: "Codex".into(),
            engine: engine_of(HostAgentKind::Codex),
            model: Some("gpt-5.5".into()),
            builds_on_host: false,
        };
        let profile = effective(&codex, None, None);
        assert_eq!(profile.class, ProfileClass::Codex);
        assert_eq!(profile.platforms, [this_platform()]);
        assert!(profile.strengths.contains(&WorkKind::Algorithm));
        assert_eq!(engine_of(HostAgentKind::Cli), WorkerEngine::Other);
    }
}
