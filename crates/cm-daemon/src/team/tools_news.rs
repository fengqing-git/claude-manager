//! What waits for the caller's conversation that goes with a team call's answer
//! (`docs/delegation.md`〈主帳號與協作對象互傳訊息〉、〈從桌面版派工〉). The app types news into a
//! conversation only once it is idle, and a main account busy with one long turn is not: what
//! its helpers wrote, and what the user told them, would wait until the turn ended. In Claude
//! Desktop's Code tab the app cannot type at all, so how its tasks ended or paused goes along
//! too.

use std::sync::Arc;

use cm_proto::{TeamNotification, TeamNotificationKind};
use jiff::Timestamp;
use serde_json::{Value, json};

use super::view::{self, Names};
use super::{Caller, Team};
use crate::team::notify::{is_message, kind_name};

/// Puts the messages in an answer: the helpers' in `helperMessages`, what the user told a
/// helper in `userMessages`, so that neither reads as the other.
pub(super) fn add_messages(
    answer: &mut Value,
    names: &Names,
    messages: &[TeamNotification],
    now: Timestamp,
) {
    let (told, written): (Vec<TeamNotification>, Vec<TeamNotification>) = messages
        .iter()
        .cloned()
        .partition(|message| message.kind == TeamNotificationKind::UserMessage);
    if !written.is_empty() {
        answer["helperMessages"] = self::messages(names, &written, now);
    }
    if !told.is_empty() {
        answer["userMessages"] = self::messages(names, &told, now);
    }
}

/// The messages as an answer lists them, oldest first, each with when it was sent.
fn messages(names: &Names, messages: &[TeamNotification], now: Timestamp) -> Value {
    oldest_first(messages)
        .into_iter()
        .map(|message| {
            json!({
                "id": names.get(&message.job),
                "job": message.job,
                "helper": message.helper,
                "text": message.text,
                "sentAt": message.created_at.to_string(),
                "minutesAgo": minutes_ago(message, now),
            })
        })
        .collect()
}

/// How tasks ended, failed or paused, as an answer lists it, oldest first: what happened,
/// when, where each task stands now and its branch.
fn updates(names: &Names, updates: &[TeamNotification], now: Timestamp) -> Value {
    oldest_first(updates)
        .into_iter()
        .map(|update| {
            let mut line = json!({
                "id": names.get(&update.job),
                "job": update.job,
                "kind": kind_name(update.kind),
                "title": update.title,
                "helper": update.helper,
                "text": update.text,
                "sentAt": update.created_at.to_string(),
                "minutesAgo": minutes_ago(update, now),
            });
            if let Some(state) = update.state {
                line["state"] = json!(view::state(state));
            }
            if let Some(branch) = &update.branch {
                line["branch"] = json!(branch);
            }
            line
        })
        .collect()
}

fn oldest_first(notifications: &[TeamNotification]) -> Vec<&TeamNotification> {
    let mut sorted: Vec<&TeamNotification> = notifications.iter().collect();
    sorted.sort_by_key(|notification| (notification.created_at, notification.id));
    sorted
}

fn minutes_ago(notification: &TeamNotification, now: Timestamp) -> i64 {
    now.duration_since(notification.created_at).as_secs().max(0) / 60
}

/// Adds to an answer what waits for the caller's own conversation, and takes it back from the
/// app, as `wait` does for the tasks it waits on: what its helpers wrote (`helperMessages`)
/// and what the user told them (`userMessages`), and in Claude Desktop's Code tab also how its
/// tasks ended, failed or paused (`taskUpdates`). Another conversation's, or one not known yet,
/// stay for the app.
pub(super) async fn hand_over(team: &Arc<Team>, caller: &Caller, answer: &mut Value) {
    if !answer.is_object() {
        return;
    }
    let takes_messages =
        answer.get("helperMessages").is_none() && answer.get("userMessages").is_none();
    let takes_updates = caller.is_desktop && answer.get("taskUpdates").is_none();
    if !takes_messages && !takes_updates {
        return;
    }
    let notifications = team.notifications().await;
    let waiting: Vec<TeamNotification> = {
        let board = team.board();
        notifications
            .into_iter()
            .filter(|notification| {
                let is_message = is_message(notification.kind);
                board
                    .get(&notification.job)
                    .is_some_and(|entry| caller.queue.holds(&entry.job))
                    && notification.conversation.is_some()
                    && if is_message {
                        takes_messages
                    } else {
                        takes_updates
                    }
            })
            .collect()
    };
    if waiting.is_empty() {
        return;
    }
    let Some(conversation) = super::conversation_of(team, caller).await else {
        return;
    };
    let (own_messages, own_updates): (Vec<TeamNotification>, Vec<TeamNotification>) = waiting
        .into_iter()
        .filter(|notification| notification.conversation.as_deref() == Some(conversation.as_str()))
        .partition(|notification| is_message(notification.kind));
    if own_messages.is_empty() && own_updates.is_empty() {
        return;
    }
    team.notified(
        own_messages
            .iter()
            .chain(&own_updates)
            .map(|notification| notification.id)
            .collect(),
    )
    .await;
    let names = Names::of(team, caller).await;
    let now = Timestamp::now();
    add_messages(answer, &names, &own_messages, now);
    if !own_updates.is_empty() {
        tracing::info!(
            leader = %caller.leader,
            conversation,
            updates = own_updates.len(),
            "a Claude Desktop conversation took its tasks' news with a team call"
        );
        answer["taskUpdates"] = updates(&names, &own_updates, now);
    }
}
