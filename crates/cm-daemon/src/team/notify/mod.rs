//! A task as the child of the main account's conversation that handed it out
//! (`docs/delegation.md`〈主帳號與協作對象互傳訊息〉): the app names that conversation
//! (`team.adopt`), and what it should hear of the task waits here until the app delivers it
//! (`team.notifications`, `team.notified`). The daemon never starts a conversation itself.

pub(super) mod leader;
pub(crate) mod parent;
pub(super) mod task_tools;

use cm_model::{InstanceId, Language};
use cm_proto::{
    Event, MAX_CONVERSATION_ID, MAX_TEAM_NOTIFICATION_CHARS, MAX_TEAM_NOTIFICATIONS, TeamJob,
    TeamJobState, TeamNotification, TeamNotificationKind,
};
use jiff::Timestamp;

use super::Team;
use super::jobs::Refusal;
use super::live::bound;
use super::note::Note;

impl Team {
    /// Names the conversation a task was handed out in. The first one stays: a conversation
    /// forked from it later shows the same call.
    pub(super) async fn adopt(
        &self,
        job: &str,
        leader: InstanceId,
        conversation: &str,
    ) -> Result<TeamJob, Refusal> {
        if !is_conversation_id(conversation) {
            return Err(Refusal::NotNow("the conversation id is not valid".into()));
        }
        let is_new = {
            let board = self.board();
            let entry = board.get(job).ok_or(Refusal::Unknown)?;
            if !super::board::is_led_by(&entry.job, leader) {
                return Err(Refusal::Unknown);
            }
            entry.job.conversation.is_none()
        };
        if !is_new {
            return self.job(job).ok_or(Refusal::Unknown);
        }
        let conversation = conversation.to_owned();
        let adopted = self
            .change(job, true, |entry| {
                entry.job.conversation.get_or_insert(conversation);
            })
            .await
            .ok_or(Refusal::Unknown)?;
        tracing::info!(job, "a task's conversation is known");
        self.publish_notifications().await;
        Ok(adopted)
    }

    /// Keeps what the task's conversation should hear, and tells the app.
    pub(super) async fn notify(&self, job: &str, kind: TeamNotificationKind, text: &str) {
        let Some(leader) = self.board().get(job).map(|entry| entry.job.leader) else {
            return;
        };
        let text = bound::text(text, MAX_TEAM_NOTIFICATION_CHARS);
        let (job_id, kind_name) = (job.to_owned(), kind_name(kind));
        let kept = self
            .store
            .call(move |store| {
                store.add_team_notification(
                    &job_id,
                    leader,
                    kind_name,
                    &text,
                    Timestamp::now(),
                    MAX_TEAM_NOTIFICATIONS,
                )
            })
            .await;
        if let Err(error) = kept {
            tracing::warn!(job, code = %error.code, "could not keep a notification for a task's conversation");
            return;
        }
        self.publish_notifications().await;
    }

    /// What its conversation hears when a run ends: the state it reached, unless the task
    /// goes on at once with messages that waited for the run. Kept before the task's new
    /// state is told, so that a `wait` woken by it finds this to take back.
    pub(super) async fn notify_end(
        &self,
        job: &str,
        state: TeamJobState,
        note: Option<&Note>,
        report: Option<&str>,
    ) {
        if self.goes_on_with_waiting(job, state) {
            return;
        }
        let note = note.map(|note| note.text(Language::En));
        let text = match state {
            TeamJobState::Done | TeamJobState::Review => {
                report.map(super::report::summary).or(note)
            }
            _ => note,
        }
        .unwrap_or_default();
        let kind = match state {
            TeamJobState::Done | TeamJobState::Review => TeamNotificationKind::Finished,
            TeamJobState::Failed => TeamNotificationKind::Failed,
            TeamJobState::Paused => TeamNotificationKind::Paused,
            TeamJobState::Cancelled if self.is_stopped_review(job).await => return,
            TeamJobState::Cancelled => TeamNotificationKind::Cancelled,
            TeamJobState::Queued
            | TeamJobState::ChangesRequested
            | TeamJobState::WaitingAnswer
            | TeamJobState::Starting
            | TeamJobState::Working
            | TeamJobState::Pausing => return,
        };
        self.notify(job, kind, &text).await;
    }

    /// Every notification waiting, oldest first, for tasks the daemon still has.
    pub(crate) async fn notifications(&self) -> Vec<TeamNotification> {
        let records = match self
            .store
            .call(|store| store.list_team_notifications())
            .await
        {
            Ok(records) => records,
            Err(error) => {
                tracing::warn!(code = %error.code, "could not read the notifications for conversations");
                return Vec::new();
            }
        };
        let board = self.board();
        records
            .into_iter()
            .filter_map(|record| {
                let entry = board.get(&record.job)?;
                Some(TeamNotification {
                    id: u64::try_from(record.id).ok()?,
                    job: record.job,
                    leader: record.leader,
                    conversation: entry.job.conversation.clone(),
                    kind: kind_of(&record.kind)?,
                    helper: entry.job.helper_name.clone(),
                    title: entry.job.title.clone(),
                    text: record.text,
                    created_at: record.created_at,
                    state: Some(entry.job.state),
                    branch: (!entry.job.branch.is_empty()).then(|| entry.job.branch.clone()),
                })
            })
            .collect()
    }

