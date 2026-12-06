//! What one phone may ask of its computer and how large the answers are, and the cuts that keep
//! to them. Rates are in [`RateClass`](super::RateClass).

use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use cm_chat_proto::limits::{cut_bytes, encoded_len};
use cm_chat_proto::{ChatCommandResult, ChatImage, ChatImageChunk, ImageType, ItemTextPage};

use super::error::ApiError;

/// Each request's and response's body, as JSON.
pub const MAX_BODY_BYTES: usize = 256 * 1024;
/// For `Serving::new` on the computer: one phone's requests in progress at once.
pub const MAX_CONCURRENT_REQUESTS: usize = 16;

/// Recent conversations per page of `chat.list`; the default too.
pub const LIST_PAGE: u32 = 50;
/// Items per page of `chat.items`; the default too.
pub const ITEMS_PAGE: u32 = 50;
/// Folders `folder.list` offers at most.
pub const MAX_FOLDERS: usize = 200;
/// Text of one page of `chat.itemText`, less when its JSON would not fit a body.
pub const ITEM_TEXT_PAGE_BYTES: usize = 64 * 1024;
/// Bytes of one piece of `chat.image`: its base64 fits a body with room to spare.
pub const IMAGE_CHUNK_BYTES: usize = 128 * 1024;

/// An image the phone uploads, as the chat contract allows it.
pub const MAX_IMAGE_BYTES: usize = cm_chat_proto::limits::MAX_IMAGE_BYTES;
/// Bytes of one part of an upload.
pub const IMAGE_PART_BYTES: usize = 128 * 1024;
/// Parts of one upload: an image of [`MAX_IMAGE_BYTES`] in whole parts.
pub const MAX_IMAGE_PARTS: usize = MAX_IMAGE_BYTES.div_ceil(IMAGE_PART_BYTES);
/// Uploads one session has on their way at once. One after the other is as fast over one
/// channel; the second lets the next begin while the last part of one is in flight.
pub const MAX_CONCURRENT_UPLOADS: usize = 2;
/// An upload that gets no part for this long is abandoned.
pub const UPLOAD_IDLE: Duration = Duration::from_secs(60);

/// Conversations one session follows at once.
pub const MAX_OPEN_CHATS: usize = 8;
/// Streams one session asks for: the computer's, the accounts', the crew's, the list's, the
/// conversations' and the crew's tasks'. The session's own stream comes on top.
pub const MAX_SUBSCRIPTIONS: usize = 4 + MAX_OPEN_CHATS + MAX_FOLLOWED_TASKS;
/// Tasks of agents one session follows at once (`crew.followTask`).
pub const MAX_FOLLOWED_TASKS: usize = 4;
/// Accounts `accounts.overview` lists at most; a computer with more lists the first.
pub const MAX_OVERVIEW_ACCOUNTS: usize = 100;
/// Characters of the domain a masked sign-in keeps.
pub const MAX_MASKED_DOMAIN_CHARS: usize = 64;
/// The overview's events of one account go out at most this often.
pub const ACCOUNT_EVENT_INTERVAL: Duration = Duration::from_secs(1);
/// One `chat.events` batch to a phone; a larger one goes out empty, with `next` only.
pub const MAX_BATCH_BYTES: usize = cm_chat_proto::limits::MAX_PHONE_BATCH_BYTES;
/// When this much waits in the channel, batches go out empty too: the phone catches up with
/// `chat.open` and `after` instead of the computer piling up more.
pub const MAX_LAG_BYTES: usize = 512 * 1024;

