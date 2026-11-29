//! Changing tasks: every change is told to clients (`team.job`) and to `wait`, and state
//! changes are stored. Pause, resume, reply and cancel, from the tools and from the app.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::{
    Event, TeamCancelled, TeamHistoryEntry, TeamJob, TeamJobState, TeamNotificationKind,
    TeamSpeaker,
};
use jiff::Timestamp;
use tokio::sync::watch;
use tokio::time::Instant;

use super::Team;
use super::board::{self, Entry, Room, Wish};
use super::limits::{FINISHED_KEPT, STEP_EVENT_EVERY};
use super::live::images::Image;
use super::orders;
use super::runner::{self, Start};
use super::{report, stream};

pub(super) const CONTINUE: &str = "Continue the task you were working on.";
/// Why an agent's task cannot go on now while this Mac is close to its limit of open files.
const AGENTS_HELD: &str = "this Mac is close to its limit of open files, so agents on it start \
     nothing new until it falls back; try again later";

/// A message that makes a helper work on its task again.
pub(super) struct Sent {
    /// `None` asks it to go on.
    pub(super) text: Option<String>,
    pub(super) from: TeamSpeaker,
    pub(super) images: Vec<Image>,
    /// The transcript's ids of the user's messages it carries, already recorded.
    pub(super) carried: Vec<String>,
}

impl Sent {
    pub(super) fn words(text: Option<String>, from: TeamSpeaker) -> Self {
        Self {
            text,
            from,
            images: Vec::new(),
            carried: Vec::new(),
        }
    }
}

/// Why a task cannot do what was asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Refusal {
    Unknown,
    NotNow(String),
    /// Like `NotNow`, with a reason from a fixed vocabulary the app words itself
    /// (`team.reassign`: `docs/role-teams.md`〈手動換人〉).
    Coded {
        text: String,
        reason: &'static str,
    },
}

impl Refusal {
    /// The refusal in words, for Claude.
    pub(super) fn text(self) -> Option<String> {
        match self {
            Self::Unknown => None,
            Self::NotNow(text) | Self::Coded { text, .. } => Some(text),
        }
    }
}

impl Team {
    pub(super) fn publish(&self, job: TeamJob) {
        self.events.publish(Event::TeamJob(Box::new(job)));
        self.changes
            .send_modify(|changes| *changes = changes.wrapping_add(1));
    }

    /// Changes a task in memory and tells everyone; `is_saved` also stores it.
    pub(super) async fn change(
        &self,
        id: &str,
        is_saved: bool,
        edit: impl FnOnce(&mut Entry),
    ) -> Option<TeamJob> {
        let job = {
            let mut board = self.board();
            let entry = board.get_mut(id)?;
            edit(entry);
            entry.job.updated_at = Timestamp::now();
            self.view(entry)
        };
        self.publish(job.clone());
        if is_saved {
            self.save(id).await;
        }
        Some(job)
    }

    pub(super) async fn save(&self, id: &str) {
        let _saving = self.saving.lock().await;
        let Some(record) = self.board().get(id).map(Entry::record) else {
            return;
        };
        if let Err(error) = self
            .store
            .call(move |store| store.save_team_job(&record))
            .await
        {
            tracing::warn!(job = id, code = %error.code, "could not store a task");
        }
    }

    /// The latest step; clients hear of it at most once a second.
    pub(super) fn step(&self, id: &str, step: String) {
        let job = {
            let mut board = self.board();
            let Some(entry) = board.get_mut(id) else {
                return;
            };
            entry.job.step = Some(step);
            entry.job.updated_at = Timestamp::now();
            let now = Instant::now();
            if entry
                .step_sent_at
                .is_some_and(|sent| now.duration_since(sent) < STEP_EVENT_EVERY)
            {
                entry.is_step_unsent = true;
                return;
            }
            entry.step_sent_at = Some(now);
            entry.is_step_unsent = false;
            self.view(entry)
        };
        self.publish(job);
    }

    /// Tells clients a step that was held back, once its second has passed.
    pub(super) fn flush_step(&self, id: &str) {
        let job = {
            let mut board = self.board();
            let Some(entry) = board.get_mut(id) else {
                return;
            };
            let now = Instant::now();
            let is_due = entry.is_step_unsent
                && entry
                    .step_sent_at
                    .is_none_or(|sent| now.duration_since(sent) >= STEP_EVENT_EVERY);
            if !is_due {
                return;
            }
            entry.step_sent_at = Some(now);
            entry.is_step_unsent = false;
            self.view(entry)
        };
        self.publish(job);
    }

