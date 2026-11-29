//! Routing waiting tasks again (`docs/team-dispatch.md`〈等擁有者的任務與重新遞補〉): those
//! waiting for the person's card as the team, the profiles or a card change; those whose role
//! had nobody who could take them for [`REROUTE_AFTER`](super::super::scheduler::roles::REROUTE_AFTER);
//! and one whose kind or engine changed before it ever started. A task with work carries its
//! worktree, branch and handoff pack to its new role. What the person placed or pinned stays.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Duration;

use cm_proto::{
    Event, TeamActivityWhat, TeamEligibility, TeamFallbackStep, TeamHandoverCause, TeamJobState,
    TeamPlacement, TeamSuggestion, TeamSuggestionState,
};

use super::super::Team;
use super::super::board::Board;
use super::super::orders::is_waiting;
use super::super::orders::queue::{has_no_worktree, to_role};
use super::super::scheduler::roles::{Said, Tally};
use super::kinds::eligibility_in;
use super::route::Chain;
use super::{RouteAsk, Routed, SuggestionAsk};

/// One reroute at a time: a card applied while the team changes routes each task once.
static REROUTING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// How often the follower looks whether the daemon stops, when nothing changed.
const IDLE_TICK: Duration = Duration::from_secs(30);
/// How often the tasks waiting for the person of one team get another chance after its runs
/// end.
const DUE_EVERY: Duration = Duration::from_secs(5);

/// Why tasks are routed again, which decides where routing starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::team) enum Again {
    /// They wait for the person's card: from step 1.
    Owner,
    /// Their role had nobody who could take them for long enough: from step 1, out of it.
    Unplaced,
    /// Its kind or engine changed before it started: as when it was handed out, its named
    /// role first.
    Changed,
    /// The person unpinned it: from step 1 when it has a kind, else where it is.
    Unpinned,
}

/// The card a task waiting for the person goes on.
#[derive(Debug, Clone)]
struct Card {
    id: String,
    /// Open: it asks the person. One they dismissed in the last 7 days takes the task quietly.
    is_asking: bool,
}

/// What routing decided for one task.
struct Decided {
    id: String,
    role: String,
    goal: Option<String>,
    eligibility: TeamEligibility,
    old: Option<TeamPlacement>,
    routed: Routed,
}

impl Team {
    /// Routes again every task of `team` that waits for the person (`needs_owner`; a paused
    /// one too: it does not start, so moving it harms nothing), as when the team, the profiles
    /// or a card changed, then settles the cards. Part B calls it after applying a card.
    pub(crate) async fn reroute_team(self: &Arc<Self>, team: &str) {
        let ids = self.board().ids(|job| {
            job.place.as_ref().is_some_and(|place| {
                place.team == team
                    && !place.is_legacy
                    && place
                        .placement
                        .as_ref()
                        .is_some_and(|placement| placement.step == TeamFallbackStep::NeedsOwner)
            }) && may_move(job.state, Again::Owner)
        });
        if !ids.is_empty() {
            self.route_again(team, &ids, Again::Owner).await;
        }
    }

    /// Routes again the tasks a scheduling pass found waiting too long in a role with nobody
    /// who could take them, or lent to a role and not started.
    pub(in crate::team) async fn reroute_unplaced(self: &Arc<Self>, ids: Vec<String>) {
        let mut by_team: BTreeMap<String, Vec<String>> = BTreeMap::new();
        {
            let board = self.board();
            for id in ids {
                if let Some((team, _)) = board.get(&id).and_then(|entry| entry.role()) {
                    by_team.entry(team.to_owned()).or_default().push(id);
                }
            }
        }
        for (team, ids) in by_team {
            self.route_again(&team, &ids, Again::Unplaced).await;
        }
    }

    /// Gives the tasks waiting for the person of teams where a run ended another chance: a
    /// member there may be free to lend now. At most every [`DUE_EVERY`] a team.
    pub(in crate::team) async fn reroute_due(self: &Arc<Self>) {
        let due = self
            .board()
            .take_reroutes_due(tokio::time::Instant::now(), DUE_EVERY);
        if due.is_empty() {
            return;
        }
        let waiting = self.teams_waiting_for_owner();
        for team in due.iter().filter(|team| waiting.contains(*team)) {
            self.reroute_team(team).await;
        }
    }