/// `crew.watch`'s events of one thing go out at most this often.
pub const CREW_EVENT_INTERVAL: Duration = Duration::from_secs(1);
/// Goals `crew.overview` lists of one project at most, the newest.
pub const MAX_OVERVIEW_GOALS: usize = 100;
/// A page of `crew.overview`, `crew.goals`, `crew.tasks` or `crew.transcript` holds about this
/// much, as JSON; one thing that is larger goes alone.
pub const CREW_PAGE_BYTES: usize = 128 * 1024;
/// Goals per page of `crew.goals`; the default too.
pub const CREW_GOALS_PAGE: u32 = 50;
/// Tasks per page of `crew.tasks`; the default too.
pub const CREW_TASKS_PAGE: u32 = 50;
/// Events per page of `crew.transcript`; the default too.
pub const CREW_TRANSCRIPT_PAGE: u32 = 200;
/// Lineups `crew.lineups` lists at most.
pub const MAX_CREW_LINEUPS: usize = 20;
/// Tasks one `crew.mergeTasks` merges.
pub const MAX_CREW_MERGES: usize = 50;
/// What a phone writes to 監工 in one message, and to a task.
pub const MAX_CREW_GOAL_TEXT_BYTES: usize = 64 * 1024;
pub const MAX_CREW_MESSAGE_BYTES: usize = 16 * 1024;
pub const MAX_CREW_HANDBOOK_BYTES: usize = 32 * 1024;
/// A name, a note or another short text a phone writes; the computer's own limits are in
/// characters and stricter.
pub const MAX_CREW_LINE_BYTES: usize = 2 * 1024;
pub const MAX_CREW_FOLDERS: usize = 16;
pub const MAX_CREW_CAPACITIES: usize = 16;
pub const MAX_CREW_LINEUP_CARDS: usize = 24;
/// Characters of a project's, a member's or a capacity's name, and of a member's note.
pub const MAX_CREW_NAME_CHARS: usize = 32;
pub const MAX_CREW_NOTE_CHARS: usize = 400;
/// Tasks a member runs at once.
pub const MAX_CREW_SEATS: u32 = 256;
/// As much of each text as a phone is shown at first; `crew.taskText` has the rest of the first
/// three.
pub const CREW_QUESTION_BYTES: usize = 4 * 1024;
pub const CREW_SPEC_BYTES: usize = 16 * 1024;
pub const CREW_REPORT_BYTES: usize = 32 * 1024;
/// A text of a transcript's event.
pub const CREW_EVENT_TEXT_BYTES: usize = 16 * 1024;
/// A name or an id of what a task works with: a model's, an effort's, a speed's.
pub const CREW_RUNS_BYTES: usize = 256;
/// A message that waits for a lead, a summary, a reason, a line of a task's history.
pub const CREW_LINE_BYTES: usize = 2 * 1024;

/// Top-level conversations each project gives with `list.get`'s pages, unless asked otherwise.
pub const LIST_FIRST_ROWS: u32 = 8;
/// As many as `list.get` gives of each project when asked: all of them.
pub const MAX_LIST_ROWS: u32 = MAX_LIST_CONVERSATIONS;
/// Conversations the computer lists of one account at most, the newest.
pub const MAX_LIST_CONVERSATIONS: u32 = 5000;
/// Top-level conversations per page of `list.rows`; the default too.
pub const LIST_ROWS_PAGE: u32 = 20;
pub const MAX_LIST_ROWS_PAGE: u32 = 500;
/// A page of `list.get` or `list.rows` holds about this much, as JSON; one row that is larger
/// goes alone.
pub const LIST_PAGE_BYTES: usize = 192 * 1024;
/// Running tasks a conversation shows; the rest are counted.
pub const MAX_LIST_TASKS: usize = 6;
/// Characters of a conversation's first message the list gives for searching.
pub const LIST_SAID_CHARS: usize = 120;
/// Characters of a title, as the computer keeps the person's own at most.
pub const MAX_CONVERSATION_TITLE_CHARS: usize = 200;
/// A title a phone sends, before it is trimmed and counted.
pub const MAX_RENAME_BYTES: usize = 1024;
/// A project's name or hint, a worktree's, a task's agent, tool or model, and a path to copy.
pub const LIST_NAME_BYTES: usize = 256;
/// `list.watch`'s changes go out at most this often, merged.
pub const LIST_EVENT_INTERVAL: Duration = Duration::from_secs(1);
/// One batch of `list.watch`; more than this goes out as `reload`.
pub const LIST_BATCH_BYTES: usize = 64 * 1024;

/// A notification language tag, as BCP 47 bounds it.
pub const MAX_LANGUAGE_LEN: usize = 35;

/// The side of an account's picture as `account.avatar` gives it, in pixels at most.
pub const AVATAR_SIDE: u32 = 192;
/// An account's picture before base64: its answer fits a body with room to spare.
pub const MAX_AVATAR_BYTES: usize = 96 * 1024;
/// A picture's version, as a phone may name it back.
pub const MAX_AVATAR_VERSION_LEN: usize = 64;

