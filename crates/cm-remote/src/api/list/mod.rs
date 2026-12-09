//! An account's conversations as the list on the left of the computer's account page shows them
//! (`docs/daemon-chat/remote.md` 〈對話列表〉): its projects in the computer's order, the pinned
//! conversations, each conversation with the title the computer chose and what hangs under it
//! (sub-sessions, and the subagents and background tasks it runs), and what a phone may change
//! there. Every type here is this contract's own, made by the computer field by field: a project
//! is an id, a name and words to tell two of the same name apart, never a path; `list.path`
//! gives the one path a person may copy, with the home folder as `~`.
//!
//! # Reading and following
//!
//! `list.watch` first, then `list.get` page by page; `list.rows` has more of a project. Every row
//! and project carries `rev`, the list's revision when it last changed, and every event batch the
//! revision it brings the list to: keep whatever has the higher `rev`, so pages and events may
//! arrive in any order. A removal's revision stands against a row that comes back older.
//! `reload` means: read `list.get` again and keep only what it gives.

mod act;
mod read;
pub mod rules;
mod validate;
mod watch;

pub(crate) use validate::check_project;

pub use act::*;
pub use read::*;
pub use watch::*;
