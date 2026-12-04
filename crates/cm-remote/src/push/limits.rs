//! How long each text of a [`PushMessage`](crate::PushMessage) may be, in UTF-8 bytes, and what
//! the relay server takes. [`PushMessage::build`](crate::PushMessage::build) cleans every text
//! and cuts it to its limit on a character boundary, without a mark, noting that it did
//! ([`PushText::is_cut`](crate::PushText::is_cut)); the phone adds a mark of its own. The
//! fallback line alone is the computer's to finish, ellipsis included.

use super::notification::{MAX_COLLAPSE_ID_LEN, MAX_PUSH_TEXT_LEN};
use crate::pairing::COMPUTER_ID_TEXT_LEN;

/// The conversation's title. An older computer's title, read through the same field, may be up
/// to [`MAX_TITLE_LEN`](crate::MAX_TITLE_LEN).
pub const MAX_CONVERSATION_TITLE_LEN: usize = 128;
/// The line the computer writes in the phone's language, for a phone that cannot word the kind
/// itself. An older computer's, read through the same field, may be up to
/// [`MAX_BODY_LEN`](crate::MAX_BODY_LEN).
pub const MAX_FALLBACK_LEN: usize = 256;
/// A card's id, as the chat contract gives it: 1 to this many of `[A-Za-z0-9._-]`.
pub const MAX_CARD_ID_LEN: usize = 64;
/// The tool an approval is for, such as `Bash`.
pub const MAX_TOOL_LEN: usize = 64;
/// What an approval would run or act on.
pub const MAX_COMMAND_LEN: usize = 512;
/// Claude's own words on why.
pub const MAX_EXPLANATION_LEN: usize = 512;
/// The first of a card's questions.
pub const MAX_QUESTION_LEN: usize = 512;
pub const MAX_ERROR_LEN: usize = 512;
/// What a finished turn came to, in one line.
pub const MAX_LINE_LEN: usize = 512;
/// An id of 協作's, such as a task's: 1 to this many of `[A-Za-z0-9._-]`.
pub const MAX_CREW_ID_LEN: usize = 16;
/// A member card's name.
pub const MAX_MEMBER_LEN: usize = 128;
/// What follows the computer's id and a dot in a collapse id.
pub const MAX_COLLAPSE_TAG_LEN: usize = MAX_COLLAPSE_ID_LEN - COMPUTER_ID_TEXT_LEN - 1;
/// The relay server's limit on the `payload` of `POST /v1/push`, in characters.
pub const SERVER_PAYLOAD_LIMIT: usize = 3000;

const _: () = assert!(MAX_PUSH_TEXT_LEN <= SERVER_PAYLOAD_LIMIT);
