//! Recording what each finished team task says about the member it counts for (成績,
//! `docs/team-dispatch.md`〈成績〉, part A3): from the task's history, its member's turn (rounds,
//! first pass, run time), kept with `Store::add_team_outcome`. The arithmetic and the reading
//! are `crate::teams::outcomes`.
//!
//! Only the quality of the work counts: acceptance, and escalation at level 2 (handed away) or
//! 3 (failed). A run that failed for the network, a limit, a sign-in or the member's Linux, a
//! pause, a member leaving, a cancelled or deleted task count for nothing; nor do review tasks,
//! tasks without a kind and tasks from before teams.

use cm_proto::{
    ProfileClass, TeamCheckOutcome, TeamHistoryEntry, TeamVerdict, TeamWorker, WorkKind,
};
use cm_store::{TeamOutcomeDelta, TeamWorkerRecord};
use jiff::Timestamp;

use super::Team;
use super::board::Entry;
use super::finish::worker_key;
use super::scheduler::plan::WorkerKey;

/// Why a task's member is credited now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::team) enum Credit {
    /// The task was accepted (by 監工, the person or Claude Manager): its last member's turn.
    Accepted,
    /// It was handed away from its member at escalation level 2: a failure for that member.
    EscalatedAway,
    /// It failed at escalation level 3: a failure for its last member.
    FailedEscalated,
}

/// What the board says of a task about to be credited.
#[derive(Debug, Clone)]
struct Due {
    kind: WorkKind,
    /// The member on it (or the one it left) when its history names nobody who ran it.
    member: Option<WorkerKey>,
    /// The model it runs on now: the one its last run reported, else the one chosen for it.
    model: Option<String>,
    /// The member it was handed away from at level 2, which ends that member's turn.
    handed_from: Option<WorkerKey>,
}

/// One member's turn on a task, read from its history.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::team) struct Turn {
    /// 1, plus each time it was sent back (by anyone).
    pub(in crate::team) rounds: u32,
    /// A check after one of its runs failed or ran out of time.
    pub(in crate::team) has_failed_check: bool,
    /// Its runs' time.
    pub(in crate::team) seconds: u64,
    /// This turn was credited before: accepted, or failed at level 3, earlier.
    pub(in crate::team) is_credited: bool,
}

impl Team {
    /// Credits the outcome of task `id` to the member it counts for (none for a task without a
    /// kind, a review task, or a member that is gone). Called once the task is accepted
    /// (`orders/review.rs`) and before an escalation hands it away or fails it
    /// (`escalation.rs`), so the history holds the acceptance but not the escalation.
    pub(in crate::team) async fn credit_outcome(&self, id: &str, credit: Credit) {
        let Some(due) = self.board().get(id).and_then(due_of) else {
            return;
        };
        let Ok(entries) = self.history_entries(id).await else {
            tracing::warn!(
                job = id,
                "could not read a task's history to record its outcome"
            );
            return;
        };
        let Some(member) = last_runner(&entries).or_else(|| due.member.clone()) else {
            return;
        };
        let Some(turn) = turn(&entries, &member, due.handed_from.as_ref(), credit) else {
            return;
        };
        if turn.is_credited {
            return;
        }
        let Some(class) = self.class_of(&member, due.model.as_deref()).await else {
            return;
        };
        let delta = delta(&member, class, due.kind, credit, &turn, Timestamp::now());
        let kept = self
            .store
            .call(move |store| store.add_team_outcome(&delta))
            .await;
        match kept {
            Ok(true) => tracing::info!(job = id, ?credit, "a task's outcome was recorded"),
            Ok(false) => {}
            Err(error) => {
                tracing::warn!(job = id, code = %error.code, "could not record a task's outcome");
            }
        }
    }

    /// The class of the model `member` ran on (its own default when `model` is `None`);
    /// `None` for a worker that is gone.
    async fn class_of(&self, member: &WorkerKey, model: Option<&str>) -> Option<ProfileClass> {
        let known = crate::teams::profiles::known(&self.store).await.ok()?;
        let worker = cm_proto::TeamMemberRef::from(member);
        let (facts, _) = known.iter().find(|(facts, _)| facts.worker == worker)?;
        Some(ProfileClass::of(
            facts.engine,
            model.or(facts.model.as_deref()),
        ))
    }
}

/// What the board says of task `entry` for its outcome; `None` when it counts for nothing.
fn due_of(entry: &Entry) -> Option<Due> {
    let place = entry.job.place.as_ref()?;
    if place.role.is_none() || place.is_legacy || place.flow.reviews.is_some() {
        return None;
    }
    let kind = place.work.as_ref().and_then(|work| work.kind).or_else(|| {
        place
            .placement
            .as_ref()
            .and_then(|placement| placement.kind)
    })?;
    let handed_from = place
        .flow
        .escalation
        .as_ref()
        .filter(|escalation| escalation.level == 2)
        .and_then(|escalation| escalation.from.as_ref())
        .map(|from| WorkerKey::from(&from.worker));
    Some(Due {
        kind,
        member: worker_key(entry).or_else(|| entry.avoid.clone()),
        model: entry.job.model.clone(),
        handed_from,
    })
}

