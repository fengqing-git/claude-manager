//! The past of a conversation with Antigravity, as whoever looks at it reads it: all of one that
//! nobody has open here, and of one that is open what its memory no longer has. `agy` tells a past
//! only whole, so it is read from what the daemon keeps of it (`agy/kept`), which is brought up to
//! date first where agy can be asked (`crate::agy::conversations`); where it cannot, the page says
//! so. No Linux is started for it.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use cm_chat::agy::past::{AgyPast, AgyPastPage};
use cm_proto::chat::{
    CannotResume, CannotSend, Capability, ChatControls, ChatItem, ChatItemsPage, ChatRef,
    ChatSnapshot, ChatStatus, ConversationState, ImageType, ItemBody, ItemTextPage, ItemTextQuery,
    KeptCopy, Provider, Timestamp,
};
use cm_proto::{ApiError, ErrorCode};
use cm_store::ProviderConversation;
use tokio::time::Instant;

use super::agy::kept;
use super::archive::model_id;
use super::history::{RECORD_EPOCH, Read, no_text, of_account, off_the_threads};
use super::paging::{BEFORE, empty};
use super::refusals::unknown_chat;
use super::service::{ChatService, Found};
use crate::agy::conversations::written;

/// How long one is waited for that `agy` has yet to name.
const NAMED_WITHIN: Duration = Duration::from_secs(5);

/// Where the past of a conversation with an account's agy is.
pub(crate) struct AgySource {
    /// The account's own folder, with what is kept of it.
    pub(crate) folder: PathBuf,
    /// As it was listed last.
    pub(crate) listed: Option<ProviderConversation>,
    /// Why what is kept may lack what was said last.
    pub(crate) stale: Option<ApiError>,
}

/// What was read last of one, for the page that is asked for next.
pub(super) struct Held {
    past: AgyPast,
    /// When that was written, and how long it was.
    written: (SystemTime, u64),
}

impl Held {
    pub(super) fn approx_bytes(&self) -> usize {
        self.past.approx_bytes()
    }
}

/// Where a page is wanted.
pub(super) enum Place {
    Newest,
    /// Before this item.
    Before(String),
    /// Behind what memory holds, whose oldest message this is: all there is where that is not in it.
    Behind(Option<String>),
}

struct Answer<T> {
    found: T,
    source: AgySource,
    written_at: SystemTime,
}

impl<T> Answer<T> {
    /// What the page says of itself where it may not be all there is.
    fn kept(&self) -> Option<KeptCopy> {
        self.source.stale.as_ref()?;
        Some(KeptCopy {
            until: Timestamp::try_from(self.written_at).ok()?,
            is_cut: false,
        })
    }
}

impl ChatService {
    /// `chat.open` of one that nobody has open: the newest page of its past.
    pub(super) async fn agy_snapshot(&self, chat: &ChatRef) -> Result<ChatSnapshot, ApiError> {
        let read = self
            .read_agy(chat, true, |past| past.page(None, None))
            .await?;
        let kept = read.kept();
        let is_missing = read.source.stale.as_ref();
        let is_missing =
            is_missing.is_some_and(|why| why.code == ErrorCode::ProviderConversationMissing);
        let (title, cwd) = match read.source.listed {
            Some(listed) => (listed.title.or(listed.preview), listed.cwd),
            None => (None, String::new()),
        };
        let page = page_of(read.found, kept);
        Ok(ChatSnapshot {
            chat: chat.clone(),
            provider: Provider::Antigravity,
            epoch: RECORD_EPOCH.to_owned(),
            next: 1,
            title: title.unwrap_or_default(),
            cwd: cm_model::windows_host_path(&cwd).unwrap_or(cwd),
            status: ChatStatus {
                state: ConversationState::Finished,
                need: None,
                is_live: false,
                turn_started_at: None,
                turn_tokens: 0,
                cannot_send: Some(CannotSend::NotRunning),
                cannot_resume: is_missing.then_some(CannotResume::NoRecord),
                is_unseen: false,
                engine_block: None,
                cannot_start: None,
                codex_block: None,
                provider_block: None,
            },
            controls: ChatControls::default(),
            queue: Vec::new(),
            items: page.items,
            earlier: page.earlier,
            kept: page.kept,
        })
    }

    /// A page of the past of `chat` with up to `limit` items.
    pub(super) async fn agy_page(
        &self,
        chat: &ChatRef,
        place: Place,
        limit: Option<u32>,
    ) -> Result<ChatItemsPage, ApiError> {
        // Who goes on in it has what they need to have been told already.
        let is_first = matches!(place, Place::Newest);
        let read = self
            .read_agy(chat, is_first, move |past| match &place {
                Place::Newest => past.page(None, limit),
                Place::Before(item) => past.page(Some(item), limit),
                Place::Behind(oldest) => oldest
                    .as_deref()
                    .and_then(|oldest| past.page(Some(oldest), limit))
                    .or_else(|| past.page(None, limit)),
            })
            .await?;
        let kept = read.kept();
        Ok(page_of(read.found, kept))
    }

