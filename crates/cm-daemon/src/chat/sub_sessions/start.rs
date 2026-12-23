//! A start Claude asks for: checked as it comes and again on Start, then opened in a host of
//! the daemon's own. It starts in the parent's permission mode, never in one its folder
//! remembers (a start Claude asked for gets no more leeway than the conversation that asked),
//! and thinks with the parent's model and effort; its brief goes in as its first message.

use std::sync::Arc;

use cm_chat::wire::{BridgeCommand, BridgeMessage};
use cm_chat_proto::SubSessionRefusal;
use cm_proto::ChatRecord;
use cm_proto::chat::desktop::DesktopWorktreeBase;
use serde_json::{Map, Value};
use tokio::time::Instant;

use super::answers::{Came, answer_card};
use super::checks::{ASK_WAIT, census_of, check, may_ask};
use super::model::{StartRequest, caps, parse_start, task_message};
use super::refusal::{Refused, words};
use super::{SubSessions, family};
use crate::chat::OwnedStart;
use crate::chat::runner::config::{LaunchChoice, LaunchStart, WorktreeBase, WorktreeLaunch};
use crate::chat::runners::RunnerConfig;
use crate::chat::service::{ChatService, Live};
use crate::chat::worktree_paths::guest_folder;

/// What a host's record holds while it is the daemon's own for a sub-session; a window of the
/// app that takes it up as a tab writes its own over it.
const MADE_FOR: &str = "madeFor";
const SUB_SESSION: &str = "subSession";

fn record() -> ChatRecord {
    ChatRecord(serde_json::json!({ MADE_FOR: SUB_SESSION }))
}

/// Whether a host is still one the daemon made for a sub-session.
pub(crate) fn is_made_for_sub_session(record: &ChatRecord) -> bool {
    record.0.get(MADE_FOR).and_then(Value::as_str) == Some(SUB_SESSION)
}

/// Claude asked to start a sub-session; its card waits in the conversation already, and may be
/// answered from now on (`SubSessions::request` put it among the asked). It starts at once when
/// Claude says the person asked for it, in a conversation of the person's own, and the message
/// they sent for this turn has not started one yet; it is refused when it cannot start; any
/// other waits for an answer. An answer that came meanwhile goes first.
pub(super) async fn take(
    rules: &SubSessions,
    live: &Arc<Live>,
    bridge: &str,
    input: Option<Value>,
) {
    let Some(service) = rules.service() else {
        return;
    };
    let key = (live.host.id.clone(), super::card_item_id(bridge));
    let Some(request) = parse_start(input.as_ref()) else {
        rules.lock().decided.insert(key);
        refuse(&service, live, bridge, SubSessionRefusal::Invalid).await;
        return;
    };
    let checked = check(&service, live, &request).await;
    let starts = caps(census_of(&service, live).await.limit).starts;
    let is_top = live.runner.status().borrow().parent.is_none();
    let decided = {
        let mut state = rules.lock();
        if !state.asked.contains_key(&key) {
            // Answered meanwhile, or withdrawn: the answer goes in its turn.
            return;
        }
        let now = Instant::now();
        let decided = match checked {
            Err(refusal) => Some(Err(refusal)),
            Ok(_) => {
                let asked = state.starts.entry(live.host.instance).or_default();
                if may_ask(asked, starts, now) {
                    (request.is_asked && is_top && state.consent.take(&key.0)).then_some(Ok(()))
                } else {
                    Some(Err(SubSessionRefusal::Rate))
                }
            }
        };
        if decided.is_some() {
            state.asked.remove(&key);
            state.decided.insert(key);
        }
        decided
    };
    match decided {
        Some(Err(refusal)) => refuse(&service, live, bridge, refusal).await,
        Some(Ok(())) => start(rules, live, bridge, request).await,
        None => {}
    }
}

/// Start: checked again, then opened; Claude hears where, or why not.
pub(super) async fn start(
    rules: &SubSessions,
    live: &Arc<Live>,
    bridge: &str,
    request: StartRequest,
) {
    let Some(service) = rules.service() else {
        return;
    };
    let folder = match check(&service, live, &request).await {
        Ok(folder) => folder,
        Err(refusal) => {
            refuse(&service, live, bridge, refusal).await;
            return;
        }
    };
    let parent = live.runner.status().borrow().clone();
    let parent_title = family::title_of(live, &parent);
    let group = family::group_of(&service, live).await;
    let notes = match &group {
        Some(group) => notes_of(live, group).await,
        None => None,
    };
    let opened = open(
        &service,
        live,
        &request,
        &folder,
        &parent_title,
        notes.as_deref(),
    )
    .await;
    let (child, session) = match opened {
        Ok(opened) => opened,
        Err(refused) => {
            refuse(&service, live, bridge, refused).await;
            return;
        }
    };
    if let (Some(group), Some(_)) = (&group, &notes) {
        rules
            .lock()
            .followed
            .entry(child.host.id.clone())
            .or_default()
            .member_of = Some(group.clone());
        // Its plugin may be up already.
        let now = child.runner.status().borrow().clone();
        rules.changed(&child, &now);
    }
    service
        .surroundings
        .archive
        .link(
            live.host.instance,
            &session,
            &parent.chat.session,
            &request.title,
        )
        .await;
    let mut answers = Map::new();
    answers.insert("id".to_owned(), Value::String(session.clone()));
    answers.insert("title".to_owned(), Value::String(request.title.clone()));
    let shown = request
        .folder
        .clone()
        .or_else(|| guest_folder(&folder))
        .unwrap_or_default();
    answers.insert("folder".to_owned(), Value::String(shown));
    answers.insert("worktree".to_owned(), Value::Bool(request.is_worktree));
    if let Some(notes) = notes {
        answers.insert("notes".to_owned(), Value::String(notes));
    }
    answer_card(live, bridge, Came::Started { session, answers }).await;
}

