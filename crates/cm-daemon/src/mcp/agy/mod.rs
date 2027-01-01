//! The MCP servers of conversations with Antigravity (`docs/agy.md`): the list Claude Code gets,
//! in the app's own plugin of the account's agy (`cm_instance::AgyTools`), as only there a call
//! may take longer than three minutes.
//!
//! That one list is for every conversation of the account and for `agy` in a terminal. So:
//!
//! - Whose a connection is, the program that opens it says (`agy-mcp`): each conversation of the
//!   app's has an `agy` of its own, which was started with the conversation's mark
//!   ([`Conversations::begins`]). A terminal's has none.
//! - The crew's servers and the one for sub-sessions are in the list for everybody, and refuse
//!   whoever they are not for: agy shows the model nothing of a server that refuses. One without
//!   tools would not do. agy keeps what it knows of a server's tools for the whole account, so a
//!   conversation that is told of none takes them from the others. For the same reason they are
//!   described alike in every conversation that has them.
//! - Beside its arguments each call says which conversation it is of. One that says nothing, or
//!   another one, is refused: nobody guesses.
//!
//! What only a project's folder brings is no part of this: it goes to the conversation itself
//! ([`opening`]).
//!
//! [`Conversations::begins`]: super::codex::Conversations::begins

pub(crate) mod account;
pub(crate) mod opening;
mod spelling;
#[cfg(all(test, unix))]
mod tests;
