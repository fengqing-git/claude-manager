//! Messages from the user to a helper at any time (`team.steer`). A helper that reads messages
//! while it works (Claude Code reading stream-json) gets one at once; any other gets it as its
//! next run, when the run under way ends or after pausing it. A task that is not running
//! continues with it, as a reply would. Each message is in the transcript from the moment it
//! is accepted, with `delivery` events as it gets on.

use std::sync::Arc;

use cm_proto::{
    AddTeamImage, ApiError, MAX_STEER_IMAGES, SteerTeamJob, TeamDeliveryState, TeamImageAdded,
    TeamJobItem, TeamJobState, TeamSpeaker, TeamSteerWhen, TeamSteered,
};
use tokio::sync::mpsc;

use super::images::{self, Image};
use super::token;
use crate::team::Team;
use crate::team::board;
use crate::team::jobs::{Refusal, Sent};
use crate::team::limits;

/// Messages that may wait for one task.
pub(in crate::team) const MAX_WAITING: usize = 8;

/// A message on its way to the helper.
#[derive(Debug)]
pub(in crate::team) struct Steer {
    pub(in crate::team) id: String,
    pub(in crate::team) text: String,
    pub(in crate::team) images: Vec<Image>,
    pub(in crate::team) when: TeamSteerWhen,
}

impl Team {
    pub(crate) async fn add_image(&self, params: AddTeamImage) -> Result<TeamImageAdded, ApiError> {
        if self.board().get(&params.job).is_none() {
            return Err(unknown(&params.job));
        }
        let image = images::prepare(&params.data).await?;
        let view = image.view.clone();
        let id = self.live.held.hold(&params.job, image);
        Ok(TeamImageAdded { id, image: view })
    }

    pub(crate) async fn steer(
        self: &Arc<Self>,
        params: SteerTeamJob,
    ) -> Result<TeamSteered, ApiError> {
        let SteerTeamJob {
            job,
            message,
            images,
            when,
        } = params;
        checked(&message, images.len()).map_err(|reason| invalid(&job, &reason))?;
        self.board().get(&job).ok_or_else(|| unknown(&job))?;
        let taken = self
            .live
            .held
            .take(&job, &images)
            .map_err(|reason| invalid(&job, &reason))?;
        let kept = taken.clone();
        let sent = self
            .send_to_helper(&job, message, taken, when, TeamSpeaker::User)
            .await;
        if sent.is_err() {
            // Attached again they would be read again; a refused message keeps them instead.
            self.live.held.put_back(&job, &images, kept);
        }
        sent
    }

    /// A message to the helper from the user or the main account's Claude: read while it works
    /// when it can, otherwise when the run ends or after a pause, or as the next run.
    pub(in crate::team) async fn send_to_helper(
        self: &Arc<Self>,
        job: &str,
        message: String,
        taken: Vec<Image>,
        when: TeamSteerWhen,
        from: TeamSpeaker,
    ) -> Result<TeamSteered, ApiError> {
        let job = job.to_owned();
        checked(&message, taken.len()).map_err(|reason| invalid(&job, &reason))?;
        let is_running = {
            let board = self.board();
            let entry = board.get(&job).ok_or_else(|| unknown(&job))?;
            entry.wish.is_some()
        };
        let input = self.input_of(&job).await;
        if !is_running && !input.can_continue {
            return Err(invalid(&job, &self.why_not(&job)));
        }
        if is_running && self.waiting(&job) >= MAX_WAITING {
            return Err(invalid(
                &job,
                "too many messages are waiting for this helper; send more once it read them",
            ));
        }
        let id = token("m");
        self.record(
            &job,
            [
                TeamJobItem::Message {
                    from,
                    text: message.clone(),
                    images: taken.iter().map(|image| image.view.clone()).collect(),
                    id: Some(id.clone()),
                },
                delivery(&id, TeamDeliveryState::Queued, None),
            ],
        );
        // The user's words may change the task: its main account hears them too.
        let told = (from == TeamSpeaker::User).then(|| (message.clone(), taken.len()));
        let steer = Steer {
            id: id.clone(),
            text: addressed(from, message),
            images: taken,
            when,
        };
        if is_running {
            self.hand_over(&job, steer, when == TeamSteerWhen::Now && input.is_live);
            self.flush_live(&job).await;
            tracing::info!(job, from = ?from, "a running task got a message");
            if let Some((text, images)) = &told {
                self.tell_user_message(&job, text, *images).await;
            }
            if when == TeamSteerWhen::Interrupt {
                // A new task cannot pause before it works: the message then waits for the run.
                let _ = self.pause(&job).await;
            }
            let job = self.job(&job).ok_or_else(|| unknown(&job))?;
            return Ok(TeamSteered {
                id,
                state: TeamDeliveryState::Queued,
                job,
            });
        }
        self.flush_live(&job).await;
        let state = self.board().get(&job).map(|entry| entry.job.state);
        let sent = Sent {
            text: (!steer.text.is_empty()).then(|| steer.text.clone()),
            from,
            images: steer.images,
            carried: vec![id.clone()],
        };
        match self.go_on(&job, state, sent).await {
            Ok(snapshot) => {
                if let Some((text, images)) = &told {
                    self.tell_user_message(&job, text, *images).await;
                }
                Ok(TeamSteered {
                    id,
                    state: TeamDeliveryState::Queued,
                    job: snapshot,
                })
            }
            Err(refusal) => {
                let reason = match &refusal {
                    Refusal::Unknown => "the task is gone".to_owned(),
                    Refusal::NotNow(reason) | Refusal::Coded { text: reason, .. } => reason.clone(),
                };
                self.record(
                    &job,
                    [delivery(
                        &id,
                        TeamDeliveryState::Failed,
                        Some(reason.clone()),
                    )],
                );
                self.flush_live(&job).await;
                Err(match refusal {
                    Refusal::Unknown => unknown(&job),
                    Refusal::NotNow(reason) | Refusal::Coded { text: reason, .. } => {
                        invalid(&job, &reason)
                    }
                })
            }
        }
    }

