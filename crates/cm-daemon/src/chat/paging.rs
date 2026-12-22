//! `chat.items`: older items, first from memory (cursors `o…`, the engine's), then from the
//! record, where the engine's `history_boundary` says it goes on: before the oldest message of
//! the person's memory holds whose `user_ref` came (`hb.u-<uuid>`), or before everything when
//! all of the record is older (`hn`, as a conversation taken up starts); not at all when memory
//! holds the whole conversation. The cursor is given whether or not the record can be read
//! now: a conversation with a past never looks like a new one, and its page says what keeps it
//! away. A record page is before one of the record's items (`hb.<item>`) or carries the record's
//! own cursor (`h1.…`). Where memory began mid-turn, the record repeats the end of that turn once.

use cm_chat::conversation::HistoryBoundary;
use cm_proto::chat::limits::MAX_PAGE_ITEMS;
use cm_proto::chat::{
    ChatItem, ChatItemsPage, ChatItemsQuery, ChatOpened, ChatRef, ItemBody, ViewerRequest,
};
use cm_proto::{ApiError, ErrorCode};

use super::archive::from_history;
use super::handlers::check;
use super::runners::EndedChat;
use super::service::{ChatService, Found, Live, gone};
use super::viewers::Viewer;

/// Pages of a record looked through for the message memory begins at.
const MAX_SCANNED_PAGES: usize = 50;
/// Pages of memory looked through for its oldest message of the person's.
const MAX_MEMORY_PAGES: usize = 20;
const NEWEST: &str = "hn";
pub(super) const BEFORE: &str = "hb.";

/// Where a live or ended conversation's memory is.
pub(super) enum Memory<'a> {
    Live(&'a Live),
    Ended(&'a EndedChat),
}

impl Memory<'_> {
    async fn items(&self, query: ChatItemsQuery) -> Result<ChatItemsPage, ApiError> {
        match self {
            Self::Live(live) => live.runner.items(query).await.map_err(gone),
            Self::Ended(ended) => Ok(ended.items(&query)),
        }
    }

    async fn reference_of(&self, item: &str) -> Option<String> {
        match self {
            Self::Live(live) => live
                .runner
                .reference_of(item.to_owned())
                .await
                .ok()
                .flatten(),
            Self::Ended(ended) => ended.reference_of(item),
        }
    }

    async fn history_boundary(&self) -> Option<HistoryBoundary> {
        match self {
            Self::Live(live) => live.runner.history_boundary().await.ok(),
            Self::Ended(ended) => Some(ended.history_boundary()),
        }
    }

    /// The cursor into the record past what memory gives, when the conversation has a past there.
    async fn record_cursor(&self) -> Option<String> {
        match self.history_boundary().await? {
            HistoryBoundary::None => None,
            HistoryBoundary::Latest => Some(NEWEST.to_owned()),
            HistoryBoundary::Before { reference, .. } => {
                Some(format!("{BEFORE}{}", person(&reference)))
            }
        }
    }
}

fn is_person(item: &ChatItem) -> bool {
    matches!(item.body, ItemBody::User { .. })
}

fn empty() -> ChatItemsPage {
    ChatItemsPage {
        items: Vec::new(),
        earlier: None,
    }
}

impl ChatService {
    /// `chat.items`, without what `viewer` is not given.
    pub(crate) async fn items(
        &self,
        viewer: &Viewer,
        query: ChatItemsQuery,
    ) -> Result<ChatItemsPage, ApiError> {
        let owned = match viewer.as_plugin() {
            Some(plugin) => {
                let live = self.live(&self.resolve(&query.chat))?;
                super::plugin_chats::check_owner(plugin, &live)?;
                Some((plugin, live))
            }
            None => None,
        };
        let mut page = self.page(query).await?;
        page.redact_for(&viewer.capabilities);
        if let Some((plugin, live)) = owned {
            // What the person typed in the terminal may have come in while the page was read:
            // its takeover is marked before its item, so a page that holds it fails here.
            super::plugin_chats::check_owner(plugin, &live)?;
            super::plugin_chats::cut_page(&mut page);
        }
        Ok(page)
    }

