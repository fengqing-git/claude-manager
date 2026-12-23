//! What a phone hears of a conversation that runs nowhere: that nothing runs it
//! (`cannotSend: notRunning`, unless it gives a reason of its own), so that the phone says so
//! before anyone types; and whether it can take it up again (`cannotResume`, none when it can),
//! as the chat service finds it then (`chat/take_up.rs`). And of one that could not start, why:
//! which sign-in of its account waits for the person at the computer, or what its account's Linux
//! lacked.

use cm_chat_proto::{
    CannotResume, CannotSend, ChatEvent, ChatEventBody, ChatOpened, ChatRef, ChatStatus,
    ConversationState,
};

use crate::chat::ChatService;

/// A status that is no longer live says so to a phone, unless it already gives why it cannot
/// send.
fn say_not_running(status: &mut ChatStatus) {
    if !status.is_live && status.cannot_send.is_none() {
        status.cannot_send = Some(CannotSend::NotRunning);
    }
}

fn say_not_running_in(events: &mut [ChatEvent]) {
    for event in events {
        if let ChatEventBody::StatusChanged { status } = &mut event.body {
            say_not_running(status);
        }
    }
}

fn say_not_running_on(opened: &mut ChatOpened) {
    match opened {
        ChatOpened::Snapshot(snapshot) => say_not_running(&mut snapshot.status),
        ChatOpened::Events { events, .. } => say_not_running_in(events),
        ChatOpened::Unknown => {}
    }
}

/// Whether `status` says nothing runs the conversation and leaves why it cannot go on unsaid.
fn may_say_why(status: &ChatStatus) -> bool {
    status.cannot_send == Some(CannotSend::NotRunning) && status.cannot_resume.is_none()
}

/// Why a phone cannot take up again `chat`, which runs nowhere; none when it can.
pub(super) async fn resume_block(service: &ChatService, chat: &ChatRef) -> Option<CannotResume> {
    // 協作's own go on through it (`crew.sendGoal`, `crew.send`) alone; which those are is not
    // known while the daemon starts.
    let is_hidden = service.hidden.is_hidden(&chat.session.to_ascii_lowercase());
    if is_hidden || !service.hidden.is_told() {
        return Some(CannotResume::Unknown);
    }
    service.resume_block(chat).await
}

/// A status that runs nowhere says, besides, whether the phone can take it up again.
async fn say_whether_it_goes_on(service: &ChatService, chat: &ChatRef, status: &mut ChatStatus) {
    if may_say_why(status) {
        status.cannot_resume = resume_block(service, chat).await;
    }
}

async fn say_whether_it_goes_on_in(
    service: &ChatService,
    chat: &ChatRef,
    events: &mut [ChatEvent],
) {
    for event in events {
        if let ChatEventBody::StatusChanged { status } = &mut event.body {
            say_whether_it_goes_on(service, chat, status).await;
        }
    }
}

async fn say_whether_it_goes_on_at(service: &ChatService, chat: &ChatRef, opened: &mut ChatOpened) {
    match opened {
        ChatOpened::Snapshot(snapshot) => {
            say_whether_it_goes_on(service, &snapshot.chat, &mut snapshot.status).await;
        }
        ChatOpened::Events { events, .. } => say_whether_it_goes_on_in(service, chat, events).await,
        ChatOpened::Unknown => {}
    }
}

/// A conversation whose program could not start says which sign-in waits for the person, or what
/// its account's Linux lacked.
fn say_why_not_started(service: &ChatService, chat: &ChatRef, status: &mut ChatStatus) {
    let is_over = !status.is_live || status.state == ConversationState::Failed;
    status.engine_block = service
        .engine_refusal(chat)
        .filter(|_| is_over)
        .and_then(|error| super::errors::engine_block(&error, chat.instance))
        .map(Box::new);
    status.cannot_start = service
        .failure(chat)
        .filter(|_| is_over)
        .and_then(|error| super::errors::cannot_start(&error));
}

fn say_why_not_started_in(service: &ChatService, chat: &ChatRef, events: &mut [ChatEvent]) {
    for event in events {
        if let ChatEventBody::StatusChanged { status } = &mut event.body {
            say_why_not_started(service, chat, status);
        }
    }
}

/// All of it, for what a phone is given on opening a conversation.
pub(super) async fn say_on(service: &ChatService, chat: &ChatRef, opened: &mut ChatOpened) {
    say_not_running_on(opened);
    say_whether_it_goes_on_at(service, chat, opened).await;
    match opened {
        ChatOpened::Snapshot(snapshot) => {
            let chat = snapshot.chat.clone();
            say_why_not_started(service, &chat, &mut snapshot.status);
        }
        ChatOpened::Events { events, .. } => say_why_not_started_in(service, chat, events),
        ChatOpened::Unknown => {}
    }
}

/// All of it, for a batch of a conversation's events.
pub(super) async fn say_in(service: &ChatService, chat: &ChatRef, events: &mut [ChatEvent]) {
    say_not_running_in(events);
    say_whether_it_goes_on_in(service, chat, events).await;
    say_why_not_started_in(service, chat, events);
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::{ConversationState, Timestamp};

    use super::*;

    fn status(is_live: bool, cannot_send: Option<CannotSend>) -> ChatStatus {
        ChatStatus {
            state: ConversationState::Finished,
            need: None,
            is_live,
            turn_started_at: None,
            turn_tokens: 0,
            cannot_send,
            cannot_resume: None,
            is_unseen: false,
            engine_block: None,
            cannot_start: None,
        }
    }

    #[test]
    fn a_phone_hears_that_nothing_runs_a_conversation_no_longer_live() {
        let mut ended = status(false, None);
        say_not_running(&mut ended);
        assert_eq!(ended.cannot_send, Some(CannotSend::NotRunning));
        let mut elsewhere = status(false, Some(CannotSend::InUse));
        say_not_running(&mut elsewhere);
        assert_eq!(
            elsewhere.cannot_send,
            Some(CannotSend::InUse),
            "its own reason"
        );
        let mut live = status(true, None);
        say_not_running(&mut live);
        assert_eq!(live.cannot_send, None);
        let mut events = vec![ChatEvent {
            seq: 3,
            at: Timestamp::UNIX_EPOCH,
            body: ChatEventBody::StatusChanged {
                status: status(false, None),
            },
        }];
        say_not_running_in(&mut events);
        assert!(matches!(
            &events[0].body,
            ChatEventBody::StatusChanged { status } if status.cannot_send == Some(CannotSend::NotRunning)
        ));
    }

    #[test]
    fn only_a_conversation_that_runs_nowhere_says_whether_it_goes_on() {
        assert!(may_say_why(&status(false, Some(CannotSend::NotRunning))));
        assert!(
            !may_say_why(&status(false, Some(CannotSend::InUse))),
            "in use says so"
        );
        assert!(!may_say_why(&status(true, None)));
        let mut said = status(false, Some(CannotSend::NotRunning));
        said.cannot_resume = Some(cm_chat_proto::CannotResume::FolderGone);
        assert!(!may_say_why(&said), "said already");
    }
}
