//! The workers that take no new tasks for now, as the app shows them (`team.rests` and its
//! event): the scheduler's rests (`scheduler/rest.rs`), the accounts past a usage limit
//! (`team/quota`), and the accounts held without an end, signed out or out of room for MCP
//! connections (`scheduler/health.rs`), with each worker's name. A person ends a rest for a
//! usage limit or for failed starts early (`team.endRest`).

use std::collections::HashMap;
use std::sync::PoisonError;

use cm_model::InstanceId;
use cm_proto::{ApiError, EndTeamRest, Event, TeamRestReason, TeamWorkerRest};
use jiff::Timestamp;

use super::super::Team;
use super::super::scheduler::plan::WorkerKey;

/// Why a worker takes nothing now, and until when if that is known.
#[derive(Debug, Clone, Copy)]
struct Resting {
    until: Option<Timestamp>,
    reason: TeamRestReason,
    window: Option<cm_proto::TeamQuotaWindow>,
}

impl Team {
    /// Every worker resting now, soonest back first and those with no known end last; a
    /// worker that no longer exists is left out.
    pub(in crate::team) async fn worker_rests(&self) -> Vec<TeamWorkerRest> {
        self.rests_and_holds().await.0
    }

    /// The same, and the accounts held among them.
    async fn rests_and_holds(&self) -> (Vec<TeamWorkerRest>, HashMap<InstanceId, TeamRestReason>) {
        let now = Timestamp::now();
        let mut resting: HashMap<WorkerKey, Resting> = self
            .rests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .resting(now)
            .into_iter()
            .map(|(worker, rest)| {
                let resting = Resting {
                    until: Some(rest.until),
                    reason: rest.reason,
                    window: rest.window,
                };
                (worker, resting)
            })
            .collect();
        // Accounts past a limit, as their usage readings say.
        {
            let book = self.quota.lock().unwrap_or_else(PoisonError::into_inner);
            for account in book.accounts() {
                if let Some((window, until)) = book.standing(account, now).limited {
                    resting.insert(
                        WorkerKey::Account(account),
                        Resting {
                            until: Some(until),
                            reason: TeamRestReason::Quota,
                            window: Some(window),
                        },
                    );
                }
            }
        }
        let named = self
            .store
            .call(|store| Ok((store.list_instances()?, store.list_host_agents()?)))
            .await;
        let Ok((instances, agents)) = named else {
            tracing::warn!("could not read the workers' names for their rests");
            return (Vec::new(), HashMap::new());
        };
        // Held accounts: a sign-in that ended says more than anything else; no room for
        // connections, more than failed starts.
        let mut holds = HashMap::new();
        for instance in &instances {
            let Some(reason) = self.account_hold(instance.id) else {
                continue;
            };
            holds.insert(instance.id, reason);
            let key = WorkerKey::Account(instance.id);
            let is_quota = resting
                .get(&key)
                .is_some_and(|rest| rest.reason == TeamRestReason::Quota);
            if reason == TeamRestReason::SignInEnded || !is_quota {
                let held = Resting {
                    until: None,
                    reason,
                    window: None,
                };
                resting.insert(key, held);
            }
        }
        let mut rests: Vec<TeamWorkerRest> = resting
            .into_iter()
            .filter_map(|(worker, rest)| {
                let (helper, agent, name) = match worker {
                    WorkerKey::Account(id) => {
                        let instance = instances.iter().find(|instance| instance.id == id)?;
                        (Some(id), None, instance.name.as_str().to_owned())
                    }
                    WorkerKey::Agent(id) => {
                        let record = agents.iter().find(|record| record.id == id)?;
                        (None, Some(id), record.name.clone())
                    }
                };
                Some(TeamWorkerRest {
                    helper,
                    agent,
                    name,
                    until: rest.until,
                    reason: rest.reason,
                    window: rest.window,
                })
            })
            .collect();
        rests.sort_by(|first, second| {
            (first.until.is_none(), first.until)
                .cmp(&(second.until.is_none(), second.until))
                .then_with(|| first.name.cmp(&second.name))
        });
        (rests, holds)
    }