    /// The app delivered these, or the person dismissed them.
    pub(crate) async fn notified(&self, ids: Vec<u64>) {
        let ids: Vec<i64> = ids
            .into_iter()
            .take(MAX_TEAM_NOTIFICATIONS)
            .filter_map(|id| i64::try_from(id).ok())
            .collect();
        let removed = self
            .store
            .call(move |store| store.delete_team_notifications(&ids))
            .await;
        if matches!(removed, Ok(count) if count > 0) {
            self.publish_notifications().await;
        }
    }

    /// The main account's Claude learned how the task stands by asking (`wait`): its state
    /// need not be told again. Its helper's messages still are.
    pub(super) async fn learned(&self, job: &str) {
        let job = job.to_owned();
        let removed = self
            .store
            .call(move |store| store.delete_team_state_notifications(&job))
            .await;
        if matches!(removed, Ok(count) if count > 0) {
            self.publish_notifications().await;
        }
    }

    /// Whether the conversation `caller` is in may take what `job`'s conversation should hear:
    /// it is that conversation, or either is not known.
    pub(super) fn may_take(&self, job: &str, caller: Option<&str>) -> bool {
        let Some(caller) = caller else {
            return true;
        };
        self.board().get(job).is_none_or(|entry| {
            entry
                .job
                .conversation
                .as_deref()
                .is_none_or(|own| own == caller)
        })
    }

    /// The messages waiting for `jobs`, oldest first: what their helpers wrote, and what the
    /// user told those helpers.
    pub(super) async fn helper_messages(&self, jobs: &[String]) -> Vec<TeamNotification> {
        if jobs.is_empty() {
            return Vec::new();
        }
        self.notifications()
            .await
            .into_iter()
            .filter(|notification| {
                is_message(notification.kind) && jobs.contains(&notification.job)
            })
            .collect()
    }

    /// What the user told `job`'s helper reaches the conversation that handed the task out: it
    /// may change what the task should do. Words beyond [`MAX_TOLD_CHARS`] are cut.
    pub(in crate::team) async fn tell_user_message(&self, job: &str, text: &str, images: usize) {
        let mut told = bound::text(text.trim(), MAX_TOLD_CHARS);
        if images > 0 {
            let pictures = if images == 1 { "image" } else { "images" };
            told = format!("{told}\n({images} {pictures} attached)")
                .trim()
                .to_owned();
        }
        if told.is_empty() {
            return;
        }
        self.notify(job, TeamNotificationKind::UserMessage, &told)
            .await;
        // A `wait` on the task hands it over at once.
        self.changes
            .send_modify(|changes| *changes = changes.wrapping_add(1));
        tracing::info!(
            job,
            "the user's message to a helper is on its way to the main account"
        );
    }

    /// Tells every window what waits now.
    pub(super) async fn publish_notifications(&self) {
        let list = self.notifications().await;
        self.events.publish(Event::TeamNotifications(list));
    }
}

/// The most of what the user told a helper that its main account hears; the task's transcript
/// keeps it whole.
const MAX_TOLD_CHARS: usize = 2_000;

/// Words someone wrote, rather than how the task stands.
pub(in crate::team) fn is_message(kind: TeamNotificationKind) -> bool {
    matches!(
        kind,
        TeamNotificationKind::Message | TeamNotificationKind::UserMessage
    )
}

/// A Claude Code session id: a UUID in practice; anything short of letters, digits and dashes.
fn is_conversation_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= MAX_CONVERSATION_ID
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

pub(in crate::team) fn kind_name(kind: TeamNotificationKind) -> &'static str {
    match kind {
        TeamNotificationKind::Finished => "finished",
        TeamNotificationKind::Failed => "failed",
        TeamNotificationKind::Paused => "paused",
        TeamNotificationKind::Cancelled => "cancelled",
        TeamNotificationKind::Message => "message",
        TeamNotificationKind::UserMessage => "user_message",
        TeamNotificationKind::Integration => "integration",
    }
}

fn kind_of(name: &str) -> Option<TeamNotificationKind> {
    Some(match name {
        "finished" => TeamNotificationKind::Finished,
        "failed" => TeamNotificationKind::Failed,
        "paused" => TeamNotificationKind::Paused,
        "cancelled" => TeamNotificationKind::Cancelled,
        "message" => TeamNotificationKind::Message,
        "user_message" => TeamNotificationKind::UserMessage,
        "integration" => TeamNotificationKind::Integration,
        _ => return None,
    })
}

#[cfg(test)]
mod parent_tests;
#[cfg(test)]
mod tests;
