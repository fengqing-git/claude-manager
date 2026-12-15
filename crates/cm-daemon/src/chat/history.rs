//! A conversation's record as viewers read it (stage2.md, 列表與歷史): one that is not live opens
//! as a snapshot of its record's newest page (`isLive: false`, and `cannotSend` says whether it
//! runs elsewhere or nowhere), and its long texts and images
//! are read from the record too, as are a live one's once memory no longer has them: a
//! person's message and a tool's output by their ids, a reply and thinking by what memory knew
//! of them (`cm_chat::conversation::LetGo`). Reading a record blocks, so it runs off the async
//! threads; the last few indexed records are kept a while, within a bound on what they take. A
//! record only in the account's Linux cannot be read here: `instance_not_running` while the
//! account is stopped.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_chat::conversation::{ItemText, LetGo, text_page};
use cm_conversations::history::{History, Storage};
use cm_proto::chat::limits::IMAGE_CHUNK_BYTES;
use cm_proto::chat::{
    CannotSend, Capability, ChatImageChunk, ChatImageQuery, ChatItem, ChatOpened, ChatRef,
    ChatSnapshot, ChatStatus, ConversationState, ItemBody, ItemTextPage, ItemTextQuery, OpenChat,
    ViewerRequest,
};
use cm_proto::{ApiError, ErrorCode};
use tokio::time::Instant;

use super::archive::{Location, from_history};
use super::handlers::check;
use super::queue;
use super::service::{ChatService, Found, Watch, unknown_chat};
use super::viewers::{Viewer, Watching};

const KEPT_HISTORIES: usize = 4;
/// What the kept indexes may take together; one larger than this is not kept.
const MAX_KEPT_HISTORY_BYTES: usize = 32 * 1024 * 1024;
const HISTORY_KEPT_FOR: Duration = Duration::from_secs(5 * 60);
/// The epoch of a snapshot read from a record: there is no log to follow.
pub(super) const RECORD_EPOCH: &str = "record";

struct Kept {
    chat: ChatRef,
    history: History,
    bytes: usize,
    at: Instant,
}

/// The last few records read, indexed.
#[derive(Default)]
pub(crate) struct Histories {
    kept: Mutex<Vec<Kept>>,
}

impl Histories {
    fn take(&self, chat: &ChatRef) -> Option<History> {
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.retain(|kept| kept.at.elapsed() < HISTORY_KEPT_FOR);
        let at = kept.iter().position(|kept| &kept.chat == chat)?;
        Some(kept.remove(at).history)
    }

    fn put(&self, chat: ChatRef, history: History) {
        let bytes = history.approx_bytes();
        if bytes > MAX_KEPT_HISTORY_BYTES {
            return;
        }
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.retain(|kept| kept.chat != chat);
        while kept.len() >= KEPT_HISTORIES
            || kept.iter().map(|kept| kept.bytes).sum::<usize>() + bytes > MAX_KEPT_HISTORY_BYTES
        {
            kept.remove(0);
        }
        kept.push(Kept {
            chat,
            history,
            bytes,
            at: Instant::now(),
        });
    }
}

/// `chat.open` of a conversation that is not live: its record's newest page.
pub(super) async fn open(
    service: &Arc<ChatService>,
    viewer: Viewer,
    request: &OpenChat,
) -> Result<Watch, ApiError> {
    let chat = request.chat.clone();
    let mut snapshot = service
        .with_history(&chat, {
            let chat = chat.clone();
            move |history| {
                let page = history
                    .page(None, None)
                    .map_err(|error| from_history(&error))?;
                Ok(ChatSnapshot {
                    chat,
                    epoch: RECORD_EPOCH.to_owned(),
                    next: 1,
                    title: history.title().unwrap_or_default(),
                    cwd: history.cwd().unwrap_or_default().to_owned(),
                    status: ChatStatus {
                        state: ConversationState::Finished,
                        need: None,
                        is_live: false,
                        turn_started_at: None,
                        turn_tokens: 0,
                        cannot_send: None,
                        cannot_resume: None,
                        is_unseen: false,
                        engine_block: None,
                    },
                    controls: cm_proto::chat::ChatControls::default(),
                    queue: Vec::new(),
                    items: page.items,
                    earlier: page.earlier,
                })
            }
        })
        .await?;
    // Nothing goes in from here: it runs elsewhere (only there can anyone send to it), or
    // nowhere until it is taken up again. A phone is told the account it runs under.
    match service.held_elsewhere(&chat.session).await {
        Some(held) => {
            snapshot.status.cannot_send = Some(CannotSend::InUse);
            if let Some(account) = held.account.filter(|_| !viewer.is_desktop()) {
                snapshot.chat.instance = account;
            }
        }
        None => snapshot.status.cannot_send = Some(CannotSend::NotRunning),
    }
    let (outbox, pushes) = queue::outbox();
    let watching = Watching::new(&service.watchers, chat, None, viewer.kind());
    let hold = outbox.clone();
    tokio::spawn(async move {
        let _watching = watching;
        outbox.closed().await;
    });
    Ok(Watch::new(
        &viewer,
        ChatOpened::Snapshot(Box::new(snapshot)),
        pushes,
        Some(hold),
    ))
}

