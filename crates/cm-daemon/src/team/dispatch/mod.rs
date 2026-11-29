//! Automatic dispatch (`docs/team-dispatch.md`, part A): where a task goes when it is handed
//! out (the fallback chain, [`route`]), routing waiting tasks again ([`reroute`]), the person
//! placing or pinning a task (`teams.placeTask`, [`place`]), and what scoring members reads
//! ([`profile`], [`quota`], [`score`]). The scheduler scores the members of a role
//! (`scheduler/roles.rs`, `scheduler/choose.rs`).

mod borrow;
mod card;
pub(in crate::team) mod kinds;
mod place;
pub(in crate::team) mod platform;
pub(in crate::team) mod profile;
pub(in crate::team) mod quota;
mod reroute;
pub(in crate::team) mod route;
pub(in crate::team) mod score;
pub(in crate::team) mod work;

use std::collections::BTreeSet;
use std::sync::Arc;

use cm_proto::{
    Team as RoleTeam, TeamEligibility, TeamMemberRef, TeamPlacement, TeamRisk,
    TeamSuggestionAction, TeamWork, TeamWorkerProfile, WorkKind,
};
use cm_store::TeamJobDispatchRecord;
use jiff::Timestamp;

pub(crate) use self::place::place_task;
pub(in crate::team) use self::reroute::Again;
use self::route::Chain;
use super::Team;
use super::scheduler::plan::World;
use super::scheduler::roles::Tally;

/// One task to route, as `create_tasks`, `delegate` or `teams.createTasks` give it.
#[derive(Debug, Clone, Copy)]
pub(in crate::team) struct RouteAsk<'a> {
    /// The role it names (id or name), if any.
    pub(in crate::team) role: Option<&'a str>,
    /// The member `delegate` names: its role is the named role (step 0), whatever it can do.
    pub(in crate::team) worker: Option<&'a TeamMemberRef>,
    pub(in crate::team) work: Option<&'a TeamWork>,
    pub(in crate::team) risk: TeamRisk,
    pub(in crate::team) eligibility: Option<&'a TeamEligibility>,
    /// The model the task asks for (`asked_model`), for the profile of members that would run
    /// on it (`roles::choice::resolve`'s order).
    pub(in crate::team) model: Option<&'a str>,
    /// 監工 hands it out: only then may the chain end in 監工 doing it itself (step 4).
    pub(in crate::team) is_from_lead: bool,
}

/// What a suggestion card should offer; part B makes the card (`teams::dispatch::suggest`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::team) struct SuggestionAsk {
    pub(in crate::team) kind: Option<WorkKind>,
    pub(in crate::team) action: TeamSuggestionAction,
}

/// Where one task goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::team) enum Routed {
    /// Queue it in `placement.role` (steps `named`, `role`, `related_role`, `borrowed`).
    Placed(TeamPlacement),
    /// Small and low risk, and nobody can take it: 監工 does it itself; nothing is queued.
    Lead(TeamPlacement),
    /// Nobody can take it: queue it in `placement.role` (the role the card would fill, with no
    /// members or not made yet), waiting on the card `ask` describes.
    NeedsOwner {
        placement: TeamPlacement,
        ask: SuggestionAsk,
    },
}

/// What routing reads besides the board, read once for a batch.
pub(in crate::team) struct Reading {
    pub(in crate::team) world: World,
    pub(in crate::team) profiles: Vec<TeamWorkerProfile>,
}