fn key_of(worker: &TeamWorker) -> Option<WorkerKey> {
    match (worker.helper, &worker.agent) {
        (Some(account), _) => Some(WorkerKey::Account(account)),
        (None, Some(agent)) => Some(WorkerKey::Agent(agent.clone())),
        (None, None) => None,
    }
}

/// The member whose run came last.
fn last_runner(entries: &[TeamHistoryEntry]) -> Option<WorkerKey> {
    entries.iter().rev().find_map(|entry| match entry {
        TeamHistoryEntry::Attempt(attempt) => key_of(&attempt.worker),
        _ => None,
    })
}

/// `member`'s turn on the task whose history is `entries`: from its first run since the task
/// last came to it (another member ran it, or it was handed away from `member` at level 2,
/// `handed_from`) up to what is credited now. For an acceptance, up to the last one, which is
/// the acceptance credited; one before it in the turn means the turn was credited already, as
/// does a level 3 failure. `None` when the member never ran it.
pub(in crate::team) fn turn(
    entries: &[TeamHistoryEntry],
    member: &WorkerKey,
    handed_from: Option<&WorkerKey>,
    credit: Credit,
) -> Option<Turn> {
    let end = match credit {
        Credit::Accepted => entries
            .iter()
            .rposition(|entry| {
                matches!(entry, TeamHistoryEntry::Review(review) if review.verdict == TeamVerdict::Accepted)
            })
            .unwrap_or(entries.len()),
        Credit::EscalatedAway | Credit::FailedEscalated => entries.len(),
    };
    let entries = &entries[..end];
    let mut start = None;
    for (index, entry) in entries.iter().enumerate() {
        match entry {
            TeamHistoryEntry::Attempt(attempt) => {
                if key_of(&attempt.worker).as_ref() == Some(member) {
                    start.get_or_insert(index);
                } else {
                    start = None;
                }
            }
            TeamHistoryEntry::Escalated(escalated)
                if escalated.level == 2
                    && handed_from == Some(member)
                    && key_of(&escalated.from).as_ref() == Some(member) =>
            {
                start = None;
            }
            _ => {}
        }
    }
    let turn = &entries[start?..];
    let mut read = Turn {
        rounds: 1,
        has_failed_check: false,
        seconds: 0,
        is_credited: false,
    };
    for entry in turn {
        match entry {
            TeamHistoryEntry::Attempt(attempt) => {
                let ran = attempt.ended_at.duration_since(attempt.started_at);
                read.seconds = read
                    .seconds
                    .saturating_add(u64::try_from(ran.as_secs()).unwrap_or(0));
            }
            TeamHistoryEntry::Review(review) => match review.verdict {
                TeamVerdict::SentBack => read.rounds = read.rounds.saturating_add(1),
                TeamVerdict::Accepted => read.is_credited = true,
            },
            TeamHistoryEntry::Check(check)
                if matches!(
                    check.outcome,
                    TeamCheckOutcome::Failed | TeamCheckOutcome::TimedOut
                ) =>
            {
                read.has_failed_check = true;
            }
            TeamHistoryEntry::Escalated(escalated) if escalated.level >= 3 => {
                read.is_credited = true;
            }
            _ => {}
        }
    }
    Some(read)
}

/// The outcome `credit` makes of `member`'s `turn` (`docs/team-dispatch.md`〈記給誰、記什麼〉).
pub(in crate::team) fn delta(
    member: &WorkerKey,
    class: ProfileClass,
    kind: WorkKind,
    credit: Credit,
    turn: &Turn,
    at: Timestamp,
) -> TeamOutcomeDelta {
    let is_accepted = credit == Credit::Accepted;
    TeamOutcomeDelta {
        worker: match member {
            WorkerKey::Account(account) => TeamWorkerRecord::Account(*account),
            WorkerKey::Agent(agent) => TeamWorkerRecord::Agent(agent.clone()),
        },
        class: crate::teams::convert::word(&class),
        kind: crate::teams::convert::word(&kind),
        is_accepted,
        is_first_pass: is_accepted && turn.rounds == 1 && !turn.has_failed_check,
        rounds: turn.rounds,
        seconds: if is_accepted { turn.seconds } else { 0 },
        at,
    }
}

#[cfg(test)]
#[path = "outcomes_tests.rs"]
mod tests;
