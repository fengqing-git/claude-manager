//! What only the person can answer before a plugin's conversation begins (`docs/plugins.md`
//! 〈插件開的對話〉), never the daemon nor the plugin: whether to trust its folder, where its
//! account's Claude Code was never told to, and whether to work with an API key that nobody was
//! asked about yet. Until its plugin says `hello` the runner looks at the screen
//! (`start_prompt.rs`); once it asks, `claude` ends and the conversation with it, refused with
//! `folder_not_trusted` or `engine_signed_out`, which the plugin hears on its next call about it
//! (`plugin_chats::check_owner`). An ended conversation takes none of the plugin's room.

use cm_chat::conversation::{Fact, Input};
use cm_proto::ErrorCode;

use super::Runner;
use super::start_prompt::Shown;

impl Runner {
    /// Why a plugin's conversation ends at what its terminal shows, if it does.
    pub(super) fn ends_plugins(shown: &Shown) -> Option<ErrorCode> {
        match shown {
            Shown::Question(_) => Some(ErrorCode::FolderNotTrusted),
            Shown::Key(_) => Some(ErrorCode::EngineSignedOut),
            Shown::Unreadable | Shown::Nothing | Shown::Other => None,
        }
    }

    /// A plugin's `claude` asks what only the person answers: that ends it.
    pub(super) async fn end_unanswered(&mut self, why: ErrorCode) {
        tracing::warn!(host = %self.host.id, code = %why, "a plugin's Claude Code asks what only the person answers before it begins; its conversation ended unanswered");
        self.refused = Some(why);
        self.start_prompt.is_ended_at_key = why == ErrorCode::EngineSignedOut;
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
