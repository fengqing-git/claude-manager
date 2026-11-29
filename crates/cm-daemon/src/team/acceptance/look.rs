//! One look at the waiting news: what each conversation calls for now, and the reviews that
//! start because of it.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::{TeamAcceptanceState, TeamJobState, TeamNotification, TeamRisk};
use jiff::Timestamp;
use tokio::sync::watch;
use tokio::time::Instant;

use super::batch;
use super::host::{Host, Place};
use super::plan::{self, Hold, JobFacts, LeaderFacts, Next};
use super::run::{self, Batch, Stop, jobs_of};
use super::told;
use crate::team::Team;
use crate::team::board::Entry;

/// How soon a conversation open elsewhere is asked about again.
const RECHECK_OPEN: Duration = Duration::from_secs(2 * 60);
/// How soon after a place could not say whether it has the conversation open.
const RECHECK_UNSURE: Duration = Duration::from_secs(60);

/// One conversation's waiting news.
struct Group {
    conversation: String,
    leader: InstanceId,
    notes: Vec<TeamNotification>,
}

impl Team {
    /// Looks at what waits and starts what is due; says when to look again by itself.
    pub(super) async fn look(self: &Arc<Self>, host: &Arc<dyn Host>) -> Option<Instant> {
        // A window opened a conversation under review, or Claude Desktop opened where one of
        // its conversations is under review: it is the person's now.
        self.stop_reviews(Stop::Handover);
        self.stop_reviews_in_desktop(host.as_ref());
        if self.is_closing() {
            return None;
        }
        let mut groups = groups(self.notifications().await);
        // A team goal's main conversation hears its news from 監工's own host (part C).
        groups.retain(|group| !self.is_goal_session(&group.conversation));
        let jobs = self.job_facts(&groups);
        let mut leaders = HashMap::new();
        for group in &groups {
            if let std::collections::hash_map::Entry::Vacant(vacant) = leaders.entry(group.leader) {
                vacant.insert(self.leader_facts(group.leader, host.as_ref()).await);
            }
        }
        let watched: HashSet<String> = groups
            .iter()
            .map(|group| group.conversation.clone())
            .filter(|conversation| self.is_watched(conversation))
            .collect();
        let now = Instant::now();
        let decisions: Vec<(Group, Next)> = {
            let mut guard = self.acceptance();
            let state = &mut *guard;
            let present: HashSet<u64> = groups
                .iter()
                .flat_map(|group| group.notes.iter().map(|note| note.id))
                .collect();
            state.seen.retain(|id, _| present.contains(id));
            for id in &present {
                state.seen.entry(*id).or_insert(now);
            }
            let timing = state.timing;
            let mut decisions = Vec::with_capacity(groups.len());
            for group in groups {
                let mut leader = leaders.get(&group.leader).cloned().unwrap_or(LeaderFacts {
                    is_factory_running: false,
                    has_tools: false,
                    is_ready: false,
                    is_desktop_open: false,
                    reviews: 0,
                    digest: Duration::ZERO,
                    digest_tasks: 1,
                });
                leader.reviews = state.reviews_of(group.leader);
                let is_watched = watched.contains(&group.conversation);
                let known = state
                    .conversations
                    .entry(group.conversation.clone())
                    .or_default();
                known.memory.is_running = known.stop.is_some();
                if is_watched {
                    // The person is there: the guard counts again from now.
                    known.memory.turns.clear();
                }
                let next = plan::next(
                    &group.notes,
                    &jobs,
                    &leader,
                    &mut known.memory,
                    &state.seen,
                    is_watched,
                    timing,
                    now,
                );
                decisions.push((group, next));
            }
            decisions
        };
        let mut due: Option<Instant> = None;
        let mut looked = HashSet::new();
        for (group, next) in decisions {
            looked.insert(group.conversation.clone());
            // Open elsewhere is asked again as a review starts, so that hold is not churned;
            // nothing holds a conversation in Claude Desktop once Claude Desktop is closed.
            let is_desktop_open = leaders
                .get(&group.leader)
                .is_some_and(|leader| leader.is_desktop_open);
            let is_over = |hold: Hold| match hold {
                Hold::OpenElsewhere => false,
                Hold::InDesktop => !is_desktop_open,
                _ => true,
            };
            let again = match next {
                Next::Nothing => {
                    self.unhold(&group.conversation, |_| true);
                    None
                }
                Next::Wait { until, hold: None } => {
                    // What the plan held for no longer applies.
                    self.unhold(&group.conversation, is_over);
                    until
                }
                Next::Wait {
                    until,
                    hold: Some(hold),
                } => {
                    self.hold(
                        group.leader,
                        &group.conversation,
                        jobs_of(&group.notes),
                        hold,
                    );
                    until
                }
                Next::Start { notes, folder } => {
                    // What the plan held for is over; clients hear so before the review starts.
                    self.unhold(&group.conversation, is_over);
                    let name = self.leader_name(group.leader).await;
                    self.try_start(host, &group, notes, folder, &jobs, name)
                        .await
                }
            };
            due = earliest(due, again);
        }
        let stale: Vec<String> = self
            .acceptance()
            .conversations
            .iter()
            .filter(|(id, known)| known.hold.is_some() && !looked.contains(*id))
            .map(|(id, _)| id.clone())
            .collect();
        for conversation in stale {
            self.unhold(&conversation, |_| true);
        }
        // Conversations with nothing left to remember are forgotten.
        self.acceptance().conversations.retain(|id, known| {
            looked.contains(id)
                || known.stop.is_some()
                || known.hold.is_some()
                || known.memory.retry_at.is_some_and(|at| at > now)
                || known.memory.turns_since(now) > 0
        });
        due
    }

