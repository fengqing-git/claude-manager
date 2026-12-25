//! The commands decided in a member's conversation, read only where one of its messages tells of
//! a decision: by them a phone is shown what comes after it too.

use cm_chat_proto::{ChatEvent, ChatEventBody, ChatItem, ChatOpened, ChatRef, ItemBody};

use super::super::chats::Chats;
use crate::crew::{DecidedCommands, tells_decision};

/// The commands decided in `chat` where `is_told`: what is shown of it next tells of a decision.
pub(crate) async fn decided_in(
    chats: &dyn Chats,
    chat: &ChatRef,
    is_told: bool,
) -> DecidedCommands {
    if is_told {
        chats.decided_in(chat).await
    } else {
        DecidedCommands::default()
    }
}

pub(crate) fn in_items(items: &[ChatItem]) -> bool {
    items.iter().any(in_item)
}

pub(super) fn in_opened(opened: &ChatOpened) -> bool {
    match opened {
        ChatOpened::Events { events, .. } => in_events(events),
        ChatOpened::Snapshot(snapshot) => in_items(&snapshot.items),
        ChatOpened::Unknown => false,
    }
}

pub(super) fn in_events(events: &[ChatEvent]) -> bool {
    events.iter().any(|event| match &event.body {
        ChatEventBody::ItemAdded { item } | ChatEventBody::ItemChanged { item } => in_item(item),
        _ => false,
    })
}

fn in_item(item: &ChatItem) -> bool {
    matches!(&item.body, ItemBody::User { text, .. } if tells_decision(text))
}