    /// Into the running helper's input when it reads messages now, otherwise waiting.
    fn hand_over(&self, job: &str, steer: Steer, is_now: bool) {
        let mut logs = self.live.logs();
        let Some(log) = logs.get_mut(job) else {
            return;
        };
        let steer = match (&log.steering, is_now) {
            (Some(sender), true) => match sender.try_send(steer) {
                Ok(()) => return,
                Err(
                    mpsc::error::TrySendError::Full(steer)
                    | mpsc::error::TrySendError::Closed(steer),
                ) => steer,
            },
            _ => steer,
        };
        log.queued.push(steer);
    }

    fn waiting(&self, job: &str) -> usize {
        self.live.logs().get(job).map_or(0, |log| {
            log.queued.len()
                + log
                    .steering
                    .as_ref()
                    .map_or(0, |sender| sender.max_capacity() - sender.capacity())
        })
    }

    /// Why a task that is not running cannot take a message.
    fn why_not(&self, job: &str) -> String {
        let board = self.board();
        let Some(entry) = board.get(job) else {
            return "the task is gone".into();
        };
        if entry.job.state == TeamJobState::Cancelled {
            "the task was cancelled; it cannot go on".into()
        } else if entry.job.cleaned {
            "the task's worktree was cleaned up; it cannot go on".into()
        } else {
            "the helper never started a conversation for this task".into()
        }
    }

    /// Resumes a paused task or replies to a finished one with the message.
    async fn go_on(
        self: &Arc<Self>,
        job: &str,
        state: Option<TeamJobState>,
        sent: Sent,
    ) -> Result<cm_proto::TeamJob, Refusal> {
        match state {
            Some(TeamJobState::Paused) => self.again(job, sent, board::may_resume).await,
            Some(_) => {
                let can_continue = self
                    .board()
                    .get(job)
                    .is_some_and(|entry| entry.can_continue());
                self.again(job, sent, |state| board::may_reply(state, can_continue))
                    .await
            }
            None => Err(Refusal::Unknown),
        }
    }

    /// For a run whose helper reads messages as it works: where they arrive, with those that
    /// already wait to be read at once.
    pub(in crate::team) fn open_steering(&self, job: &str) -> (mpsc::Receiver<Steer>, Vec<Steer>) {
        let (sender, receiver) = mpsc::channel(MAX_WAITING);
        let mut logs = self.live.logs();
        let Some(log) = logs.get_mut(job) else {
            return (receiver, Vec::new());
        };
        log.steering = Some(sender);
        let (now, later): (Vec<Steer>, Vec<Steer>) = std::mem::take(&mut log.queued)
            .into_iter()
            .partition(|steer| steer.when == TeamSteerWhen::Now);
        log.queued = later;
        (receiver, now)
    }