    /// Starts a run that owns the task from now on.
    pub(super) fn spawn_run(self: &Arc<Self>, id: &str, start: Start) {
        let (wish, wishes) = watch::channel(Wish::Run);
        if let Some(entry) = self.board().get_mut(id) {
            entry.wish = Some(wish);
            entry.job.run_started_at = Some(Timestamp::now());
            entry.job.run_ended_at = None;
        }
        let team = Arc::clone(self);
        let id = id.to_owned();
        self.runs
            .spawn(async move { runner::run(team, id, start, wishes).await });
    }

    /// Keeps a report in the main account's folder as soon as it arrives.
    pub(super) async fn keep_report(&self, id: &str, text: &str) {
        let Some(folder) = self.task_folder(id) else {
            return;
        };
        let (job, text) = (id.to_owned(), text.to_owned());
        let saved = tokio::task::spawn_blocking(move || report::save(&folder, &job, &text)).await;
        if !matches!(saved, Ok(Ok(()))) {
            tracing::warn!(job = id, "could not keep a task report");
        }
    }

    /// Keeps `leader`'s most recent finished tasks. A task the database still had as finished
    /// but that runs again here (a reply just started) stays, and its row comes back.
    pub(super) async fn prune(&self, leader: InstanceId) {
        let removed = self
            .store
            .call(move |store| store.prune_team_jobs(leader, FINISHED_KEPT))
            .await;
        match removed {
            Ok(removed) => self.pruned(removed).await,
            Err(error) => {
                tracing::warn!(%leader, code = %error.code, "could not clear old tasks");
            }
        }
    }

    /// The same for a team's tasks: it keeps its newest finished ones.
    pub(super) async fn prune_team(&self, team: &str) {
        let id = team.to_owned();
        let removed = self
            .store
            .call(move |store| store.prune_team_tasks(&id, FINISHED_KEPT))
            .await;
        match removed {
            Ok(removed) => self.pruned(removed).await,
            Err(error) => {
                tracing::warn!(team, code = %error.code, "could not clear a team's old tasks");
            }
        }
    }

    /// Forgets tasks the store just cleared, with their reports and transcripts; one that
    /// started again meanwhile is kept again.
    async fn pruned(&self, removed: Vec<String>) {
        let (removed, kept, resolved) = {
            let mut board = self.board();
            let (removed, kept): (Vec<String>, Vec<String>) = removed.into_iter().partition(|id| {
                board
                    .get(id)
                    .is_none_or(|entry| board::is_finished(entry.job.state))
            });
            let mut resolved = Vec::new();
            let mut gone = Vec::new();
            for id in &removed {
                if let Some(entry) = board.remove(id) {
                    resolved.extend(board.forget_dependency(&entry));
                    gone.push((report::task_folder(&self.instances, &entry.job), id.clone()));
                }
            }
            (gone, kept, resolved)
        };
        for id in &kept {
            self.save(id).await;
        }
        self.dependencies_resolved(&resolved).await;
        let ids: Vec<String> = removed.iter().map(|(_, id)| id.clone()).collect();
        self.forget_logs(&ids);
        if !removed.is_empty() {
            self.publish_notifications().await;
        }
        let _ = tokio::task::spawn_blocking(move || {
            for (folder, id) in &removed {
                report::remove(folder, id);
                Self::drop_transcript(folder, id);
            }
        })
        .await;
    }

    /// Tasks whose accepted dependency left the board: kept, told, and looked at again.
    pub(super) async fn dependencies_resolved(&self, ids: &[String]) {
        for id in ids {
            self.change(id, true, |_| {}).await;
        }
        if !ids.is_empty() {
            self.kick();
        }
    }

    pub(super) fn jobs(&self) -> Vec<TeamJob> {
        self.board().jobs_newest_first((self.language)())
    }

    /// Where task `id` keeps its files ([`report::task_folder`]), while it is on the board.
    pub(super) fn task_folder(&self, id: &str) -> Option<std::path::PathBuf> {
        let board = self.board();
        let entry = board.get(id)?;
        Some(report::task_folder(&self.instances, &entry.job))
    }