/// Refuses request `bridge`, telling Claude why with the account's numbers.
pub(super) async fn refuse(
    service: &ChatService,
    live: &Live,
    bridge: &str,
    refused: impl Into<Refused>,
) {
    let refused = refused.into();
    let census = census_of(service, live).await;
    let said = words(refused, caps(census.limit), census.counts());
    answer_card(
        live,
        bridge,
        Came::Refused {
            refused,
            words: said,
        },
    )
    .await;
}

/// The group's notes folder in the account's Linux, which the parent's plugin makes the first
/// time; none when it could not, or not in time.
pub(super) async fn notes_of(live: &Live, group: &str) -> Option<String> {
    let group = group.to_owned();
    let mut answers = live
        .runner
        .ask(Box::new(move |request_id| BridgeCommand::NotesFolder {
            request_id,
            group,
        }))
        .await
        .ok()?;
    let answer = tokio::time::timeout(ASK_WAIT, answers.recv())
        .await
        .ok()??;
    match answer {
        BridgeMessage::NotesFolder { path, .. } => Some(path),
        _ => None,
    }
}

/// Opens the sub-session in a host of the daemon's own, its brief queued as its first message:
/// the sub-session and the session it starts under, or why no host could be opened.
async fn open(
    service: &Arc<ChatService>,
    live: &Live,
    request: &StartRequest,
    folder: &str,
    parent_title: &str,
    notes: Option<&str>,
) -> Result<(Arc<Live>, String), Refused> {
    let parent = live.runner.status().borrow().clone();
    let instance = live.host.instance;
    let base = live
        .runner
        .desktop()
        .await
        .ok()
        .and_then(|desktop| desktop.base_ref);
    let worktree = request.is_worktree.then_some(WorktreeLaunch {
        name: None,
        base: match base {
            Some(DesktopWorktreeBase::Head) => WorktreeBase::Head,
            _ => WorktreeBase::Fresh,
        },
        sets_base: false,
        is_existing: false,
    });
    let session = uuid::Uuid::new_v4().hyphenated().to_string();
    let launch = LaunchChoice {
        mode: parent.running.mode,
        model: parent.running.model.clone(),
        effort: parent.running.effort.clone(),
        worktree,
        engine: service.engine_of(instance, &parent.chat.session).await,
        last_engine: service.last_engine_of(instance, &parent.chat.session).await,
        plugin: None,
    };
    let mut config = RunnerConfig::new(
        LaunchStart::New {
            session: session.clone(),
        },
        launch,
    );
    config.parent = Some(parent.chat.session.clone());
    config.is_sub_session = true;
    config.title.clone_from(&request.title);
    config.recovery = service.recovery();
    let start = OwnedStart {
        instance,
        folder: folder.to_owned(),
        record: record(),
        config,
    };
    let child = match service.start_owned(start).await {
        Ok(child) => child,
        Err(error) => {
            tracing::warn!(host = %live.host.id, code = ?error.code, "a sub-session could not start");
            return Err(Refused::of_opening(&error));
        }
    };
    tracing::info!(host = %child.host.id, parent = %live.host.id, "started a sub-session");
    let brief = task_message(request, parent_title, notes);
    service
        .sub_sessions
        .lock()
        .consent
        .expect_relayed(&child.host.id, &brief, Instant::now());
    if let Err(error) = service
        .send_as_daemon(&child, format!("sub-session-brief-{session}"), brief)
        .await
    {
        tracing::warn!(host = %child.host.id, code = ?error.code, "a sub-session's brief was not taken");
    }
    Ok((child, session))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_daemons_own_records_are_taken_for_a_sub_sessions() {
        assert!(is_made_for_sub_session(&record()));
        let app = ChatRecord(serde_json::json!({"v": 1, "tab": {"id": "t1"}}));
        assert!(!is_made_for_sub_session(&app));
    }
}
