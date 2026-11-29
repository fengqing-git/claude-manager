//! An account's `~/.claude/CLAUDE.md` inside Linux.

use cm_proto::{ApiError, ClaudeInstructions};

use super::{RealAccount, mapping};

impl RealAccount {
    pub(crate) async fn claude_instructions(&self) -> Result<ClaudeInstructions, ApiError> {
        self.runtime
            .claude_instructions()
            .await
            .map(view)
            .map_err(|error| mapping::instance_error(error, &self.command))
    }

    pub(crate) async fn save_claude_instructions(
        &self,
        content: String,
        revision: Option<String>,
    ) -> Result<ClaudeInstructions, ApiError> {
        self.runtime
            .save_claude_instructions(content, revision)
            .await
            .map(view)
            .map_err(|error| mapping::instance_error(error, &self.command))
    }
}

fn view(found: cm_instance::ClaudeInstructions) -> ClaudeInstructions {
    ClaudeInstructions {
        revision: found.revision(),
        path: found.path,
        content: found.content.unwrap_or_default(),
        max_bytes: u32::try_from(cm_instance::MAX_CLAUDE_INSTRUCTIONS_BYTES)
            .expect("the CLAUDE.md limit fits in 32 bits"),
    }
}