    /// What the plan needs of each task with news, read from the board at once.
    fn job_facts(&self, groups: &[Group]) -> HashMap<String, JobFacts> {
        let board = self.board();
        let mut state = self.acceptance();
        // A task's check stops making its review urgent once it no longer waits for one.
        state.urgent.retain(|job| {
            board
                .get(job)
                .is_some_and(|entry| is_awaiting_review(entry.job.state))
        });
        groups
            .iter()
            .flat_map(|group| group.notes.iter())
            .filter_map(|note| {
                let entry = board.get(&note.job)?;
                let is_urgent = state.urgent.contains(&note.job);
                Some((note.job.clone(), facts_of(entry, is_urgent)))
            })
            .collect()
    }

    async fn leader_facts(&self, leader: InstanceId, host: &dyn Host) -> LeaderFacts {
        let is_factory_running = self
            .settings(leader)
            .await
            .is_ok_and(|settings| settings.factory_running);
        let policy = self
            .store
            .call(move |store| store.team_review_policy(leader))
            .await
            .unwrap_or_default();
        LeaderFacts {
            is_factory_running,
            has_tools: self.admits(leader).await.is_ok(),
            is_ready: host.is_ready(leader),
            is_desktop_open: host.is_desktop_open(leader),
            reviews: 0,
            digest: Duration::from_secs(u64::from(policy.digest_minutes) * 60),
            digest_tasks: usize::try_from(policy.digest_tasks)
                .unwrap_or(usize::MAX)
                .max(1),
        }
    }

    async fn leader_name(&self, leader: InstanceId) -> String {
        self.store
            .call(move |store| store.instance(leader))
            .await
            .ok()
            .flatten()
            .map_or_else(
                || leader.to_string(),
                |instance| instance.name.as_str().to_owned(),
            )
    }

