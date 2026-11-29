//! A conversation that `/clear` ended while the same `claude` went on: its log ends with
//! `Cleared {next}`, and it stays readable for as long as the service keeps it (stage2.md,
//! `/clear` 與 session id).

use std::sync::{Mutex, MutexGuard, PoisonError};

use cm_chat::conversation::{Conversation, HistoryBoundary, ItemText};
use cm_proto::chat::{
    ChatItem, ChatItemsPage, ChatItemsQuery, ChatOpened, ChatRef, ItemTextQuery, OpenChat,
    Timestamp,
};

#[derive(Debug)]
pub(crate) struct EndedChat {
    chat: ChatRef,
    conversation: Mutex<Conversation>,
}

impl EndedChat {
    pub(crate) fn new(conversation: Conversation) -> Self {
        Self {
            chat: conversation.chat().clone(),
            conversation: Mutex::new(conversation),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Conversation> {
        self.conversation
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn chat(&self) -> &ChatRef {
        &self.chat
    }

    /// `chat.open`: nothing is added to an ended log, so this is all there is.
    pub(crate) fn open(&self, request: &OpenChat) -> ChatOpened {
        self.lock().open(Timestamp::now(), request).0
    }

    pub(crate) fn items(&self, query: &ChatItemsQuery) -> ChatItemsPage {
        self.lock().items_before(query)
    }

    pub(crate) fn item_text(&self, query: &ItemTextQuery) -> Option<ItemText> {
        self.lock().find_item_text(query)
    }

    pub(crate) fn item(&self, item: &str) -> Option<ChatItem> {
        self.lock().item(item).cloned()
    }

    /// The id the session file gives a person's message, for paging back through its history.
    pub(crate) fn reference_of(&self, item: &str) -> Option<String> {
        self.lock().reference_of(item).map(str::to_owned)
    }

    /// Where `chat.items` goes on in Claude Code's record once its memory ran out.
    pub(crate) fn history_boundary(&self) -> HistoryBoundary {
        self.lock().history_boundary()
    }
}