    /// `team.endRest`: who rests once the named account's or agent's rest has ended.
    pub(crate) async fn end_rest_asked(
        &self,
        params: EndTeamRest,
    ) -> Result<Vec<TeamWorkerRest>, ApiError> {
        let worker = match (params.helper, params.agent) {
            (Some(helper), None) => {
                self.store
                    .call(move |store| store.instance(helper))
                    .await?
                    .ok_or_else(|| ApiError::not_found("instance", helper.to_string()))?;
                WorkerKey::Account(helper)
            }
            (None, Some(agent)) => {
                let owned = agent.clone();
                self.store
                    .call(move |store| store.host_agent(&owned))
                    .await?
                    .ok_or_else(|| {
                        ApiError::not_found("agent", super::super::stream::clean(&agent, 40))
                    })?;
                WorkerKey::Agent(agent)
            }
            _ => {
                return Err(ApiError::invalid_request(
                    "name the account (helper) or the agent whose rest ends, not both",
                ));
            }
        };
        self.end_rest(&worker).await;
        Ok(self.worker_rests().await)
    }

    /// Ends `worker`'s rest for its usage limit or its failed starts now, as a person asks:
    /// the next pass may hand it a task, and a limit it is still at rests it again. A hold
    /// (signed out, short of memory, out of room for connections) stays. Whether a rest ended.
    pub(in crate::team) async fn end_rest(&self, worker: &WorkerKey) -> bool {
        let was_resting = self
            .rests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .end(worker, Timestamp::now());
        let was_limited = match worker {
            WorkerKey::Account(account) => self.lift_limit(*account).await,
            WorkerKey::Agent(_) => false,
        };
        let has_ended = was_resting || was_limited;
        // The person says it is fixed: the tasks of a team it failed on may go to it again.
        self.forgive_member(worker).await;
        if has_ended {
            tracing::info!(?worker, "a person ended a worker's rest");
            self.publish_rests().await;
            self.kick();
        }
        has_ended
    }

    /// Tells every window who rests now; call it after a rest or a hold starts or ends.
    pub(in crate::team) async fn publish_rests(&self) {
        let (rests, holds) = self.rests_and_holds().await;
        self.tell_holds(holds);
        self.events.publish(Event::TeamRests(rests));
    }
}

#[cfg(all(test, unix))]
mod tests {
    use cm_proto::{Event, TeamRestReason};
    use jiff::{SignedDuration, Timestamp};

    use crate::team::scheduler::plan::WorkerKey;
    use crate::team::tests::fixture;

    #[tokio::test]
    async fn resting_workers_are_listed_by_name_soonest_back_first_and_told() {
        let fixture = fixture().await;
        let mut events = fixture.events.subscribe();
        let now = Timestamp::now();
        let later = now + SignedDuration::from_hours(2);
        {
            let mut rests = fixture.team.rests.lock().unwrap();
            rests.rest(
                WorkerKey::Account(fixture.helper),
                later,
                TeamRestReason::Quota,
            );
            rests.failed(WorkerKey::Account(fixture.other), now);
            // An agent the user has removed since is not shown.
            rests.rest(
                WorkerKey::Agent("agone".into()),
                later,
                TeamRestReason::Quota,
            );
        }
        let rests = fixture.team.worker_rests().await;
        let shown: Vec<(&str, TeamRestReason)> = rests
            .iter()
            .map(|rest| (rest.name.as_str(), rest.reason))
            .collect();
        assert_eq!(
            shown,
            [
                ("Other", TeamRestReason::StartFailures),
                ("Lucky", TeamRestReason::Quota),
            ]
        );
        assert_eq!(rests[1].helper, Some(fixture.helper));
        assert_eq!(rests[1].agent, None);
        assert_eq!(rests[1].until, Some(later));

        fixture.team.publish_rests().await;
        let mut told = None;
        while let Ok(event) = events.try_recv() {
            if let Event::TeamRests(list) = event {
                told = Some(list);
            }
        }
        assert_eq!(told, Some(rests));

        fixture
            .team
            .rests
            .lock()
            .unwrap()
            .worked(&WorkerKey::Account(fixture.helper));
        let left = fixture.team.worker_rests().await;
        assert_eq!(left.len(), 1, "a rest that ended is gone");
    }
}