    pub(super) fn job(&self, id: &str) -> Option<TeamJob> {
        self.board().get(id).map(|entry| self.view(entry))
    }

    /// Each listed task's title by its id, for screens that name a task something else
    /// recorded, such as the folder settings.
    pub(crate) fn titles(&self) -> BTreeMap<String, String> {
        self.board()
            .entries()
            .map(|entry| (entry.job.id.clone(), entry.job.title.clone()))
            .collect()
    }

    pub(super) async fn pause(&self, id: &str) -> Result<TeamJob, Refusal> {
        // One lock: a run that ends meanwhile cannot leave the task pausing for ever.
        let job = {
            let mut board = self.board();
            let entry = board.get_mut(id).ok_or(Refusal::Unknown)?;
            board::may_pause(entry.job.state).map_err(refused)?;
            let wish = entry
                .wish
                .as_ref()
                .ok_or_else(|| refused("the task is not running"))?;
            wish.send_replace(Wish::Pause);
            entry.job.state = TeamJobState::Pausing;
            entry.job.updated_at = Timestamp::now();
            self.view(entry)
        };
        self.publish(job.clone());
        Ok(job)
    }

    /// Cancels a task for `by`. One that runs stops as its step ends (`cancelling` until
    /// then) and its run's end is told; one that waits ends now, and its conversation hears.
    pub(super) async fn cancel(&self, id: &str, by: TeamSpeaker) -> Result<TeamJob, Refusal> {
        {
            let board = self.board();
            let entry = board.get(id).ok_or(Refusal::Unknown)?;
            board::may_cancel(entry.job.state).map_err(refused)?;
        }
        // Kept before a run is told to stop: what its end tells reads who cancelled it.
        self.add_history(
            id,
            TeamHistoryEntry::Cancelled(TeamCancelled {
                by,
                at: Timestamp::now(),
            }),
        )
        .await;
        let is_running = {
            let mut board = self.board();
            let entry = board.get_mut(id).ok_or(Refusal::Unknown)?;
            board::may_cancel(entry.job.state).map_err(refused)?;
            match &entry.wish {
                Some(wish) => {
                    wish.send_replace(Wish::Cancel);
                    entry.job.cancelling = true;
                    entry.job.updated_at = Timestamp::now();
                    true
                }
                None => false,
            }
        };
        let job = if is_running {
            let job = self.job(id);
            if let Some(job) = &job {
                self.publish(job.clone());
            }
            job
        } else {
            let job = self
                .change(id, true, |entry| {
                    entry.job.state = TeamJobState::Cancelled;
                    entry.job.waiting = None;
                    entry.note = None;
                    entry.job.question = None;
                })
                .await;
            // Off the suggestion cards it waited on.
            if let Some(team) = job
                .as_ref()
                .and_then(|job| super::roles::place::team_of(job).map(str::to_owned))
            {
                self.settle_task(&team, id).await;
            }
            // A review Claude Manager stopped itself (its task was accepted, sent back or
            // cancelled) is no news; one the person or 監工 cancelled is.
            let is_quiet = by == TeamSpeaker::Check && self.is_review(id);
            if !is_quiet {
                let who = match by {
                    TeamSpeaker::User => "the user",
                    _ => "the main account",
                };
                self.notify(
                    id,
                    TeamNotificationKind::Cancelled,
                    &format!("Cancelled by {who} before it ran again."),
                )
                .await;
            }
            self.kick();
            job
        };
        tracing::info!(job = id, by = ?by, running = is_running, "a task was cancelled");
        job.ok_or(Refusal::Unknown)
    }

    /// A review task (`place.reviews`).
    fn is_review(&self, id: &str) -> bool {
        self.board()
            .get(id)
            .and_then(|entry| entry.job.place.as_ref())
            .is_some_and(|place| place.flow.reviews.is_some())
    }

    /// A review task whose run ended because Claude Manager cancelled it itself: the last
    /// cancellation its history keeps is `by: check`. Its conversation hears nothing of it, as
    /// for one that had not started.
    pub(super) async fn is_stopped_review(&self, id: &str) -> bool {
        if !self.is_review(id) {
            return false;
        }
        let entries = self.history_entries(id).await.unwrap_or_default();
        entries.iter().rev().find_map(|entry| match entry {
            TeamHistoryEntry::Cancelled(cancelled) => Some(cancelled.by == TeamSpeaker::Check),
            _ => None,
        }) == Some(true)
    }

