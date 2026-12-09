//! What the computer's second phone version added to a conversation: how much its new pages,
//! panels and lists hold.

use std::time::Duration;

/// Output of one page of `chat.toolDetail`, less when its JSON would not fit a body.
pub const TOOL_DETAIL_PAGE_BYTES: usize = 64 * 1024;
/// Output of one page of `chat.taskOutput`, likewise.
pub const TASK_OUTPUT_PAGE_BYTES: usize = 64 * 1024;
/// One event of `chat.watchPanel`, as JSON: what is larger goes out as `reload`.
pub const PANEL_EVENT_BYTES: usize = cm_chat_proto::limits::MAX_PHONE_BATCH_BYTES;
/// `chat.watchPanel`'s changes go out at most this often, merged.
pub const PANEL_EVENT_INTERVAL: Duration = Duration::from_secs(1);
/// The start of a task's result the panel holds; `chat.taskOutput` has the rest.
pub const PANEL_TASK_RESULT_BYTES: usize = 4 * 1024;
/// Tasks the panel holds, the newest; finished ones go first when it would not fit a body.
pub const MAX_PANEL_TASKS: usize = cm_chat_proto::limits::RUNNING_TASKS;
/// What a phone streams of an item of thinking as it comes; the whole of a longer one comes
/// with its `itemChanged`, and the rest of all of it through `chat.itemText`.
pub const MAX_STREAMED_THINKING_BYTES: usize = cm_chat_proto::limits::MAX_THINKING_ITEM_BYTES;

/// Files `chat.files` gives at most.
pub const MAX_CHAT_FILES: usize = 12;
/// What follows an `@` in `chat.files`.
pub const MAX_FILES_QUERY_CHARS: usize = 200;
/// An id the computer gave an item, a task or a card, as a phone names it back.
pub const MAX_ID_CHARS: usize = 256;
/// An output style's name, and an MCP server's, as `chat.setting` takes them.
pub const MAX_STYLE_NAME_CHARS: usize = 100;
pub const MAX_MCP_SERVER_CHARS: usize = 200;

/// Worktrees `worktree.list` gives of one project at most, the newest.
pub const MAX_WORKTREES: usize = 50;
/// A worktree's name, as Claude Code takes one.
pub const MAX_WORKTREE_NAME_CHARS: usize = 64;
