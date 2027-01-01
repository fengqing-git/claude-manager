//! One conversation with Google's Antigravity through its own `agy acp`, as the daemon runs it: the
//! same deterministic state machine without I/O as [`crate::conversation`] and [`crate::codex`],
//! fed the program's lines and answering with the events and items theirs have, so that no viewer
//! needs to know which of them it shows. One program holds one conversation.

mod allowed;
mod approval;
mod attempts;
mod call;
mod caller;
mod controls;
mod conversation;
mod diff;
mod effects;
mod failure;
mod input;
mod kept;
mod ours;
pub mod past;
mod plan;
mod questions;
mod rows;
mod sessions;
mod slash;
mod steps;
mod subagents;
mod wire;

use cm_chat_proto::Provider;

pub use caller::AgyCaller;
pub use conversation::AgyConversation;
pub use effects::{AgyEffects, AgyNews, AgyRefusal, AgyRequest};
pub use failure::{AgySuspension, suspension_in};
pub use input::{AgyConfig, AgyFact, AgyInput, AgyStart, AgyWaiting};
pub use kept::{AgyCut, AgyNotice, AgySaid, AgyTurnKept};
pub use sessions::with_outcome;
pub use slash::as_sent;

/// Whose conversations these are, for the snapshots.
const PROVIDER: Provider = Provider::Antigravity;

/// What the names of this app's own servers begin with at `agy`, so that none of the person's is
/// taken for one. Viewers read them without it.
pub const OWN_SERVERS: &str = "claude-manager_";

/// The `reference` of a conversation's first message: nothing stands before it, so whoever goes
/// back to there begins anew.
pub const BEGINNING: &str = "beginning";