    /// Continues a paused task; without `message`, it is asked to go on. From the main
    /// account's Claude.
    pub(super) async fn resume(
        self: &Arc<Self>,
        id: &str,
        message: Option<String>,
    ) -> Result<TeamJob, Refusal> {
        self.resume_by(id, message, TeamSpeaker::Leader).await
    }

    pub(super) async fn resume_by(
        self: &Arc<Self>,
        id: &str,
        message: Option<String>,
        from: TeamSpeaker,
    ) -> Result<TeamJob, Refusal> {
        self.again(id, Sent::words(message, from), board::may_resume)
            .await
    }

    /// A follow-up in the same conversation, for a task that finished or paused. From the
    /// main account's Claude.
    pub(super) async fn reply(
        self: &Arc<Self>,
        id: &str,
        message: String,
    ) -> Result<TeamJob, Refusal> {
        self.reply_by(id, message, TeamSpeaker::Leader).await
    }

    pub(super) async fn reply_by(
        self: &Arc<Self>,
        id: &str,
        message: String,
        from: TeamSpeaker,
    ) -> Result<TeamJob, Refusal> {
        let can_continue = self.board().get(id).is_some_and(Entry::can_continue);
        self.again(id, Sent::words(Some(message), from), |state| {
            board::may_reply(state, can_continue)
        })
        .await
    }

    /// Makes the helper work on the task again, if it still may: the main account still
    /// lists it, and the repository is still shared with both and writable by the helper.
    pub(super) async fn again(
        self: &Arc<Self>,
        id: &str,
        sent: Sent,
        allows: impl Fn(TeamJobState) -> Result<(), &'static str>,
    ) -> Result<TeamJob, Refusal> {
        let Sent {
            text: message,
            from,
            images,
            carried,
        } = sent;
        if self.is_closing() {
            return Err(refused("Claude Manager is stopping"));
        }
        let (leader, helper, role) = {
            let board = self.board();
            let entry = board.get(id).ok_or(Refusal::Unknown)?;
            allows(entry.job.state).map_err(refused)?;
            (
                entry.job.leader,
                entry.job.helper,
                entry
                    .role()
                    .map(|(team, role)| (team.to_owned(), role.to_owned())),
            )
        };
        // A team's task goes on with its member while that member may take it; otherwise it
        // waits, and the scheduler gives it to the next member of its role.
        let role_room = match &role {
            Some((team, role)) => Some(self.member_may_go_on(id, team, role).await?),
            None => None,
        };
        let room = match role_room {
            Some(_) => None,
            None => Some(Room {
                helper: self.may_continue(id).await?,
                caps: self.caps(leader).await,
                leader_sub_sessions: self.sub_sessions.count(leader),
                helper_sub_sessions: helper.map_or(0, |helper| self.sub_sessions.count(helper)),
            }),
        };
        let message = {
            let mut board = self.board();
            let entry = board.get(id).ok_or(Refusal::Unknown)?;
            allows(entry.job.state).map_err(refused)?;
            if entry.is_cleaning {
                return Err(refused(super::clean::CLEANING));
            }
            if !entry.can_continue() {
                return Err(refused(
                    "the helper never started a conversation for this task",
                ));
            }
            // Checked under the same lock that marks it working: a resume racing another one
            // for the member's last place cannot take it too.
            let has_room = if entry.job.agent.is_some() && self.are_agents_held() {
                Err(AGENTS_HELD.to_owned())
            } else {
                match (&room, &role_room, &role) {
                    (Some(room), _, _) => board.may_run(leader, entry.worker(), room),
                    (None, Some(Ok((slot, room))), Some((team, role))) => board
                        .may_run_role(team, role, slot, room)
                        .map_err(|full| full.text),
                    (None, Some(Err(problem)), _) => Err(problem.text.clone()),
                    _ => Ok(()),
                }
            };
            let is_plain = images.is_empty() && carried.is_empty();
            match has_room {
                Err(problem) if !is_plain => return Err(Refusal::NotNow(problem)),
                Err(_) => {
                    // No room now: it waits for its worker, ahead of new tasks of its priority.
                    let queue = super::roles::place::QueueKey::of(&entry.job);
                    let head = head_of(&board, &queue, entry.job.priority);
                    let entry = board.get_mut(id).ok_or(Refusal::Unknown)?;
                    if message.is_some() {
                        entry.run_cause = (cm_proto::TeamAttemptCause::Reply, None);
                    }
                    entry.pending = Some(combined(entry.pending.take(), message));
                    entry.job.state = TeamJobState::Queued;
                    entry.job.rank = head;
                    None
                }
                Ok(()) => {
                    let entry = board.get_mut(id).ok_or(Refusal::Unknown)?;
                    entry.job.state = TeamJobState::Working;
                    entry.job.waiting = None;
                    entry.note = None;
                    entry.running_since = Some(Instant::now());
                    entry.run_cause = if message.is_some() {
                        (cm_proto::TeamAttemptCause::Reply, None)
                    } else {
                        (cm_proto::TeamAttemptCause::Continue, None)
                    };
                    Some(match (entry.pending.take(), message) {
                        (Some(pending), Some(message)) => format!("{pending}\n\n{message}"),
                        (Some(pending), None) => pending,
                        (None, Some(message)) => message,
                        (None, None) if !images.is_empty() => String::new(),
                        (None, None) => CONTINUE.to_owned(),
                    })
                }
            }
        };
        let Some(message) = message else {
            let job = self.change(id, true, |_| {}).await;
            self.kick();
            return job.ok_or(Refusal::Unknown);
        };
        self.spawn_run(
            id,
            Start::Again {
                message,
                from,
                images,
                carried,
            },
        );
        let job = self.change(id, true, |_| {}).await;
        job.ok_or(Refusal::Unknown)
    }