    /// The run stops reading messages: what it did not read waits for the next run.
    pub(in crate::team) fn close_steering(&self, job: &str, receiver: &mut mpsc::Receiver<Steer>) {
        receiver.close();
        let mut unread = Vec::new();
        while let Ok(steer) = receiver.try_recv() {
            unread.push(steer);
        }
        let mut logs = self.live.logs();
        if let Some(log) = logs.get_mut(job) {
            log.steering = None;
            log.queued.extend(unread);
        }
    }

    /// A message the run could not write waits for the next run.
    pub(in crate::team) fn queue_again(&self, job: &str, mut steer: Steer) {
        steer.when = TeamSteerWhen::AfterRun;
        if let Some(log) = self.live.logs().get_mut(job) {
            log.queued.push(steer);
        }
    }

    /// Says how a message got on.
    pub(in crate::team) fn tell_delivery(
        &self,
        job: &str,
        message: &str,
        state: TeamDeliveryState,
        reason: Option<String>,
    ) {
        self.record(job, [delivery(message, state, reason)]);
    }

    /// Notes the messages a run starts with, delivered once its helper's program has them.
    pub(in crate::team) fn carry(&self, job: &str, messages: &[String]) {
        if let Some(log) = self.live.logs().get_mut(job) {
            log.carried = messages.to_vec();
        }
    }

    /// The messages the run starts with, now in its helper's program's first message, which
    /// says when they are taken: also those held for it, once the run took the task's pending
    /// message they wait in.
    pub(in crate::team) fn take_carried(&self, job: &str) -> Vec<String> {
        let has_taken_pending = self
            .board()
            .get(job)
            .is_some_and(|entry| entry.pending.is_none());
        self.live
            .logs()
            .get_mut(job)
            .map(|log| {
                let mut carried = std::mem::take(&mut log.carried);
                if has_taken_pending {
                    carried.append(&mut log.held);
                }
                carried
            })
            .unwrap_or_default()
    }

    /// The helper's program has the messages the run started with.
    pub(in crate::team) fn carried_delivered(&self, job: &str) {
        let carried = self.take_carried(job);
        self.record(
            job,
            carried
                .iter()
                .map(|id| delivery(id, TeamDeliveryState::Delivered, None)),
        );
    }

    /// Once a run ended: messages it started with that never reached the helper fail if the
    /// task was cancelled (otherwise they go with the next run); messages that waited for
    /// the run start the next one, unless the helper's account no longer runs.
    pub(in crate::team) async fn after_run(self: &Arc<Self>, job: &str) {
        let (carried, waiting) = {
            let mut logs = self.live.logs();
            let Some(log) = logs.get_mut(job) else {
                return;
            };
            (
                std::mem::take(&mut log.carried),
                std::mem::take(&mut log.queued),
            )
        };
        let (state, can_continue) = match self.board().get(job) {
            Some(entry) => (entry.job.state, entry.can_continue() && !entry.job.cleaned),
            None => return,
        };
        if state == TeamJobState::Cancelled {
            let reason = "the task was cancelled before the helper read it";
            for id in carried.iter().chain(waiting.iter().map(|steer| &steer.id)) {
                self.tell_delivery(job, id, TeamDeliveryState::Failed, Some(reason.into()));
            }
            self.flush_live(job).await;
            return;
        }
        if waiting.is_empty() {
            return;
        }
        if holds(state, &waiting) {
            self.hold_for_next_run(job, waiting).await;
            return;
        }
        if !can_continue {
            let reason = self.why_not(job);
            for steer in &waiting {
                self.tell_delivery(
                    job,
                    &steer.id,
                    TeamDeliveryState::Failed,
                    Some(reason.clone()),
                );
            }
            self.flush_live(job).await;
            return;
        }
        let helper = self.board().get(job).and_then(|entry| entry.job.helper);
        if let Some(helper) = helper
            && self.linux.running_since(helper).is_none()
        {
            // Its account stopped under the run: the messages wait for the task to go on, and
            // nothing starts the account the user just stopped.
            if let Some(log) = self.live.logs().get_mut(job) {
                let newer = std::mem::replace(&mut log.queued, waiting);
                log.queued.extend(newer);
            }
            return;
        }
        let ids: Vec<String> = waiting.iter().map(|steer| steer.id.clone()).collect();
        let text = waiting
            .iter()
            .map(|steer| steer.text.trim())
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");
        let sent = Sent {
            text: (!text.is_empty()).then_some(text),
            from: TeamSpeaker::User,
            images: waiting.into_iter().flat_map(|steer| steer.images).collect(),
            carried: ids.clone(),
        };
        if let Err(refusal) = self.go_on(job, Some(state), sent).await {
            let Some(reason) = refusal.text() else {
                return;
            };
            for id in &ids {
                self.tell_delivery(job, id, TeamDeliveryState::Failed, Some(reason.clone()));
            }
            self.flush_live(job).await;
        }
    }
}