/// Whether a queued message comes back to a phone whole in a `withdrawn` answer, its previews
/// left out if need be. Check it before taking the message out of the queue for a phone's
/// `unqueue`, and refuse with `too_large` for `text` when it does not: the answer is the
/// message's only copy.
pub fn withdrawal_fits(text: &str, images: &[ChatImage]) -> bool {
    let bare = ChatCommandResult::Withdrawn {
        text: text.to_owned(),
        images: images
            .iter()
            .map(|image| ChatImage {
                thumbnail: None,
                ..image.clone()
            })
            .collect(),
    };
    fits_body(&bare)
}

/// A `chat.command` answer cut to a body: a `withdrawn` one loses its images' previews, from the
/// last, until it fits. Nothing else is cut.
pub(crate) fn fit_command_result(result: ChatCommandResult) -> ChatCommandResult {
    let ChatCommandResult::Withdrawn { text, mut images } = result else {
        return result;
    };
    let mut index = images.len();
    loop {
        let fitted = ChatCommandResult::Withdrawn {
            text: text.clone(),
            images: images.clone(),
        };
        if index == 0 || fits_body(&fitted) {
            return fitted;
        }
        index -= 1;
        images[index].thumbnail = None;
    }
}

fn fits_body<T: serde::Serialize>(value: &T) -> bool {
    encoded_len(value).is_ok_and(|len| len <= MAX_BODY_BYTES)
}

/// The page size to serve for a requested `limit`, which strict reading has kept within `max`.
pub fn page_limit(requested: Option<u32>, max: u32) -> u32 {
    requested.map_or(max, |limit| limit.min(max))
}

/// The page of `text` (an item's whole text) that starts at byte `offset`, cut on a character
/// boundary and small enough for a body.
pub fn item_text_page(text: &str, offset: u32) -> Result<ItemTextPage, ApiError> {
    let start = usize::try_from(offset).unwrap_or(usize::MAX);
    let Some(rest) = text.get(start..) else {
        return Err(ApiError::invalid("offset"));
    };
    let mut room = ITEM_TEXT_PAGE_BYTES;
    loop {
        let piece = cut_bytes(rest, room);
        let page = ItemTextPage {
            text: piece.to_owned(),
            next: next_offset(start, piece.len(), rest.len()),
        };
        // Escapes can make JSON up to six times the text.
        let fits = encoded_len(&page).is_ok_and(|len| len <= MAX_BODY_BYTES);
        if fits || room <= 4 {
            return Ok(page);
        }
        room /= 2;
    }
}

/// The piece of an image's original that starts at byte `offset`.
pub fn image_chunk(
    media_type: ImageType,
    original: &[u8],
    offset: u32,
) -> Result<ChatImageChunk, ApiError> {
    let start = usize::try_from(offset).unwrap_or(usize::MAX);
    let Some(rest) = original.get(start..) else {
        return Err(ApiError::invalid("offset"));
    };
    let piece = &rest[..rest.len().min(IMAGE_CHUNK_BYTES)];
    Ok(ChatImageChunk {
        media_type,
        data: STANDARD.encode(piece),
        next: next_offset(start, piece.len(), rest.len()),
    })
}

