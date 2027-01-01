//! What a conversation with Antigravity is told besides the account's own settings. The app's
//! tools, its hook and what holds for every conversation are in a plugin of the account's
//! (`crate::mcp::agy`).

use crate::chat::runner::config::RunnerConfig;

/// What it is told as it is made.
pub(super) fn instructions(config: &RunnerConfig) -> Option<String> {
    let owned = config.owned.as_ref();
    let instructions = owned.map(|owned| owned.instructions.clone());
    instructions.filter(|words| !words.is_empty())
}