impl Team {
    /// The helper reported before it read these: they do not start another run. They wait in
    /// the task's pending message, which the next run (a reply, a fix, a resume) starts with.
    async fn hold_for_next_run(&self, job: &str, waiting: Vec<Steer>) {
        let text = waiting
            .iter()
            .map(|steer| steer.text.trim())
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n");
        if !text.is_empty() {
            self.change(job, true, |entry| {
                entry.pending = Some(match entry.pending.take() {
                    Some(pending) if !pending.trim().is_empty() => format!("{pending}\n\n{text}"),
                    _ => text,
                });
            })
            .await;
        }
        if let Some(log) = self.live.logs().get_mut(job) {
            log.held
                .extend(waiting.iter().map(|steer| steer.id.clone()));
        }
        for steer in &waiting {
            self.tell_delivery(
                job,
                &steer.id,
                TeamDeliveryState::Queued,
                Some(HELD.to_owned()),
            );
        }
        self.flush_live(job).await;
        tracing::info!(
            job,
            count = waiting.len(),
            "the helper reported before reading messages; they wait for the next run"
        );
    }

    /// Whether the end of the run under way starts the next one with the messages that waited
    /// for it: then that end is not news yet.
    pub(in crate::team) fn goes_on_with_waiting(&self, job: &str, state: TeamJobState) -> bool {
        self.live
            .logs()
            .get(job)
            .is_some_and(|log| !log.queued.is_empty() && !holds(state, &log.queued))
    }
}

/// Why messages wait though the run ended, in the transcript.
const HELD: &str = "the helper finished before reading it; it goes with the next reply or fix";

/// A run that ended with a report does not start another for messages that waited for it,
/// unless one of them asked to interrupt, or carries images, which only a run can take.
fn holds(state: TeamJobState, waiting: &[Steer]) -> bool {
    matches!(state, TeamJobState::Review | TeamJobState::Done)
        && !waiting
            .iter()
            .any(|steer| steer.when == TeamSteerWhen::Interrupt || !steer.images.is_empty())
}

/// What the helper reads: the main account's words say whose they are; the user's go as typed.
fn addressed(from: TeamSpeaker, message: String) -> String {
    match from {
        TeamSpeaker::Leader if !message.trim().is_empty() => {
            format!("[Message from the main account that handed you this task]\n\n{message}")
        }
        _ => message,
    }
}

/// Whether messages wait for the run under way to end.
#[cfg(all(test, unix))]
impl Team {
    pub(in crate::team) fn has_waiting_messages(&self, job: &str) -> bool {
        self.live
            .logs()
            .get(job)
            .is_some_and(|log| !log.queued.is_empty())
    }
}

fn delivery(id: &str, state: TeamDeliveryState, reason: Option<String>) -> TeamJobItem {
    TeamJobItem::Delivery {
        id: id.to_owned(),
        state,
        reason,
    }
}

/// The words may be empty only with images; both within the limits of a reply.
fn checked(message: &str, images: usize) -> Result<(), String> {
    if images > MAX_STEER_IMAGES {
        return Err(format!(
            "a message carries at most {MAX_STEER_IMAGES} images"
        ));
    }
    if images == 0 {
        return limits::message(message, "message");
    }
    if message.len() > limits::MAX_TASK_BYTES {
        return Err("message is longer than 32 KiB".into());
    }
    if message.contains('\0') {
        return Err("message contains a NUL character".into());
    }
    Ok(())
}

fn unknown(job: &str) -> ApiError {
    ApiError::not_found("task", crate::team::stream::clean(job, 40))
}

fn invalid(job: &str, reason: &str) -> ApiError {
    ApiError::invalid_request(crate::team::stream::clean(reason, 300)).with_param("job", job)
}