/// Where the page after one of `taken` bytes starts, unless it took the `rest`. Texts and images
/// are far below 4 GiB; past that the next request is refused.
fn next_offset(start: usize, taken: usize, rest: usize) -> Option<u32> {
    (taken < rest).then(|| u32::try_from(start + taken).unwrap_or(u32::MAX))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_an_items_text_on_character_boundaries() {
        let text = "你".repeat(ITEM_TEXT_PAGE_BYTES);
        let first = item_text_page(&text, 0).unwrap();
        assert!(first.text.len() <= ITEM_TEXT_PAGE_BYTES);
        let mut offset = first.next.unwrap();
        let mut whole = first.text;
        while let Ok(page) = item_text_page(&text, offset) {
            whole.push_str(&page.text);
            match page.next {
                Some(next) => offset = next,
                None => break,
            }
        }
        assert_eq!(whole, text);
        assert_eq!(item_text_page(&text, 1), Err(ApiError::invalid("offset")));
        let past = u32::try_from(text.len() + 1).unwrap();
        assert_eq!(
            item_text_page(&text, past),
            Err(ApiError::invalid("offset"))
        );
    }

    #[test]
    fn a_page_of_text_that_escapes_heavily_still_fits_a_body() {
        let text = "\u{1}".repeat(ITEM_TEXT_PAGE_BYTES * 2);
        let page = item_text_page(&text, 0).unwrap();
        assert!(encoded_len(&page).unwrap() <= MAX_BODY_BYTES);
        assert!(page.next.is_some());
    }

    #[test]
    fn serves_an_image_in_pieces_that_fit_a_body() {
        let original: Vec<u8> = (0..IMAGE_CHUNK_BYTES * 2 + 10).map(|i| i as u8).collect();
        let mut offset = 0;
        let mut joined = Vec::new();
        loop {
            let chunk = image_chunk(ImageType::Png, &original, offset).unwrap();
            assert!(encoded_len(&chunk).unwrap() <= MAX_BODY_BYTES);
            joined.extend(STANDARD.decode(&chunk.data).unwrap());
            match chunk.next {
                Some(next) => offset = next,
                None => break,
            }
        }
        assert_eq!(joined, original);
        assert!(image_chunk(ImageType::Png, &original, u32::MAX).is_err());
    }

    fn image(id: &str, thumbnail_bytes: usize) -> ChatImage {
        ChatImage {
            id: id.to_owned(),
            media_type: ImageType::Png,
            bytes: 1000,
            thumbnail: Some(STANDARD.encode(vec![7u8; thumbnail_bytes])),
        }
    }

    #[test]
    fn a_withdrawn_message_drops_previews_before_it_would_outgrow_a_body() {
        let previews = cm_chat_proto::limits::MAX_THUMBNAIL_BYTES;
        let images: Vec<ChatImage> = (0..5)
            .map(|n| image(&format!("img-{n}"), previews))
            .collect();
        let fitted = fit_command_result(ChatCommandResult::Withdrawn {
            text: "看這五張".to_owned(),
            images: images.clone(),
        });
        assert!(encoded_len(&fitted).unwrap() <= MAX_BODY_BYTES);
        let ChatCommandResult::Withdrawn { text, images: kept } = fitted else {
            panic!("expected the message back");
        };
        assert_eq!(text, "看這五張");
        assert_eq!(kept.len(), 5);
        assert!(kept[0].thumbnail.is_some() && kept[4].thumbnail.is_none());
        assert!(withdrawal_fits("看這五張", &images));
        assert_eq!(
            fit_command_result(ChatCommandResult::Done),
            ChatCommandResult::Done
        );
    }

    #[test]
    fn a_queued_message_longer_than_a_body_is_not_withdrawn_to_a_phone() {
        let long = "你".repeat(cm_chat_proto::limits::MAX_SEND_CHARS);
        assert!(!withdrawal_fits(&long, &[]));
        assert!(withdrawal_fits(&"a".repeat(200_000), &[]));
    }

    /// The chat contract's parts are for the desktop: one in base64 alone fills a phone's body,
    /// so a phone uploads through `image.part`, whose parts leave room for their JSON.
    #[test]
    fn a_phones_image_part_fits_a_body_where_the_chat_contracts_would_not() {
        let chat_part =
            cm_chat_proto::limits::base64_len(cm_chat_proto::limits::MAX_IMAGE_PART_BYTES);
        assert!(chat_part >= MAX_BODY_BYTES);
        let part = crate::api::ImagePart {
            upload: "u".repeat(64),
            offset: u32::MAX,
            data: STANDARD.encode(vec![0u8; IMAGE_PART_BYTES]),
            sha256: "f".repeat(64),
        };
        assert!(encoded_len(&part).unwrap() <= MAX_BODY_BYTES);
    }

    #[test]
    fn the_largest_account_picture_fits_a_body() {
        let answer = crate::api::AccountAvatar {
            version: Some("f".repeat(MAX_AVATAR_VERSION_LEN)),
            picture: Some(crate::api::AvatarPicture {
                media_type: ImageType::Jpeg,
                size: AVATAR_SIDE,
                data: STANDARD.encode(vec![0xffu8; MAX_AVATAR_BYTES]),
            }),
        };
        assert!(encoded_len(&answer).unwrap() <= MAX_BODY_BYTES * 3 / 4);
    }

    #[test]
    fn keeps_a_requested_page_within_its_limit() {
        assert_eq!(page_limit(None, LIST_PAGE), LIST_PAGE);
        assert_eq!(page_limit(Some(7), LIST_PAGE), 7);
        assert_eq!(page_limit(Some(500), LIST_PAGE), LIST_PAGE);
        assert_eq!(MAX_IMAGE_PARTS, 64);
    }
}
