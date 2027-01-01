//! The account's agy inside Linux: Google's own Antigravity CLI, installed beside Claude Code
//! and Codex and apart from them. This is not the Antigravity on the person's computer that
//! crews can work with (`HostAgentKind::Antigravity`).
//!
//! - An account without agy runs nothing of this.
//! - One with it gets Google's package from Google's address in the background (`keep`,
//!   `install`); a failure is only told of. The app never passes the program on.
//! - Nothing of it runs all the time: each conversation starts a program of its own, so a new
//!   release is used by whoever starts next, and an earlier one goes once nobody runs it.
//! - Everybody starts it through our launcher ([`LAUNCHER`], `files`), which hands it the
//!   person's API key (`key`) and refuses `acp` while its settings cannot be read (`settings`):
//!   agy itself would say nothing and go on without them.
//!
//! - Our tools, our hook and what we tell agy are a plugin of our own (`plugin`), so that nothing of
//!   the person's in `~/.gemini` is touched for them.
//!
//! The scripts both have in common are Codex's (`crate::codex`), word for word.

use std::fmt;

mod conversations;
#[cfg(all(test, unix))]
mod conversations_tests;
mod files;
#[cfg(all(test, unix))]
mod files_tests;
mod install;
#[cfg(all(test, unix))]
mod install_tests;
mod keep;
mod key;
mod masks;
mod plugin;
#[cfg(all(test, unix))]
mod plugin_tests;
mod project;
mod ready;
mod release;
mod remove;
#[cfg(all(test, unix))]
mod remove_tests;
mod runtime;
mod settings;
mod sign_in;
#[cfg(all(test, unix))]
mod sign_in_tests;
mod state;
#[cfg(all(test, unix))]
mod test_linux;

pub use self::conversations::{
    AgyCleaned, AgyForkUntil, AgyForked, AgyFound, AgyListed, AgyListing, AgyOpen, AgyPastKnown,
    AgyPastRead, AgyStep, AgyTold,
};
pub use self::files::MCP as AGY_MCP;
pub(crate) use self::keep::spawn;
pub use self::masks::without_keys;
pub(crate) use self::plugin::builds_moved;
pub use self::plugin::{AgyPlugin, AgyTools, PLUGIN_NAME as AGY_PLUGIN_NAME, server_name};
pub use self::project::AgyProject;
pub use self::ready::AgyOutput;
pub(crate) use self::release::VERSION;
pub use self::remove::AgyRemoved;
pub use self::sign_in::AgyKept;
pub(crate) use self::state::Agy;

/// What the app starts for a conversation, a sign-in or a question, with agy's own arguments
/// after it, as the account's user. Always ours; `agy` in a terminal can be somebody else's.
///
/// It becomes Google's program (`exec`), so whoever ends it ends that. When it does not get that
/// far, the last line on standard error is the reason, and it ends with 78 while `settings.json`
/// cannot be read ([`AgyError::Settings`] has the same words) or with 127 while no release is
/// installed.
pub const LAUNCHER: &str = "/usr/local/libexec/cm/agy";

/// How far the installation of the account's agy is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgyInstall {
    /// Not looked at yet, or not its turn yet; also while Linux does not run.
    Waiting,
    Installing {
        /// Of the download, once its size counts for something.
        percent: Option<u8>,
    },
    /// This release is in place: the one this app goes with, or an earlier one that does as well
    /// and that the new one will follow by itself.
    Ready { version: String },
    /// Given up for now; it is tried again once the proxy recovers, when Linux starts again and
    /// whenever somebody asks.
    Failed { detail: String },
}

/// Why the account's agy cannot be used.
#[derive(Clone, PartialEq, Eq, thiserror::Error)]
pub enum AgyError {
    /// The account has none yet, or installing it failed.
    #[error("agy is not installed yet: {0}")]
    NotInstalled(String),

    /// This file of the person's is not what agy can read. It is never changed for them.
    #[error("agy cannot read {path}: {problem}")]
    Settings { path: String, problem: String },

    /// It is in Linux still, in part at least; removing it again goes on from there. `is_linked`:
    /// its conversations were to go too, but their folder leads somewhere else, so nothing was
    /// touched.
    #[error("agy was not removed: {reason}")]
    NotRemoved { is_linked: bool, reason: String },

    /// Linux answered, and agy did not do what it was asked: a conversation's file is damaged, or
    /// may not be read. Asking again may help, and waiting for Linux does not.
    #[error("agy did not tell of its conversations: {0}")]
    Conversations(String),
}

impl fmt::Debug for AgyError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, formatter)
    }
}

/// Whether the app works with a release that an account has.
fn works_with(version: &str) -> bool {
    // Tests have an earlier one whatever this version of the app goes with.
    #[cfg(feature = "test-util")]
    if version == crate::testing::EARLIER_AGY_VERSION {
        return true;
    }
    version == VERSION || release::EARLIER.contains(&version)
}

/// A script for Linux: the line it is known by, what it is told, and its text.
fn script(name: &str, variables: &[(&str, &str)], body: &str) -> String {
    format!("# cm-agy: {name}\n{}{body}", assignments(variables))
}

/// `variables` as assignments, each on lines of its own, quoted for the shell.
fn assignments(variables: &[(&str, &str)]) -> String {
    variables
        .iter()
        .map(|(name, value)| format!("{name}={}\n", cm_guest::quote(value)))
        .collect()
}