impl ChatService {
    /// Runs `read` on the indexed record of `chat`, off the async threads.
    pub(super) async fn with_history<T: Send + 'static>(
        &self,
        chat: &ChatRef,
        read: impl FnOnce(&mut History) -> Result<T, ApiError> + Send + 'static,
    ) -> Result<T, ApiError> {
        let opened = match self.history.take(chat) {
            Some(history) => Ok(history),
            None => Err(self.storage(chat).await?),
        };
        let (history, answer) = tokio::task::spawn_blocking(move || {
            let mut history = match opened {
                Ok(history) => history,
                Err(storage) => History::open(storage).map_err(|error| from_history(&error))?,
            };
            let answer = read(&mut history);
            Ok::<_, ApiError>((history, answer))
        })
        .await
        .map_err(|error| crate::errors::internal("reading a conversation stopped", &error))??;
        self.history.put(chat.clone(), history);
        answer
    }

    async fn storage(&self, chat: &ChatRef) -> Result<Storage, ApiError> {
        match self.surroundings.archive.locate(chat).await? {
            Location::Here(storage) => Ok(storage),
            Location::Linux { is_running: false } => Err(ApiError::new(
                ErrorCode::InstanceNotRunning,
                "the conversation's record is only in the account's Linux",
            )
            .with_param("account", chat.instance)),
            Location::Linux { is_running: true } => Err(super::unsupported()),
            Location::Nowhere => Err(unknown_chat()),
        }
    }

    pub(super) async fn is_recorded(&self, chat: &ChatRef) -> bool {
        matches!(
            self.surroundings.archive.locate(chat).await,
            Ok(Location::Here(_))
        )
    }

    /// `chat.itemText`: memory first, then the record. A viewer without `terminal` gets only
    /// the texts it may (`ItemBody::is_text_for`): the person's and Claude's words and what a
    /// card asks, and with `fullItems` thinking and a tool's output. Once memory let an item's
    /// whole text go, the record has it: a reply's or
    /// thinking's where memory's print of it knows it again, word for word, any other's under
    /// an id of its own (`record_id`). A text the record does not hold so is `not_found` with
    /// `what: text`, `reason: notInRecord`; an item there never was, `what: item`.
    pub(crate) async fn item_text(
        &self,
        viewer: &Viewer,
        mut query: ItemTextQuery,
    ) -> Result<ItemTextPage, ApiError> {
        check(query.validate())?;
        query.chat = self.resolve(&query.chat);
        let granted = &viewer.capabilities;
        let found = self.find(&query.chat);
        let held = held_in(&found, &query.item).await;
        if let Some(plugin) = viewer.as_plugin() {
            let Found::Live(live) = &found else {
                return Err(super::plugin_chats::not_its_own());
            };
            super::plugin_chats::check_owner(plugin, live)?;
            if !held
                .as_ref()
                .is_some_and(|item| super::plugin_chats::is_text_for_plugin(&item.body))
            {
                return Err(no_text());
            }
        }
        let recorded = match &held {
            Some(item) if !item.body.is_text_for(granted) => return Err(no_text()),
            Some(item) => record_id(item),
            None if is_record_text_for(&query.item, granted) => Some(query.item.clone()),
            None => return Err(no_text()),
        };
        let from_memory = match &found {
            Found::Live(live) => live.runner.item_text(query.clone()).await.ok().flatten(),
            Found::Ended { ended, .. } => ended.item_text(&query),
            Found::Closed => None,
        };
        match from_memory {
            Some(ItemText::Page(page)) => return Ok(page),
            Some(ItemText::InRecord(let_go)) => {
                // The record of the conversation that holds it, whichever of its names was asked.
                let own = match &found {
                    Found::Live(live) => live.chat(),
                    Found::Ended { ended, .. } => ended.chat().clone(),
                    Found::Closed => query.chat.clone(),
                };
                return self.let_go_text(own, query, let_go).await;
            }
            None => {}
        }
        let Some(item) = recorded else {
            return Err(no_text());
        };
        let ItemTextQuery { chat, offset, .. } = query;
        self.with_history(&chat, move |history| {
            history
                .item_text(&item, offset)
                .map_err(|error| from_history(&error))
        })
        .await
    }

    /// A page of a reply's or thinking's whole text that memory let go, from the record's block
    /// its print knows again, paged as memory paged it. Where it was found is kept with the
    /// record's index, so the pages after the first read that one record.
    async fn let_go_text(
        &self,
        chat: ChatRef,
        query: ItemTextQuery,
        let_go: LetGo,
    ) -> Result<ItemTextPage, ApiError> {
        let ItemTextQuery { item, offset, .. } = query;
        let text = self
            .with_history(&chat, move |history| {
                history
                    .let_go_text(&item, &let_go.print, let_go.after.as_deref())
                    .map_err(|error| from_history(&error))
            })
            .await?;
        Ok(text_page(&text, offset))
    }

    /// Item `item` of `chat` as memory holds it, unredacted; `None` when only the record has it.
    /// For the daemon's own checks of what a viewer may read: never for a viewer as it is.
    pub(crate) async fn held_item(&self, chat: &ChatRef, item: &str) -> Option<ChatItem> {
        held_in(&self.find(&self.resolve(chat)), item).await
    }

    /// Item `item` of `chat` whole, as memory holds it or else the record: what a phone given
    /// `fullItems` reads of a tool call. In process only, as [`Self::held_item`].
    pub(crate) async fn whole_item(&self, chat: &ChatRef, item: &str) -> Option<ChatItem> {
        let chat = self.resolve(chat);
        if let Some(held) = held_in(&self.find(&chat), item).await {
            return Some(held);
        }
        let id = item.to_owned();
        self.with_history(&chat, move |history| {
            history.item(&id).map_err(|error| from_history(&error))
        })
        .await
        .ok()
    }

    /// `chat.image`: an image a message took here, else one in the record.
    pub(crate) async fn image(
        &self,
        mut query: ChatImageQuery,
    ) -> Result<ChatImageChunk, ApiError> {
        check(query.validate())?;
        let asked = query.chat.instance;
        query.chat = self.resolve(&query.chat);
        // Kept under the account the message's sender named, which may be either.
        let delivered = [asked, query.chat.instance]
            .into_iter()
            .find_map(|instance| self.images.delivered_bytes(instance, &query.image));
        if let Some((media_type, bytes)) = delivered {
            let start = (query.offset as usize).min(bytes.len());
            let end = (start + IMAGE_CHUNK_BYTES).min(bytes.len());
            return Ok(ChatImageChunk {
                media_type,
                data: STANDARD.encode(&bytes[start..end]),
                next: (end < bytes.len()).then(|| u32::try_from(end).unwrap_or(u32::MAX)),
            });
        }
        let ChatImageQuery {
            chat,
            image,
            offset,
        } = query;
        self.with_history(&chat, move |history| {
            history
                .image(&image, offset)
                .map_err(|error| from_history(&error))
        })
        .await
    }
}

