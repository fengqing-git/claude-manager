//! A plugin's conversation in a folder its account's Claude Code was never told to trust
//! (`docs/plugins.md`〈插件開的對話〉): Claude Code first asks whether to trust the folder, which
//! is the person's to answer, never the daemon's nor the plugin's. Until its plugin says `hello`
//! the runner looks at the screen; once the question shows, `claude` ends and the conversation with
//! it, refused with `folder_not_trusted`, which the plugin hears on its next call about it
//! (`plugin_chats::check_owner`). An ended conversation takes none of the plugin's room.

use std::time::Duration;

use cm_chat::conversation::{Fact, Input};
use cm_chat_screen::trust_prompt;
use tokio::time::Instant;

use super::Runner;

/// How often the screen is looked at while a plugin's `claude` gets going.
const LOOK_EVERY: Duration = Duration::from_millis(150);

impl Runner {
    /// A plugin's `claude` started in a new terminal: its screen is looked at until `hello`.
    pub(super) fn plugin_terminal_opened(&mut self) {
        if self.config.launch.plugin.is_some() {
            self.plugin_look_at = Some(Instant::now() + LOOK_EVERY);
        }
    }

    /// When a plugin's `claude` that has not got going is looked at next: never once it said
    /// `hello`, its terminal ended or the conversation did.
    pub(super) fn plugin_start_due(&self) -> Option<Instant> {
        let is_running = self.terminal.as_ref().is_some_and(|link| !link.is_over);
        self.plugin_look_at
            .filter(|_| !self.is_hello && is_running && !self.conversation.is_ended())
    }

    /// Looks at a plugin's screen while its `claude` gets going: the trust question ends it.
    pub(super) async fn look_at_plugin_start(&mut self) {
        let is_asked = self
            .screen
            .read_tail(trust_prompt::TAIL_ROWS, trust_prompt::is_fresh_enough)
            .and_then(|tail| trust_prompt::trust_prompt(&tail))
            .is_some();
        if !is_asked {
            self.plugin_look_at = Some(Instant::now() + LOOK_EVERY);
            return;
        }
        self.plugin_look_at = None;
        tracing::warn!(host = %self.host.id, "a plugin's conversation is in a folder Claude Code does not trust yet; it ended unanswered");
        self.refused = Some(cm_proto::ErrorCode::FolderNotTrusted);
        // The runner ends it itself: nothing starts it again, and no later word replaces why.
        if let Some(link) = &mut self.terminal {
            link.is_over = true;
            link.stop();
        }
        self.pending
            .push_back(Input::Fact(Fact::ProgramExited { is_failure: true }));
        self.drain().await;
        self.after_input();
    }
}