    pub(super) async fn page(&self, mut query: ChatItemsQuery) -> Result<ChatItemsPage, ApiError> {
        check(query.validate())?;
        query.chat = self.resolve(&query.chat);
        let limit = query.limit.unwrap_or(MAX_PAGE_ITEMS);
        let chat = query.chat.clone();
        let cursor = query.cursor.clone();
        if cursor.starts_with('o') {
            return match self.find(&chat) {
                Found::Live(live) => memory_page(&Memory::Live(&live), query).await,
                Found::Ended { ended, .. } => memory_page(&Memory::Ended(&ended), query).await,
                Found::Closed => Err(ApiError::invalid_request("the cursor is no longer good")),
            };
        }
        if let Some(item) = cursor.strip_prefix(BEFORE) {
            return self.before(&chat, item.to_owned(), limit).await;
        }
        if cursor == NEWEST {
            let found = match self.find(&chat) {
                Found::Live(live) => oldest_reference(&chat, &Memory::Live(&live)).await,
                Found::Ended { ended, .. } => oldest_reference(&chat, &Memory::Ended(&ended)).await,
                Found::Closed => None,
            };
            return match found {
                Some(reference) => self.before(&chat, person(&reference), limit).await,
                None => self.recorded(&chat, None, limit).await,
            };
        }
        let own = self.recorded(&chat, Some(cursor.clone()), limit).await;
        // Given before a fork had a record of its own, the cursor is good in the other's.
        let origin = match &own {
            Err(error) if error.code == ErrorCode::InvalidRequest => self.origin_of(&chat),
            _ => None,
        };
        match origin {
            Some(origin) => self.recorded(&origin, Some(cursor), limit).await.or(own),
            None => own,
        }
    }

    /// The page of the record of `chat` its own `cursor` leads to; without one, the newest.
    async fn recorded(
        &self,
        chat: &ChatRef,
        cursor: Option<String>,
        limit: u32,
    ) -> Result<ChatItemsPage, ApiError> {
        self.with_history(chat, move |history| {
            history
                .page(cursor.as_deref(), Some(limit))
                .map_err(|error| from_history(&error))
        })
        .await
    }

    /// A snapshot that holds all of memory leads into the record too.
    pub(super) async fn lead_into_record(&self, live: &Live, opened: &mut ChatOpened) {
        if let ChatOpened::Snapshot(snapshot) = opened
            && snapshot.earlier.is_none()
        {
            snapshot.earlier = Memory::Live(live).record_cursor().await;
        }
    }

    /// The record's items before its item `id`, newest first back from it.
    async fn before(
        &self,
        chat: &ChatRef,
        id: String,
        limit: u32,
    ) -> Result<ChatItemsPage, ApiError> {
        self.with_history(chat, move |history| {
            let mut cursor: Option<String> = None;
            for _ in 0..MAX_SCANNED_PAGES {
                let page = history
                    .page(cursor.as_deref(), Some(MAX_PAGE_ITEMS))
                    .map_err(|error| from_history(&error))?;
                let Some(at) = page.items.iter().position(|item| item.id == id) else {
                    match page.earlier {
                        Some(earlier) => {
                            cursor = Some(earlier);
                            continue;
                        }
                        None => return Ok(empty()),
                    }
                };
                if at == 0 {
                    return match page.earlier {
                        Some(earlier) => history
                            .page(Some(earlier.as_str()), Some(limit))
                            .map_err(|error| from_history(&error)),
                        None => Ok(empty()),
                    };
                }
                let mut items = page.items;
                items.truncate(at);
                let skip = items.len().saturating_sub(limit as usize);
                let kept = items.split_off(skip);
                // What the limit left out of this page comes next, before the oldest kept.
                let earlier = match kept.first() {
                    Some(oldest) if skip > 0 => Some(format!("{BEFORE}{}", oldest.id)),
                    _ => page.earlier,
                };
                return Ok(ChatItemsPage {
                    items: kept,
                    earlier,
                });
            }
            Ok(empty())
        })
        .await
    }
}

async fn memory_page(
    memory: &Memory<'_>,
    query: ChatItemsQuery,
) -> Result<ChatItemsPage, ApiError> {
    let mut page = memory.items(query).await?;
    if page.earlier.is_none() {
        page.earlier = memory.record_cursor().await;
    }
    Ok(page)
}

/// The record's item for the person's message whose `uuid` is `reference`.
fn person(reference: &str) -> String {
    format!("u-{reference}")
}

/// The `uuid` of the oldest message of the person's that memory holds.
async fn oldest_reference(chat: &ChatRef, memory: &Memory<'_>) -> Option<String> {
    let mut cursor = format!("o{}", u64::MAX);
    let mut oldest = None;
    for _ in 0..MAX_MEMORY_PAGES {
        let query = ChatItemsQuery {
            chat: chat.clone(),
            cursor: cursor.clone(),
            limit: None,
        };
        let page = memory.items(query).await.ok()?;
        if let Some(item) = page.items.iter().find(|item| is_person(item)) {
            oldest = Some(item.id.clone());
        }
        match page.earlier {
            Some(earlier) if earlier.starts_with('o') => cursor = earlier,
            _ => break,
        }
    }
    memory.reference_of(&oldest?).await
}
