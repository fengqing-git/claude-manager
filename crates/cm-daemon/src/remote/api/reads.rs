//! The work behind what a phone reads of a conversation: opening it, paging back, a whole text,
//! a piece of an image, and saying it saw it. What comes back goes through [`super::shown`] on
//! its way out, and a whole text or an image a phone may not read never reaches the service.

use std::sync::Arc;

use cm_chat_proto::{
    ChatImageQuery, ChatItemsQuery, ChatOpened, ItemTextPage, ItemTextQuery, MarkChatSeen, OpenChat,
};
use cm_remote::api::{ApiError, ApiResponse, Done, Missing, limits};

use super::chats::{Chats, PhoneViewer};
use super::deferred::{smaller_chunk, smaller_text};
use super::errors::to_phone;
use super::shown::attachment_note::without_attachment_note;
use super::shown::{self, ShownFeed, Streaming};
use super::work::Job;
use crate::remote::service::Answer;

/// `chat.open`. What its notifications showed stays recorded: a phone looks at the card before
/// it answers from a notification, and the answer is still held to what that one showed.
pub(super) fn open(chats: Arc<dyn Chats>, viewer: PhoneViewer, request: OpenChat) -> Job {
    Job::Free(Box::pin(async move {
        let chat = request.chat.clone();
        let asked_epoch = request.epoch.clone().unwrap_or_default();
        let (opened, feed) = chats
            .open(&viewer, request)
            .await
            .map_err(|error| to_phone(&error))?;
        let mut streaming = Streaming::of(chats.is_crews(&chat));
        let opened = streaming.opened(opened);
        let epoch = match &opened {
            ChatOpened::Snapshot(snapshot) => snapshot.epoch.clone(),
            ChatOpened::Events { .. } | ChatOpened::Unknown => asked_epoch,
        };
        Ok(Answer::Opened {
            chat,
            epoch,
            opened,
            feed: Box::new(ShownFeed::new(feed, streaming)),
        })
    }))
}

pub(super) fn items(chats: Arc<dyn Chats>, viewer: PhoneViewer, query: ChatItemsQuery) -> Job {
    Job::Free(Box::pin(async move {
        let is_crews = chats.is_crews(&query.chat);
        let page = chats
            .items(&viewer, query)
            .await
            .map_err(|error| to_phone(&error))?;
        let page = shown::page(page, is_crews);
        Ok(Answer::ready(ApiResponse::ChatItems(page)))
    }))
}

/// Only what [`shown::may_read_text`] lets a phone read whole reaches the service.
pub(super) fn item_text(chats: Arc<dyn Chats>, viewer: PhoneViewer, query: ItemTextQuery) -> Job {
    Job::Free(Box::pin(async move {
        let held = chats.item(&query.chat, &query.item).await;
        if !shown::may_read_text(held.as_ref(), &query.item) {
            return Err(ApiError::NotFound {
                what: Missing::Item,
            });
        }
        let page = if shown::is_persons(held.as_ref(), &query.item) {
            persons_text(&chats, &viewer, query).await?
        } else {
            let offset = query.offset;
            let page = chats
                .item_text(&viewer, query)
                .await
                .map_err(|error| to_phone(&error))?;
            smaller_text(offset, page)?
        };
        Ok(Answer::ready(ApiResponse::ItemText(page)))
    }))
}

/// A page of a person's message as a phone is shown it. The attachment note may lie across the
/// service's pages: the whole is read, and offsets are into what the phone is shown of it.
async fn persons_text(
    chats: &Arc<dyn Chats>,
    viewer: &PhoneViewer,
    query: ItemTextQuery,
) -> Result<ItemTextPage, ApiError> {
    let mut whole = String::new();
    let mut offset = 0;
    loop {
        let asked = ItemTextQuery {
            offset,
            ..query.clone()
        };
        let page = chats
            .item_text(viewer, asked)
            .await
            .map_err(|error| to_phone(&error))?;
        whole.push_str(&page.text);
        match page.next {
            Some(next) if next > offset => offset = next,
            _ => break,
        }
    }
    limits::item_text_page(&without_attachment_note(&whole, false), query.offset)
}

/// Only an id that can name nothing but a person's image reaches the service.
pub(super) fn image(chats: Arc<dyn Chats>, query: ChatImageQuery) -> Result<Job, ApiError> {
    if !shown::may_read_image(&query.image) {
        return Err(ApiError::NotFound {
            what: Missing::Image,
        });
    }
    Ok(Job::Free(Box::pin(async move {
        let offset = query.offset;
        let chunk = chats.image(query).await.map_err(|error| to_phone(&error))?;
        Ok(Answer::ready(ApiResponse::ChatImage(smaller_chunk(
            offset, chunk,
        )?)))
    })))
}

/// `chat.seen`: the service tells every viewer, and the notifications follow.
pub(super) fn seen(chats: Arc<dyn Chats>, request: MarkChatSeen) -> Job {
    Job::Free(Box::pin(async move {
        chats
            .seen(&request.chat)
            .await
            .map_err(|error| to_phone(&error))?;
        Ok(Answer::ready(ApiResponse::MarkSeen(Done {})))
    }))
}
