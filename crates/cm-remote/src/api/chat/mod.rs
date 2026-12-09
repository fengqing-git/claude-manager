//! A conversation on a phone as the computer's second phone version gives it
//! (`docs/daemon-chat/remote.md`, 第二期契約): a tool call whole, what the computer's app shows
//! beside the conversation (`chat.panel` and its stream), the settings beside the model,
//! background tasks, files to mention, going on from a copy, ending one the computer runs for
//! phones, and worktrees. Every type here is this contract's own, made field by field by the
//! computer: none names a place of the computer, a worktree is an id and a name.
//!
//! A phone calls these only when [`ComputerInfo::methods`](super::ComputerInfo::methods) lists
//! them, and sends what needs a chat capability (`fullItems`, `worktreeStart`, …) only when the
//! computer gave it in `computer.get`.

mod act;
mod detail;
mod panel;
mod panel_parts;
mod validate;
mod worktree;

pub(crate) use validate::{check_chat, check_new_worktree, parse_about_chat};

pub use act::*;
pub use detail::*;
pub use panel::*;
pub use panel_parts::*;
pub use worktree::*;
