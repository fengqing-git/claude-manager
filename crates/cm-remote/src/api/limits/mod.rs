//! What one phone may ask of its computer and how large the answers are, and the cuts that keep
//! to them. Rates are in [`RateClass`](super::RateClass).

use std::time::Duration;

mod chat;
mod crew;
mod cuts;
mod terminal;

pub use chat::*;
#[allow(unused_imports)]
pub use crew::*;
pub(crate) use cuts::fit_command_result;
pub use cuts::{image_chunk, item_text_page, page_limit, withdrawal_fits};
pub use terminal::*;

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
/// Streams one session asks for: the computer's, the accounts', the crew's, the list's, a
/// conversation's panel, the conversations', the crew's tasks' and the terminals'. The session's
/// own stream comes on top.
pub const MAX_SUBSCRIPTIONS: usize =
    5 + MAX_OPEN_CHATS + MAX_FOLLOWED_TASKS + MAX_SESSION_TERMINALS;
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
/// What a phone writes to 駕駛員 in one message, and to a task.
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