    /// Routes task `id` again for `why`; whether it changed.
    pub(in crate::team) async fn route_task_again(self: &Arc<Self>, id: &str, why: Again) -> bool {
        let team = self
            .board()
            .get(id)
            .and_then(|entry| entry.role().map(|(team, _)| team.to_owned()));
        match team {
            Some(team) => !self
                .route_again(&team, &[id.to_owned()], why)
                .await
                .is_empty(),
            None => false,
        }
    }

    /// Routes `ids` of `team` again, moves those that go elsewhere, and settles the cards; the
    /// tasks that changed.
    async fn route_again(self: &Arc<Self>, team: &str, ids: &[String], why: Again) -> Vec<String> {
        let _rerouting = REROUTING.lock().await;
        let Some(found) = self.role_team(team).await else {
            return Vec::new();
        };
        let reading = self.routing_reading(team).await;
        let decided: Vec<Decided> = {
            let board = self.board();
            let tally = Tally::of(&board);
            let chain = Chain::new(&found, &reading.world, &tally, &board, &reading.profiles);
            ids.iter()
                .filter_map(|id| decide(&board, &chain, id, why))
                .collect()
        };
        let cards = self.cards_for(team, &decided).await;
        let mut changed = Vec::new();
        for decided in decided {
            let card = cards.get(&decided.id).cloned();
            if self
                .apply(team, &found, decided, why, card, &mut changed)
                .await
            {
                self.kick();
            }
        }
        if !changed.is_empty()
            && let Err(error) =
                crate::teams::dispatch::settle(&self.store, &self.events, team, &changed).await
        {
            tracing::warn!(team, code = %error.code, "could not settle the suggestions");
        }
        changed
    }

    /// The card each task waiting for the person goes on, by task: one card per goal and
    /// action, made or joined once for all its tasks, and not touched at all when they are on
    /// it already.
    async fn cards_for(&self, team: &str, decided: &[Decided]) -> HashMap<String, Card> {
        let mut groups: BTreeMap<String, (Option<String>, SuggestionAsk, Vec<&Decided>)> =
            BTreeMap::new();
        for decided in decided {
            let Routed::NeedsOwner { ask, .. } = &decided.routed else {
                continue;
            };
            let key = serde_json::to_string(&(&decided.goal, &ask.action)).unwrap_or_default();
            groups
                .entry(key)
                .or_insert_with(|| (decided.goal.clone(), ask.clone(), Vec::new()))
                .2
                .push(decided);
        }
        let mut cards = HashMap::new();
        for (goal, ask, members) in groups.into_values() {
            let jobs: Vec<String> = members.iter().map(|decided| decided.id.clone()).collect();
            let card = match self.card_holding(&members, &ask).await {
                Some(card) => Some(card),
                None => crate::teams::dispatch::suggest(
                    &self.store,
                    &self.events,
                    team,
                    goal,
                    ask.kind,
                    jobs.clone(),
                    ask.action.clone(),
                )
                .await
                .inspect_err(|error| {
                    tracing::warn!(team, code = %error.code, "could not make a suggestion");
                })
                .ok()
                .map(|card| Card {
                    is_asking: card.state == TeamSuggestionState::Open,
                    id: card.id,
                }),
            };
            if let Some(card) = card {
                for job in jobs {
                    cards.insert(job, card.clone());
                }
            }
        }
        cards
    }

    /// The card all of `members` already wait on, when it still asks for `ask` (open, or
    /// dismissed and so kept quiet) and lists them all.
    async fn card_holding(&self, members: &[&Decided], ask: &SuggestionAsk) -> Option<Card> {
        let id = members
            .first()?
            .old
            .as_ref()
            .filter(|old| old.step == TeamFallbackStep::NeedsOwner)?
            .suggestion
            .clone()?;
        let is_same_card = members.iter().all(|decided| {
            decided
                .old
                .as_ref()
                .and_then(|old| old.suggestion.as_deref())
                == Some(id.as_str())
        });
        if !is_same_card {
            return None;
        }
        let wanted = id.clone();
        let record = self
            .store
            .call(move |store| store.team_suggestion(&wanted))
            .await
            .ok()
            .flatten()?;
        let card: TeamSuggestion = serde_json::from_str(&record.body).ok()?;
        let is_live = matches!(record.state.as_str(), "open" | "dismissed");
        let lists_all = members
            .iter()
            .all(|decided| card.jobs.contains(&decided.id));
        (is_live && lists_all && card.action == ask.action).then(|| Card {
            id,
            is_asking: record.state == "open",
        })
    }

