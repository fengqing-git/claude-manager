//! What a phone hears of a conversation that runs nowhere: that nothing runs it
//! (`cannotSend: notRunning`, unless it gives a reason of its own), so that the phone says so
//! before anyone types; and whether it can take it up again (`cannotResume`, none when it can),
//! as the chat service finds it then (`chat/take_up.rs`).

use cm_chat_proto::{CannotSend, ChatEvent, ChatEventBody, ChatOpened, ChatRef, ChatStatus};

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

/// A status that runs nowhere says, besides, whether the phone can take it up again.
async fn say_whether_it_goes_on(service: &ChatService, chat: &ChatRef, status: &mut ChatStatus) {
    if may_say_why(status) {
        status.cannot_resume = service.resume_block(chat).await;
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

/// Both, for what a phone is given on opening a conversation.
pub(super) async fn say_on(service: &ChatService, chat: &ChatRef, opened: &mut ChatOpened) {
    say_not_running_on(opened);
    say_whether_it_goes_on_at(service, chat, opened).await;
}

/// Both, for a batch of a conversation's events.
pub(super) async fn say_in(service: &ChatService, chat: &ChatRef, events: &mut [ChatEvent]) {
    say_not_running_in(events);
    say_whether_it_goes_on_in(service, chat, events).await;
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