fn no_text() -> ApiError {
    ApiError::not_found("item", "?")
}

async fn held_in(found: &Found, item: &str) -> Option<ChatItem> {
    match found {
        Found::Live(live) => live.runner.item(item.to_owned()).await.ok().flatten(),
        Found::Ended { ended, .. } => ended.item(item),
        Found::Closed => None,
    }
}

/// The id Claude Code's record (`cm_conversations::history`) gives what memory holds as `item`:
/// the person's message by its `ref`, a tool call by its call's id. Claude's words and thinking
/// have no id the bridge and the record share: memory's print of them finds them instead.
fn record_id(item: &ChatItem) -> Option<String> {
    match &item.body {
        ItemBody::User {
            reference: Some(reference),
            ..
        } => Some(format!("u-{reference}")),
        ItemBody::Tool(call) => Some(format!("c-{}", call.call)),
        _ => None,
    }
}

/// What an item only the record holds is, by its id's kind: the person's (`u`) and Claude's
/// (`a`) words for a viewer without `terminal`; with `fullItems`, thinking (`t`) and a tool's
/// output (`c`) too.
fn is_record_text_for(item: &str, granted: &[Capability]) -> bool {
    let full: &[&str] = if granted.contains(&Capability::FullItems) {
        &["t-", "t@", "c-", "c@"]
    } else {
        &[]
    };
    cm_proto::chat::sees_desktop_fields(granted)
        || ["u-", "u@", "a-", "a@"]
            .iter()
            .chain(full)
            .any(|kind| item.starts_with(kind))
}
