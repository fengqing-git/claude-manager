//! Each item, page and answer as a phone may see it: built anew, field by field.

use cm_chat_proto::limits::MAX_QUEUE_PREVIEW_CHARS;
use cm_chat_proto::{
    Card, CardAsk, CardState, ChatCommandResult, ChatItem, ChatItemsPage, CrewCall, ItemBody,
    QueuedMessage, ToolCall,
};

use super::attachment_note::without_attachment_note;
use crate::crew::{ASK_CALL, without_command};
use crate::remote::crew::view::text::Places;

/// `item` as a phone may see it.
pub(crate) fn item(item: ChatItem) -> ChatItem {
    let ChatItem {
        id,
        order,
        at,
        fallback,
        body,
    } = item;
    let (body, is_whole) = body_of(body);
    ChatItem {
        id,
        order,
        at,
        fallback: fallback.filter(|_| is_whole),
        body,
    }
}

/// The body a phone may see, and whether it is whole, so that its plain text may go with it.
fn body_of(body: ItemBody) -> (ItemBody, bool) {
    match body {
        ItemBody::User {
            text,
            text_total,
            images,
            from_queue,
            is_automatic,
            reference: _,
        } => {
            let text = without_attachment_note(&text, text_total.is_some());
            // A command a member asked to run stays at the computer.
            let cut = without_command(&text);
            let is_whole = cut.is_none();
            (
                ItemBody::User {
                    text: cut.unwrap_or(text),
                    text_total: text_total.filter(|_| is_whole),
                    images,
                    from_queue,
                    is_automatic,
                    reference: None,
                },
                is_whole,
            )
        }
        ItemBody::Assistant {
            text,
            text_total,
            is_streaming,
        } => (
            ItemBody::Assistant {
                text,
                text_total,
                is_streaming,
            },
            true,
        ),
        ItemBody::Thinking {
            text: _,
            text_total: _,
            is_streaming,
            ended_at,
        } => (
            ItemBody::Thinking {
                text: String::new(),
                text_total: None,
                is_streaming,
                ended_at,
            },
            false,
        ),
        ItemBody::Tool(call) => (ItemBody::Tool(Box::new(tool(*call))), false),
        ItemBody::Card(card) => {
            let (card, is_whole) = card_of(*card);
            (ItemBody::Card(Box::new(card)), is_whole)
        }
        ItemBody::Notice { code, params } => (ItemBody::Notice { code, params }, true),
        ItemBody::TurnEnd {
            reason,
            files,
            duration_ms,
            tokens,
            cost_usd,
        } => (
            ItemBody::TurnEnd {
                reason,
                files,
                duration_ms,
                tokens,
                cost_usd,
            },
            true,
        ),
        ItemBody::Command { name, text: _ } => (
            ItemBody::Command {
                name,
                text: String::new(),
            },
            false,
        ),
        ItemBody::Worktree {
            change,
            name,
            branch,
            base,
            default_branch,
        } => (
            ItemBody::Worktree {
                change,
                name,
                branch,
                base,
                default_branch,
            },
            true,
        ),
        ItemBody::TaskResult {
            task,
            title,
            state,
            summary: _,
        } => (
            ItemBody::TaskResult {
                task,
                title,
                state,
                summary: String::new(),
            },
            false,
        ),
        ItemBody::Unknown => (ItemBody::Unknown, false),
    }
}

/// A call's summary line, without what it was given or gave back.
fn tool(call: ToolCall) -> ToolCall {
    let ToolCall {
        call,
        name,
        category,
        group,
        target,
        state,
        is_blocked,
        file_change,
        input: _,
        output: _,
        output_total: _,
        detail: _,
        ended_at,
        crew,
    } = call;
    // What a member asks to have approved is its line's target: not for a phone.
    let target = target.filter(|_| name != ASK_CALL);
    ToolCall {
        call,
        name,
        category,
        group,
        target,
        state,
        is_blocked,
        file_change,
        input: None,
        output: None,
        output_total: None,
        detail: None,
        ended_at,
        crew: crew.map(|crew| Box::new(crew_call(*crew))),
    }
}

