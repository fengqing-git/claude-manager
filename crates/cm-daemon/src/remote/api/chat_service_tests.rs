use cm_chat_proto::{
    CardAsk, ChatControls, ChatStatus, ConversationState, PermissionModeId, Timestamp,
};

use super::*;
use crate::chat::current::{QueuedWhole as Whole, WaitingCard as Waiting};

#[test]
fn where_a_conversation_stands_reads_as_the_checks_take_it() {
    let ask = CardAsk::Question {
        questions: Vec::new(),
    };
    let now = ChatNow {
        chat: ChatRef {
            instance: uuid::Uuid::nil().into(),
            session: "33333333-2222-4333-8444-555555555555".into(),
        },
        title: "Fix login".into(),
        status: ChatStatus {
            state: ConversationState::NeedsAnswer,
            need: None,
            is_live: true,
            turn_started_at: None,
            turn_tokens: 0,
            cannot_send: None,
            cannot_resume: None,
            is_unseen: false,
            engine_block: None,
            cannot_start: None,
        },
        mode: Some(PermissionModeId::Plan),
        model: None,
        controls: ChatControls {
            mode: Some(PermissionModeId::Plan),
            ..ChatControls::default()
        },
        cards: vec![Waiting {
            card: "c1".into(),
            ask: ask.clone(),
            since: Timestamp::UNIX_EPOCH,
        }],
        settled: vec!["c0".into()],
        queued: vec![Whole {
            id: "q1".into(),
            text: "the whole message".into(),
            images: Vec::new(),
        }],
        last_line: Some("Done.".into()),
        is_watched: false,
    };
    let state = state_of(now);
    let waiting = state.waiting("c1").expect("still waits");
    assert_eq!(waiting.card.ask, ask);
    assert_eq!(waiting.since, Some(Timestamp::UNIX_EPOCH));
    assert!(state.is_settled("c0") && !state.is_settled("c1"));
    assert_eq!(state.queued[0].text, "the whole message");
    assert_eq!(state.controls.mode, Some(PermissionModeId::Plan));
    assert_eq!(state.last_line.as_deref(), Some("Done."));
}

#[test]
fn a_phone_is_the_viewer_its_pairing_named() {
    let phone = PhoneViewer {
        phone: uuid::Uuid::from_bytes([7; 16]),
        name: "Zoe 的 iPhone".into(),
        capabilities: super::super::chats::viewer_capabilities(false),
    };
    let seen = viewer(&phone);
    assert_eq!(seen.id, phone.id());
    assert_eq!(seen.reference(), phone.reference());
    assert!(!seen.is_desktop());
    assert!(!seen.has(cm_chat_proto::Capability::FullAccess));
}
