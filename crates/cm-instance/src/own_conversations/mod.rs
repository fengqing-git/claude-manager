//! Brings the conversations an account kept to itself into the library once they belong there
//! (`docs/conversation-sync.md`).
//!
//! While a project's shared folder is away, its disk being plugged in after Linux has started,
//! say, what is said there goes to the account's own project folder. Once the shared folder is
//! back, the view shows the library's folder of that name instead, and the conversations in the
//! account's own are out of sight. They are copied over by the rules of the move from Linux's own
//! disk (`cm-conversations-migrate`): nothing is overwritten or shortened, an unfinished copy is
//! completed, a record cut in two is joined line by line, and of two versions of a conversation
//! the library keeps its own. The account's folder then goes to a backup, with all it held, where
//! nothing uses it. Safe to stop and run again at any point.

mod bring;
mod folder;
mod merge;
mod record;
mod run;
mod survey;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use crate::conversation_status::ConversationLayout;

pub(crate) use run::{after_switch, before_switch, watch};

const RECORD: &str = ".jsonl";

/// Where one account's conversations are on this computer.
#[derive(Debug, Clone)]
struct Places {
    layout: ConversationLayout,
    /// Where the account's own project folders go once the library has what they held.
    merged: PathBuf,
    origin_log: PathBuf,
    account: String,
}

/// How long it may take, and whether anybody still waits for it.
#[derive(Debug, Clone)]
struct Clock {
    until: Instant,
    is_stopped: Arc<AtomicBool>,
}

impl Clock {
    fn is_over(&self) -> bool {
        self.is_stopped.load(Ordering::Relaxed) || Instant::now() >= self.until
    }
}

/// The conversation an entry of a project folder is of, as its record and its folder are named.
fn conversation_of(name: &str) -> &str {
    name.strip_suffix(RECORD).unwrap_or(name)
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod script_tests;
#[cfg(test)]
mod tests;