    /// Puts one task where routing decided, unless it changed meanwhile (started, placed by
    /// the person, moved); whether it moved.
    async fn apply(
        self: &Arc<Self>,
        team: &str,
        found: &cm_proto::Team,
        decided: Decided,
        why: Again,
        card: Option<Card>,
        changed: &mut Vec<String>,
    ) -> bool {
        let Decided {
            id,
            role,
            goal: _,
            eligibility,
            old,
            routed,
        } = decided;
        let (mut placement, action) = match routed {
            Routed::Placed(placement) => (placement, None),
            Routed::NeedsOwner { placement, ask } => (placement, Some(ask.action)),
            Routed::Lead(_) => return false,
        };
        // Only a role emptied under it, or named without anyone, is where a task comes from.
        if why != Again::Unplaced && placement.from_role.as_deref() == Some(role.as_str()) {
            placement.from_role = old.as_ref().and_then(|old| old.from_role.clone());
        }
        let is_asking = card.as_ref().is_some_and(|card| card.is_asking);
        if action.is_some() {
            placement.suggestion = card.map(|card| card.id);
        }
        let is_same = old.as_ref().is_some_and(|old| {
            old.step == placement.step
                && old.role == placement.role
                && old.suggestion == placement.suggestion
                && old.kind == placement.kind
                && old.worker == placement.worker
                && !old.is_pinned
        });
        if is_same {
            // Nothing better now: it waits again before the next try.
            let mut board = self.board();
            let waits = board.waits_mut(&id);
            waits.unplaced = None;
            waits.borrowed = None;
            return false;
        }
        let to = placement.role.clone().unwrap_or_else(|| role.clone());
        let moves = to != role;
        let new_role = found.roles.iter().find(|found| found.id == to);
        let eligibility = match new_role {
            Some(new_role) => eligibility_in(&eligibility, new_role),
            None => TeamEligibility {
                kinds: eligibility.kinds.clone(),
                ..TeamEligibility::default()
            },
        };
        let was_waiting = old
            .as_ref()
            .is_some_and(|old| old.step == TeamFallbackStep::NeedsOwner);
        let step = placement.step;
        // Only a card that asks the person is news: one they dismissed stays quiet.
        let new_card = placement
            .suggestion
            .clone()
            .filter(|_| is_asking)
            .filter(|card| old.as_ref().and_then(|old| old.suggestion.as_ref()) != Some(card));
        {
            let mut board = self.board();
            let Some(entry) = board.get_mut(&id) else {
                return false;
            };
            // It may have started, been placed by the person or moved since it was routed.
            let is_as_routed = may_move(entry.job.state, why)
                && entry.role() == Some((team, role.as_str()))
                && entry
                    .job
                    .place
                    .as_ref()
                    .and_then(|place| place.placement.as_ref())
                    == old.as_ref();
            if !is_as_routed {
                return false;
            }
            if moves {
                let is_unplaced = has_no_worktree(entry);
                to_role(entry, to.clone(), is_unplaced);
                if entry.avoid.is_some() {
                    entry.avoid_cause = Some(TeamHandoverCause::Rerouted);
                }
            }
            entry.job.eligibility = eligibility;
            if let Some(place) = entry.job.place.as_mut() {
                place.placement = Some(placement);
            }
            board.forget_waits(&id);
        }
        if self.change(&id, true, |_| {}).await.is_none() {
            return false;
        }
        self.keep_dispatch(&id).await;
        changed.push(id.clone());
        tracing::info!(job = id, from = role, to, ?step, "a task was routed again");
        if moves || (was_waiting && step != TeamFallbackStep::NeedsOwner) {
            // Named only when it left that role for having nobody who could take it: not
            // when it stays, nor when the person or 監工 asked for something else.
            let had_nobody = moves && matches!(why, Again::Owner | Again::Unplaced);
            self.add_job_activity(
                &id,
                TeamActivityWhat::Rerouted {
                    from: had_nobody.then_some(role),
                    step,
                },
            )
            .await;
        }
        if let (Some(suggestion), Some(action)) = (new_card, action) {
            self.add_job_activity(&id, TeamActivityWhat::Suggested { suggestion, action })
                .await;
        }
        true
    }

