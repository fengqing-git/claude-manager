//! What a phone is shown of a conversation, decided here a second time on the way out. The chat
//! service has already taken out what only the desktop gets (`redact_for` with the phone's
//! viewer); this builds every item, event, snapshot, page and answer anew from only what a phone
//! may see (`docs/protocol.md`, 手機看不到的內容), so that a field the service let through, or
//! one the chat contract adds later, never reaches a phone. Each struct and each kind is named in
//! full, without `..`, so that a new one does not build until someone decides it here.
//!
//! Kept: the person's words and images, Claude's words, a tool call's name, kind, group, one-line
//! target, state and file change, a card whole (a permission card's `detail` is what is approved,
//! so it goes whole), notices, a turn's end, worktree items. Taken out: a message's `ref`,
//! thinking's text, a tool's input, output and typed detail (what a call of 駕駛員's tools came to
//! stays, in 協作's conversations alone), a sub-session card's prompt, a slash
//! command's output, a background task's summary, and the plain-text fallback of anything that
//! lost its content. Streamed pieces are kept only for Claude's words this phone was shown
//! streaming. From the person's words, queued and taken back ones too, goes the app's note
//! about attached files ([`attachment_note`]). From a message of 協作's goes a command a member
//! asked to have approved, as from that call's line, and the note that came with the decision on
//! it: they show at the computer. What comes after a decision stays where the record of decisions
//! says where that ends ([`decided`]), and goes with it where it does not.
//!
//! A phone its session gave `fullItems` ([`Sight::Full`], `remote.md` 第二期契約) keeps thinking,
//! each item and its streamed pieces within
//! [`MAX_STREAMED_THINKING_BYTES`](cm_remote::api::limits::MAX_STREAMED_THINKING_BYTES), a slash
//! command's output, a background task's summary and a sub-session card's prompt. A tool call
//! stays its line in every item it is sent: the rest is `chat.toolDetail`'s, a page at a time.

pub(crate) mod attachment_note;
mod controls;
pub(crate) mod decided;
mod items;
mod stream;

use cm_chat_proto::{Capability, CardAsk, ChatItem, ItemBody};

use super::chats::PhoneViewer;

pub(crate) use controls::{controls, mode, mode_and_previous};
#[cfg(test)]
use items::item;
pub(crate) use items::{command_result, not_crews, page, queue, tool_lines, without_tool_detail};
pub(crate) use stream::{ShownFeed, Streaming};

/// How much of a conversation's items a phone is shown: what the first version gives, or what
/// `fullItems` adds when its session was given it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Sight {
    #[default]
    Lines,
    Full,
}

impl Sight {
    pub(crate) fn of(viewer: &PhoneViewer) -> Self {
        if viewer.capabilities.contains(&Capability::FullItems) {
            Self::Full
        } else {
            Self::Lines
        }
    }
}

/// Ids under which only Claude Code's record holds an item, by kind: the person's (`u`) and
/// Claude's (`a`) words, the only ones a phone may read whole from there; and thinking (`t`),
/// for a phone shown it.
const RECORD_TEXTS: [&str; 4] = ["u-", "u@", "a-", "a@"];
const RECORD_THINKING: [&str; 2] = ["t-", "t@"];
/// Ids that only name a person's image: one a message took here, or one of a message in Claude
/// Code's record. A tool's image has no id; it is in its call's detail, which a phone never gets.
const PERSON_IMAGES: [&str; 3] = ["img-", "i-", "i@"];

/// Whether a phone may read the whole text of item `id` with `chat.itemText`, as memory holds it
/// (`held`), or as only the record does (`None`): the person's and Claude's words, and what a
/// permission card or a plan asks; thinking only when it is shown thinking; never what a tool
/// gave back, which only `chat.toolDetail` gives.
pub(crate) fn may_read_text(held: Option<&ChatItem>, id: &str, sight: Sight) -> bool {
    match held.map(|item| &item.body) {
        Some(ItemBody::User { .. } | ItemBody::Assistant { .. }) => true,
        Some(ItemBody::Card(card)) => matches!(
            card.ask,
            CardAsk::Permission { .. } | CardAsk::PlanReview { .. }
        ),
        Some(ItemBody::Thinking { .. }) => sight == Sight::Full,
        Some(
            ItemBody::Tool(_)
            | ItemBody::Notice { .. }
            | ItemBody::TurnEnd { .. }
            | ItemBody::Command { .. }
            | ItemBody::Worktree { .. }
            | ItemBody::TaskResult { .. }
            | ItemBody::Unknown,
        ) => false,
        None => {
            RECORD_TEXTS.iter().any(|kind| id.starts_with(kind))
                || (sight == Sight::Full && RECORD_THINKING.iter().any(|kind| id.starts_with(kind)))
        }
    }
}

/// Whether item `id`, as memory holds it (`held`) or as only the record does (`None`), is a
/// person's message, whose whole text a phone is given without the attachment note.
pub(crate) fn is_persons(held: Option<&ChatItem>, id: &str) -> bool {
    match held {
        Some(item) => matches!(item.body, ItemBody::User { .. }),
        None => id.starts_with("u-") || id.starts_with("u@"),
    }
}

/// Whether `id` can only name a person's image.
pub(crate) fn may_read_image(id: &str) -> bool {
    PERSON_IMAGES.iter().any(|kind| id.starts_with(kind))
}

#[cfg(test)]
mod full_tests;
#[cfg(test)]
mod tests;