    /// Waits until one of `ids` needs attention (paused or ended), a helper of one of `heard`
    /// has a message waiting, or `limit` passes.
    pub(super) async fn wait(&self, ids: &[String], heard: &[String], limit: Duration) {
        let mut changes = self.changes.subscribe();
        let deadline = Instant::now() + limit;
        loop {
            changes.borrow_and_update();
            let is_settled = {
                let board = self.board();
                ids.iter().any(|id| {
                    board
                        .get(id)
                        .is_none_or(|entry| board::is_settled(entry.job.state))
                })
            };
            if is_settled || ids.is_empty() || !self.helper_messages(heard).await.is_empty() {
                return;
            }
            tokio::select! {
                changed = changes.changed() => if changed.is_err() { return },
                () = tokio::time::sleep_until(deadline) => return,
            }
        }
    }

    pub(super) async fn report(&self, id: &str) -> Option<String> {
        let folder = self.task_folder(id)?;
        let id = id.to_owned();
        tokio::task::spawn_blocking(move || report::load(&folder, &id))
            .await
            .ok()
            .flatten()
    }
}

/// What a waiting task carries to its worker: what waited already, then this message.
fn combined(pending: Option<String>, message: Option<String>) -> String {
    match (pending, message) {
        (Some(pending), Some(message)) => format!("{pending}\n\n{message}"),
        (Some(pending), None) => pending,
        (None, Some(message)) => message,
        (None, None) => CONTINUE.to_owned(),
    }
}

/// The rank that puts a waiting task of `queue` first among its `priority`.
pub(super) fn head_of(
    board: &board::Board,
    queue: &super::roles::place::QueueKey,
    priority: cm_proto::TeamPriority,
) -> i64 {
    board
        .entries()
        .filter(|entry| {
            queue.holds(&entry.job)
                && entry.job.priority == priority
                && orders::is_waiting(entry.job.state)
        })
        .map(|entry| entry.job.rank)
        .min()
        .map_or_else(
            || orders::new_rank(Timestamp::now(), 0),
            |rank| rank.saturating_sub(orders::RANK_SPACING),
        )
}

pub(super) fn refused(reason: &str) -> Refusal {
    Refusal::NotNow(stream::clean(reason, 300))
}

/// [`refused`], saying why as `reason` too.
pub(super) fn refused_for(reason: &'static str, text: &str) -> Refusal {
    Refusal::Coded {
        text: stream::clean(text, 300),
        reason,
    }
}