/// An item of a conversation that is none of 協作's: a server of the person's own may have the
/// name 監工's tools have, and what its calls were given is not a phone's.
pub(crate) fn not_crews(mut item: ChatItem) -> ChatItem {
    if let ItemBody::Tool(call) = &mut item.body {
        call.crew = None;
    }
    item
}

/// A call of 監工's tools: what the computer said of it names no place of its own.
fn crew_call(mut call: CrewCall) -> CrewCall {
    let plain = |text: String| Places::default().plain(&text, usize::MAX);
    call.refusal = call.refusal.map(plain);
    for task in &mut call.tasks {
        task.reason = task.reason.take().map(plain);
        task.problem = task.problem.take().map(plain);
    }
    call
}

/// A card as a phone answers it: a permission card's whole `detail` is what it approves.
fn card_of(card: Card) -> (Card, bool) {
    let Card { ask, state } = card;
    let (ask, is_whole) = match ask {
        CardAsk::Permission {
            tool,
            subject,
            description,
            options,
            detail,
            detail_total,
        } => (
            CardAsk::Permission {
                tool,
                subject,
                description,
                options,
                detail,
                detail_total,
            },
            true,
        ),
        CardAsk::Question { questions } => (CardAsk::Question { questions }, true),
        CardAsk::PlanReview {
            plan,
            plan_total,
            then,
        } => (
            CardAsk::PlanReview {
                plan,
                plan_total,
                then,
            },
            true,
        ),
        CardAsk::SubSession { title, prompt: _ } => (
            CardAsk::SubSession {
                title,
                prompt: String::new(),
            },
            false,
        ),
        CardAsk::Unknown => (CardAsk::Unknown, false),
    };
    let state = match state {
        CardState::Pending => CardState::Pending,
        CardState::Answered {
            answer,
            by,
            at,
            viewer,
            label,
        } => CardState::Answered {
            answer,
            by,
            at,
            viewer,
            label,
        },
        CardState::Settled {
            answer,
            outcome,
            reason,
        } => CardState::Settled {
            answer,
            outcome,
            reason,
        },
        CardState::InTerminal { is_expired } => CardState::InTerminal { is_expired },
        CardState::Cancelled => CardState::Cancelled,
        CardState::Unknown => CardState::Unknown,
    };
    (Card { ask, state }, is_whole)
}

pub(crate) fn page(page: ChatItemsPage, is_crews: bool) -> ChatItemsPage {
    let ChatItemsPage { items, earlier } = page;
    let shown = |given| {
        let shown = item(given);
        if is_crews { shown } else { not_crews(shown) }
    };
    ChatItemsPage {
        items: items.into_iter().map(shown).collect(),
        earlier,
    }
}

pub(crate) fn command_result(result: ChatCommandResult) -> ChatCommandResult {
    match result {
        ChatCommandResult::Done => ChatCommandResult::Done,
        ChatCommandResult::Queued { position } => ChatCommandResult::Queued { position },
        ChatCommandResult::AlreadyAnswered { item: answered } => {
            ChatCommandResult::AlreadyAnswered {
                item: item(answered),
            }
        }
        // The person's own message, back to the box it was written in, where the note does not
        // belong.
        ChatCommandResult::Withdrawn { text, images } => ChatCommandResult::Withdrawn {
            text: without_attachment_note(&text, false),
            images,
        },
        ChatCommandResult::Unknown => ChatCommandResult::Unknown,
    }
}

/// The messages waiting, as a phone shows them.
pub(crate) fn queue(waiting: Vec<QueuedMessage>) -> Vec<QueuedMessage> {
    waiting.into_iter().map(queued).collect()
}

fn queued(message: QueuedMessage) -> QueuedMessage {
    let QueuedMessage {
        id,
        key,
        text,
        images,
        is_failed,
        stage,
    } = message;
    // A preview as long as they get may stop inside the note.
    let is_cut = text.chars().count() >= MAX_QUEUE_PREVIEW_CHARS;
    let text = without_attachment_note(&text, is_cut);
    QueuedMessage {
        id,
        key,
        text: without_command(&text).unwrap_or(text),
        images,
        is_failed,
        stage,
    }
}