impl Team {
    /// Routes each of `asks` in `team`, in order; an `Err` is the task's refusal, worded for
    /// 監工 and the app.
    pub(in crate::team) async fn route_tasks(
        self: &Arc<Self>,
        team: &RoleTeam,
        asks: &[RouteAsk<'_>],
    ) -> Vec<Result<Routed, String>> {
        let reading = self.routing_reading(&team.id).await;
        let board = self.board();
        let tally = Tally::of(&board);
        let chain = Chain::new(team, &reading.world, &tally, &board, &reading.profiles);
        asks.iter().map(|ask| chain.route(ask, None)).collect()
    }

    /// Takes task `id` of `team` off every suggestion card but the one its placement names
    /// now: it was placed, ended or is gone.
    pub(in crate::team) async fn settle_task(&self, team: &str, id: &str) {
        if let Err(error) =
            crate::teams::dispatch::settle(&self.store, &self.events, team, &[id.to_owned()]).await
        {
            tracing::warn!(team, code = %error.code, "could not settle the suggestions");
        }
        // A task that ended stops its open cross review; a review task that ended without a
        // verdict lets 監工 review the task as before (`docs/team-dispatch.md`〈交叉審查〉).
        let ended = self.board().get(id).and_then(|entry| {
            let has_ended = matches!(
                entry.job.state,
                cm_proto::TeamJobState::Failed | cm_proto::TeamJobState::Cancelled
            );
            let is_review = entry
                .job
                .place
                .as_ref()
                .is_some_and(|place| place.flow.reviews.is_some());
            has_ended.then_some(is_review)
        });
        match ended {
            Some(true) => self.review_ended(id).await,
            Some(false) => self.drop_open_review(id).await,
            None => {}
        }
    }

    /// Why the member `worker` (named `name`) could never take task `id`: the engine or the
    /// platform it needs (`route::unfit`); `None` when it could, or the task is not a team's.
    pub(in crate::team) async fn unfit_member(
        &self,
        id: &str,
        worker: &TeamMemberRef,
        name: &str,
    ) -> Option<(&'static str, String)> {
        let (team, needs) = {
            let board = self.board();
            let entry = board.get(id)?;
            let (team, _) = entry.role()?;
            let work = entry
                .job
                .place
                .as_ref()
                .and_then(|place| place.work.as_ref());
            (team.to_owned(), profile::Needs::of(work))
        };
        if needs == profile::Needs::default() {
            return None;
        }
        let world = self.routing_reading(&team).await.world;
        route::unfit(
            &world,
            &super::scheduler::plan::WorkerKey::from(worker),
            name,
            needs,
        )
    }

    /// The scheduler's view of `team` and every worker's profile, for routing.
    pub(in crate::team) async fn routing_reading(&self, team: &str) -> Reading {
        let world = self
            .world(BTreeSet::new(), BTreeSet::from([team.to_owned()]))
            .await;
        Reading {
            profiles: world.profiles.listed().to_vec(),
            world,
        }
    }
}

impl Team {
    /// Keeps a team task's work and placement as its board entry holds them (`place.work`,
    /// `place.placement`); false when that failed. Whoever changes either calls it.
    pub(in crate::team) async fn keep_dispatch(&self, id: &str) -> bool {
        let Some(place) = self
            .board()
            .get(id)
            .and_then(|entry| entry.job.place.clone())
        else {
            return false;
        };
        let encoded = (
            place.work.as_ref().map(serde_json::to_string).transpose(),
            place
                .placement
                .as_ref()
                .map(serde_json::to_string)
                .transpose(),
        );
        let (Ok(work), Ok(placement)) = encoded else {
            tracing::warn!(job = id, "could not encode a task's dispatch");
            return false;
        };
        let record = TeamJobDispatchRecord {
            job: id.to_owned(),
            work,
            placement,
            updated_at: Timestamp::now(),
        };
        let kept = self
            .store
            .call(move |store| store.save_team_job_dispatch(&record))
            .await;
        if let Err(error) = &kept {
            tracing::warn!(job = id, code = %error.code, "could not keep a task's dispatch");
        }
        kept.is_ok()
    }

    /// Puts the kept work and placement on the team tasks read when the daemon started (at the
    /// end of `recover`, before the scheduler starts); a body this version cannot read is left
    /// out.
    pub(in crate::team) async fn recall_dispatch(&self) {
        let rows = match self.store.call(|store| store.team_job_dispatches()).await {
            Ok(rows) => rows,
            Err(error) => {
                tracing::warn!(code = %error.code, "could not read the tasks' dispatch");
                return;
            }
        };
        let mut board = self.board();
        for row in rows {
            let Some(place) = board
                .get_mut(&row.job)
                .and_then(|entry| entry.job.place.as_mut())
            else {
                continue;
            };
            place.work = row
                .work
                .as_deref()
                .and_then(|text| serde_json::from_str(text).ok());
            place.placement = row
                .placement
                .as_deref()
                .and_then(|text| serde_json::from_str(text).ok());
        }
    }
}

#[cfg(test)]
mod learning_tests;
#[cfg(test)]
mod reroute_tests;
#[cfg(test)]
pub(in crate::team) mod route_tests;
#[cfg(test)]
mod score_tests;

// The team fixture runs scripted helpers with Mac paths.
#[cfg(all(test, unix))]
mod tests {
    use cm_proto::{TaskSize, TeamFallbackStep, TeamWork};

    use super::*;
    use crate::team::roles::pack::tests::role_task;
    use crate::team::tests::fixture;

    #[tokio::test]
    async fn a_tasks_work_and_placement_outlive_the_daemon() {
        let fixture = fixture().await;
        role_task(&fixture, "t0001").await;
        let work = TeamWork {
            kind: Some(WorkKind::Algorithm),
            size: Some(TaskSize::Large),
            ..TeamWork::default()
        };
        let placement = TeamPlacement {
            step: TeamFallbackStep::Role,
            role: Some("coding".into()),
            from_role: None,
            kind: Some(WorkKind::Algorithm),
            worker: None,
            factors: Vec::new(),
            is_pinned: false,
            suggestion: None,
            at: Timestamp::UNIX_EPOCH,
        };
        fixture
            .team
            .change("t0001", false, |entry| {
                let place = entry.job.place.as_mut().unwrap();
                place.work = Some(work.clone());
                place.placement = Some(placement.clone());
            })
            .await;
        assert!(fixture.team.keep_dispatch("t0001").await);
        fixture
            .team
            .change("t0001", false, |entry| {
                let place = entry.job.place.as_mut().unwrap();
                place.work = None;
                place.placement = None;
            })
            .await;
        fixture.team.recall_dispatch().await;
        let place = fixture.team.job("t0001").unwrap().place.unwrap();
        assert_eq!(place.work, Some(work));
        assert_eq!(place.placement, Some(placement));
        assert!(!fixture.team.keep_dispatch("nope").await);
    }
}