    /// Every team with tasks waiting for the person.
    fn teams_waiting_for_owner(&self) -> BTreeSet<String> {
        self.board()
            .entries()
            .filter(|entry| {
                may_move(entry.job.state, Again::Owner)
                    && Said::of(entry).step == Some(TeamFallbackStep::NeedsOwner)
            })
            .filter_map(|entry| entry.role().map(|(team, _)| team.to_owned()))
            .collect()
    }

    /// Routes again the tasks waiting for the person once as the daemon starts, then whenever
    /// a team or the workers' profiles change, until the daemon stops.
    pub(in crate::team) fn follow_dispatch(self: &Arc<Self>) {
        let team = Arc::clone(self);
        let mut events = self.events.subscribe();
        let mut changes = self.linux.teams().map(|teams| teams.subscribe());
        tokio::spawn(async move {
            let mut is_due = true;
            loop {
                if team.is_closing() {
                    return;
                }
                if is_due {
                    for waiting in team.teams_waiting_for_owner() {
                        team.reroute_team(&waiting).await;
                    }
                    team.kick();
                }
                let teams_changed = async {
                    match changes.as_mut() {
                        Some(changes) => changes.changed().await.is_ok(),
                        None => std::future::pending().await,
                    }
                };
                is_due = tokio::select! {
                    changed = teams_changed => {
                        if !changed {
                            changes = None;
                        }
                        changed
                    }
                    event = events.recv() => match event {
                        Ok(Event::TeamsProfiles(_)) => true,
                        Ok(_) => false,
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => true,
                        Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
                    },
                    () = tokio::time::sleep(IDLE_TICK) => false,
                };
            }
        });
    }
}

/// Whether a task in `state` may be routed again for `why`: one that waits; also one paused
/// while it waits for the person, and one paused or failed the person unpins. Never one that
/// runs or waits for an answer.
fn may_move(state: TeamJobState, why: Again) -> bool {
    match why {
        Again::Owner => is_waiting(state) || state == TeamJobState::Paused,
        Again::Unpinned => {
            is_waiting(state) || matches!(state, TeamJobState::Paused | TeamJobState::Failed)
        }
        Again::Unplaced | Again::Changed => is_waiting(state),
    }
}

/// Where routing puts task `id` again for `why`, when it may move.
fn decide(board: &Board, chain: &Chain<'_>, id: &str, why: Again) -> Option<Decided> {
    let entry = board.get(id)?;
    let (_, role) = entry.role()?;
    let said = Said::of(entry);
    let is_allowed = match why {
        Again::Owner => said.step == Some(TeamFallbackStep::NeedsOwner),
        Again::Unplaced => said.may_reroute() && said.step != Some(TeamFallbackStep::NeedsOwner),
        Again::Changed => said.may_reroute(),
        Again::Unpinned => true,
    };
    if !is_allowed || !may_move(entry.job.state, why) {
        return None;
    }
    let place = entry.job.place.as_ref()?;
    let named = match why {
        Again::Changed => matches!(said.step, None | Some(TeamFallbackStep::Named)),
        Again::Unpinned => said.kind.is_none(),
        Again::Owner | Again::Unplaced => false,
    };
    // Without a kind of its own, the kind it was routed by.
    let mut work = place.work.clone().unwrap_or_default();
    work.kind = work.kind.or(said.kind);
    let ask = RouteAsk {
        role: named.then_some(role),
        worker: None,
        work: Some(&work),
        risk: entry.job.risk,
        eligibility: Some(&entry.job.eligibility),
        model: entry.order.model.as_deref(),
        is_from_lead: false,
    };
    let routed = chain
        .route(&ask, (!named).then_some(role))
        .inspect_err(|problem| {
            tracing::info!(job = id, problem, "a task could not be routed again");
        })
        .ok()?;
    Some(Decided {
        id: id.to_owned(),
        role: role.to_owned(),
        goal: place.goal.clone(),
        eligibility: entry.job.eligibility.clone(),
        old: place.placement.clone(),
        routed,
    })
}