    /// Starts a review unless the conversation is open somewhere; says when to ask again.
    async fn try_start(
        self: &Arc<Self>,
        host: &Arc<dyn Host>,
        group: &Group,
        notes: Vec<TeamNotification>,
        folder: PathBuf,
        jobs: &HashMap<String, JobFacts>,
        leader_name: String,
    ) -> Option<Instant> {
        let conversation = &group.conversation;
        let open = host.open_in(conversation.clone()).await;
        let now = Instant::now();
        let recheck = match &open {
            Ok(None) => None,
            Ok(Some(_)) => Some(now + RECHECK_OPEN),
            Err(_) => Some(now + RECHECK_UNSURE),
        };
        if let Some(at) = recheck {
            if let Some(known) = self.acceptance().conversations.get_mut(conversation) {
                known.memory.retry_at = Some(at);
            }
            if let Ok(Some(place)) = open {
                let (place, hold) = match place {
                    Place::ThisComputer => ("this computer".to_owned(), Hold::OpenElsewhere),
                    Place::Account(account) => (account.to_string(), Hold::OpenElsewhere),
                    Place::Desktop(account) => {
                        (format!("Claude Desktop of {account}"), Hold::InDesktop)
                    }
                };
                tracing::info!(leader = %group.leader, conversation, place, "a conversation with tasks to review is open elsewhere; it waits for whoever has it");
                self.hold(group.leader, conversation, jobs_of(&group.notes), hold);
            }
            return Some(at);
        }
        // No longer open elsewhere: clients drop that hold as the review starts.
        self.unhold(conversation, |hold| {
            matches!(hold, Hold::OpenElsewhere | Hold::InDesktop)
        });
        let entries: Vec<batch::Entry<'_>> = notes
            .iter()
            .map(|note| batch::Entry {
                note,
                branch: jobs.get(&note.job).map(|job| job.branch.as_str()),
            })
            .collect();
        let batch = Batch {
            leader: group.leader,
            leader_name,
            conversation: conversation.clone(),
            folder,
            message: batch::message(&entries, Timestamp::now()),
            notes,
        };
        let (stop, mut stopping) = watch::channel(None);
        let started_at = Timestamp::now();
        {
            let is_watched = self.is_watched(conversation);
            let mut state = self.acceptance();
            let known = state.conversations.entry(conversation.clone()).or_default();
            if is_watched || known.stop.is_some() || self.is_closing() {
                return None;
            }
            known.stop = Some(stop);
            known.leader = Some(group.leader);
            known.in_desktop = batch
                .notes
                .iter()
                .any(|note| jobs.get(&note.job).is_some_and(|job| job.from_desktop));
            known.hold = None;
            known.started_at = Some(started_at);
            known.memory.turns.push_back(now);
        }
        let mut acceptance = told(group.leader, conversation, TeamAcceptanceState::Running);
        acceptance.jobs = batch.jobs();
        acceptance.started_at = Some(started_at);
        self.set_acceptance(acceptance);
        tracing::info!(
            leader = %group.leader,
            conversation,
            jobs = batch.jobs().len(),
            notes = batch.notes.len(),
            "a background review started"
        );
        let (team, host) = (Arc::clone(self), Arc::clone(host));
        self.runs.spawn(async move {
            let ended = run::review(&host, &batch, &mut stopping, async || {
                team.taken(&batch).await;
            })
            .await;
            team.reviewed(&batch, ended).await;
        });
        None
    }
}

fn groups(notes: Vec<TeamNotification>) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for note in notes {
        let Some(conversation) = note.conversation.clone() else {
            continue;
        };
        match groups
            .iter_mut()
            .find(|group| group.conversation == conversation)
        {
            // A conversation is one main account's; news of another's stays with the app.
            Some(group) if group.leader == note.leader => group.notes.push(note),
            Some(_) => {}
            None => groups.push(Group {
                conversation,
                leader: note.leader,
                notes: vec![note],
            }),
        }
    }
    for group in &mut groups {
        group.notes.sort_by_key(|note| (note.created_at, note.id));
    }
    groups
}

fn earliest(left: Option<Instant>, right: Option<Instant>) -> Option<Instant> {
    match (left, right) {
        (Some(left), Some(right)) => Some(left.min(right)),
        (left, right) => left.or(right),
    }
}

/// A task waits for its main account's review (待驗收) once its worker reported.
pub(super) fn is_awaiting_review(state: TeamJobState) -> bool {
    state == TeamJobState::Review
}

fn facts_of(entry: &Entry, is_urgent: bool) -> JobFacts {
    JobFacts {
        is_awaiting_review: is_awaiting_review(entry.job.state),
        is_failed: entry.job.state == TeamJobState::Failed,
        is_blocked: entry
            .job
            .waiting
            .as_ref()
            .is_some_and(|waiting| waiting.reason == cm_proto::TeamWaitReason::DependencyDropped),
        is_urgent: is_urgent || entry.job.risk == TeamRisk::High,
        branch: entry.job.branch.clone(),
        from_desktop: entry.job.from_desktop,
        // Claude Code finds a conversation by the folder it started in.
        folder: entry
            .order
            .origin_cwd
            .as_deref()
            .map(PathBuf::from)
            .or_else(|| entry.repository()),
    }
}