    /// `chat.itemText` of an item that memory has no more, or never had, for a viewer given
    /// `granted`.
    pub(super) async fn agy_text(
        &self,
        query: ItemTextQuery,
        granted: &[Capability],
    ) -> Result<ItemTextPage, ApiError> {
        let ItemTextQuery { chat, item, offset } = query;
        let granted = granted.to_vec();
        let read = self.read_agy(&chat, false, move |past| {
            let is_theirs = past.item(&item)?.body.is_text_for(&granted);
            is_theirs.then(|| past.text(&item, offset)).flatten()
        });
        read.await?.found.ok_or_else(no_text)
    }

    /// Item `item` of the past of `chat`, whole.
    pub(super) async fn agy_item(&self, chat: &ChatRef, item: &str) -> Option<ChatItem> {
        let item = item.to_owned();
        let read = self.read_agy(chat, false, move |past| past.item(&item).cloned());
        read.await.ok()?.found
    }

    /// Image `id` of a message in the past of `chat`.
    pub(super) async fn agy_image(
        &self,
        chat: &ChatRef,
        id: &str,
    ) -> Result<(ImageType, Arc<Vec<u8>>), ApiError> {
        let image = id.to_owned();
        let read = self
            .read_agy(chat, false, move |past| type_of(past, &image))
            .await?;
        let gone = || ApiError::not_found("image", "?");
        let kind = read.found.ok_or_else(gone)?;
        let (folder, image) = (read.source.folder, id.to_owned());
        let session = self.agy_name(chat).await?;
        let bytes = off_the_threads(move || Ok(kept::image(&folder, &session, &image))).await?;
        Ok((kind, Arc::new(bytes.ok_or_else(gone)?)))
    }

    /// Runs `read` on what is kept of `chat`, off the async threads. `is_first`: it is brought up
    /// to date before.
    async fn read_agy<T: Send + 'static>(
        &self,
        chat: &ChatRef,
        is_first: bool,
        read: impl FnOnce(&AgyPast) -> T + Send + 'static,
    ) -> Result<Answer<T>, ApiError> {
        let answer = self.read_agy_copy(chat, is_first, read).await;
        let why = match &answer {
            Err(why) => Some(why),
            // While its Linux is off the copy is what there is.
            Ok(read) => read
                .source
                .stale
                .as_ref()
                .filter(|why| why.code != ErrorCode::InstanceNotRunning),
        };
        self.history.heard(chat, why);
        answer.map_err(|error| of_account(chat.instance, error))
    }

    async fn read_agy_copy<T: Send + 'static>(
        &self,
        chat: &ChatRef,
        is_first: bool,
        read: impl FnOnce(&AgyPast) -> T + Send + 'static,
    ) -> Result<Answer<T>, ApiError> {
        let session = self.agy_name(chat).await?;
        // Whichever of its names it was asked for by.
        let known_as = ChatRef {
            instance: chat.instance,
            session: session.clone(),
        };
        let archive = &self.surroundings.archive;
        let source = archive
            .agy_source(model_id(chat.instance), &session, is_first)
            .await?;
        let _turn = self.history.my_turn(&known_as).await;
        let held = match self.history.take(&known_as) {
            Some(Read::Antigravity(held)) => Some(held),
            Some(Read::Claude(_) | Read::Codex(_)) | None => None,
        };
        let folder = source.folder.clone();
        let found = off_the_threads(move || {
            let Some(written) = written(&folder, &session) else {
                return Ok(None);
            };
            let held = held.filter(|held| held.written == written).or_else(|| {
                let past = kept::past(&folder, &session)?;
                Some(Box::new(Held { past, written }))
            });
            Ok(held.map(|held| (read(&held.past), held)))
        });
        match found.await? {
            Some((found, held)) => {
                let written_at = held.written.0;
                self.history.put(known_as, Read::Antigravity(held));
                Ok(Answer {
                    found,
                    source,
                    written_at,
                })
            }
            None => Err(source.stale.unwrap_or_else(unknown_chat)),
        }
    }

    /// What agy calls `chat`. One that was begun or forked here has no name of agy's own at first.
    async fn agy_name(&self, chat: &ChatRef) -> Result<String, ApiError> {
        let Found::Live(live) = self.find(chat) else {
            return Ok(chat.session.clone());
        };
        let now = live.named(Instant::now() + NAMED_WITHIN).await;
        if !live.is_stand_in(&now.chat) {
            return Ok(now.chat.session);
        }
        Err(match now.ended {
            Some(_) => unknown_chat(),
            None => ApiError::new(
                ErrorCode::GuestUnreachable,
                "agy has not named the conversation yet",
            ),
        })
    }
}

fn page_of(page: Option<AgyPastPage>, kept: Option<KeptCopy>) -> ChatItemsPage {
    match page {
        Some(page) => ChatItemsPage {
            items: page.items,
            earlier: page.earlier.map(|item| format!("{BEFORE}{item}")),
            kept,
        },
        None => empty(),
    }
}

fn type_of(past: &AgyPast, image: &str) -> Option<ImageType> {
    let items = past.turns.iter().rev().flat_map(|turn| &turn.items);
    let mut images = items.filter_map(|item| match &item.body {
        ItemBody::User { images, .. } => Some(images),
        _ => None,
    });
    let found = images.find_map(|images| images.iter().find(|one| one.id == image))?;
    Some(found.media_type)
}
