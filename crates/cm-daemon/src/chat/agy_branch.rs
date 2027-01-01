//! Going back to a message of a conversation with Antigravity, or going on from an answer in a
//! new one: the copy that Claude Code's bridge makes of its record (`copy_session`) is made here
//! by the account's agy (`crate::agy::conversations`), while the conversation goes on in its own
//! program. Whoever asked takes the copy up as they do Claude's.

use cm_chat::agy::BEGINNING;
use cm_chat::wire::{BridgeMessage, HistoryMessage};
use cm_proto::ApiError;
use cm_proto::chat::{ChatItem, ChatItemsQuery, ItemBody};
use cm_proto::chat_desktop::CopySessionMode;

use super::service::{ChatService, Live, unknown_chat};
use crate::agy::conversations::Until;

/// Pages looked through for the message, newest first.
const MAX_PAGES: usize = 200;

/// The last step before a message, as its `ref` names it.
fn step_of(at: &str) -> Option<u64> {
    at.strip_prefix("step-")?.parse().ok()
}

fn not_there() -> ApiError {
    ApiError::invalid_request("not a message to go back to").with_param("field", "at")
}

impl ChatService {
    /// The answer to `ChatQuestion::CopySession` of the conversation that `live` runs. There is
    /// no copy where nothing was said before the message: whoever goes back to it begins anew.
    pub(super) async fn agy_copied(
        &self,
        live: &Live,
        id: &str,
        at: Option<&str>,
        mode: CopySessionMode,
    ) -> Result<BridgeMessage, ApiError> {
        if self.id_now(live.host.instance, id.to_owned()) != live.chat().session {
            return Err(unknown_chat());
        }
        let message = match (mode, at) {
            (CopySessionMode::All, _) => None,
            (CopySessionMode::Before, Some(at)) => Some((self.message_at(live, at).await?, at)),
            (CopySessionMode::Before, None) => return Err(not_there()),
        };
        let copy = match &message {
            Some((_, BEGINNING)) => None,
            Some((message, at)) => {
                let until = Until {
                    step: step_of(at).ok_or_else(not_there)?,
                    before: message.id.clone(),
                };
                Some(self.agy_copy(live, Some(until)).await?)
            }
            None => Some(self.agy_copy(live, None).await?),
        };
        let (prompt, images) = match message.map(|(message, _)| message.body) {
            Some(ItemBody::User { text, images, .. }) => (text, images.len()),
            _ => (String::new(), 0),
        };
        Ok(BridgeMessage::History(HistoryMessage::SessionCopied {
            request_id: "copied".to_owned(),
            id: copy,
            prompt,
            images: u32::try_from(images).unwrap_or(u32::MAX),
        }))
    }

    async fn agy_copy(&self, live: &Live, until: Option<Until>) -> Result<String, ApiError> {
        let session = live.chat().session;
        let archive = &self.surroundings.archive;
        archive.fork_agy(live.host.instance, &session, until).await
    }

    /// The message of the person's that `at` stands before, whole.
    async fn message_at(&self, live: &Live, at: &str) -> Result<ChatItem, ApiError> {
        let chat = live.chat();
        let mut cursor = format!("o{}", u64::MAX);
        for _ in 0..MAX_PAGES {
            let asked = ChatItemsQuery {
                chat: chat.clone(),
                cursor,
                limit: None,
            };
            let page = self.page(asked).await?;
            // Of several that went into one turn the first began it.
            let found = page.items.into_iter().find(|item| {
                matches!(&item.body, ItemBody::User { reference: Some(found), .. } if found == at)
            });
            if let Some(found) = found {
                let whole = self.whole_item(&chat, &found.id).await;
                return Ok(whole.unwrap_or(found));
            }
            match page.earlier {
                Some(earlier) => cursor = earlier,
                None => break,
            }
        }
        Err(not_there())
    }
}
