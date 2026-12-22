//! A Claude Code transcript as the chat contract's items (`cm-chat-proto`), read on this
//! computer the way the guest's `history.py` reads it for the bridge, so a closed conversation
//! can be shown without starting anything in the account's Linux (`docs/daemon-chat/
//! protocol.md`, decision 5). It decides as `history.py` does which records show and how a
//! person's messages, replies, thinking, tool calls with their results, images, subagents and
//! background tasks read, and leaves out what a rewind left behind; where it differs, the
//! module that does it says why.
//!
//! Lines are streamed and bounded, and a [`History`] keeps an index of where each shown record
//! is, so older pages are read without reading the whole file again. A transcript that is only
//! in an account's Linux is read the same way from there, piece by piece (`far.rs`). It also
//! finds again the whole text of a reply or thinking that a live conversation let go of
//! ([`History::let_go_text`]).
//! Blocking throughout: async callers use `spawn_blocking`.

mod agent;
mod branch;
mod conversation;
mod cursor;
mod error;
mod far;
mod image;
mod index;
mod item;
mod let_go;
mod lines;
mod list;
mod page;
mod record;
mod storage;
mod strings;
mod tool;

pub use conversation::{History, Read, read};
pub use error::HistoryError;
pub use far::{Ask, FarError};
pub use index::Skipped;
pub use list::{LinuxOnly, ListPage, ListSource, list};
pub use storage::Storage;

/// A transcript longer than this is read from its newest part, as `history.py` does.
const MAX_WINDOW: u64 = 64 * 1024 * 1024;
/// How far back one on this computer is read once its older pages are asked for.
const MAX_REACH: u64 = 256 * 1024 * 1024;
/// A line this long or longer is no record the reader takes.
const MAX_RECORD: usize = 16 * 1024 * 1024;
/// Records an index keeps, and items a record shows.
const MAX_RECORDS: usize = 1_000_000;
const MAX_RECORD_ITEMS: usize = 1000;
/// Characters kept of a message or reply, and of thinking, before the contract's cuts.
const MAX_TEXT_CHARS: usize = 200 * 1024;
const MAX_THINKING_CHARS: usize = 64 * 1024;
/// Characters kept of a tool's output for `chat.itemText`; the item has its start and end.
const MAX_FULL_OUTPUT_CHARS: usize = 512 * 1024;
/// A tool's input as `history.py` trims it, before the contract's bounds.
const MAX_INPUT_CHARS: usize = 16 * 1024;
const MAX_INPUT_ITEMS: usize = 100;
const MAX_INPUT_DEPTH: usize = 6;
