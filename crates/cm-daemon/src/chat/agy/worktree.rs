//! The worktree a conversation begins in. `agy` makes none itself, so its keeper does, where
//! Claude Code would and under the same names, before the program starts
//! (`guest/codex/worktrees.py`). One that is taken up goes back to its own.

use cm_chat::agy::{AgyFact, AgyInput};
use cm_chat::conversation::SessionWorktree;
use cm_proto::chat::WorktreeChange;
use serde_json::Value;

use super::refusals::text;
use super::runner::AgyRunner;
use crate::chat::runner::config::{LaunchStart, WorktreeLaunch};
use crate::chat::worktree_paths::{is_surely_worktree, launched_worktree};

impl AgyRunner {
    /// The one the keeper is to open. Where it named one itself, that is asked for only while it
    /// is there for certain: else another is made, as first chosen.
    pub(super) async fn worktree_to_open(&mut self) -> Option<WorktreeLaunch> {
        if matches!(self.config.start, LaunchStart::Resume { .. }) || self.is_in_worktree {
            return None;
        }
        if let Some(path) = self.config.made_worktree.clone()
            && !is_surely_worktree(path).await
        {
            tracing::info!(host = %self.host.id, "the worktree a conversation with Antigravity started in is not found; it starts in another");
            self.config.forget_made_worktree();
        }
        self.config.launch.worktree.clone()
    }

    /// The keeper has it open. Where nobody had chosen a name for it, the conversation, started
    /// again before anything was said in it, opens the same one.
    pub(super) async fn worktree_opened(&mut self, opened: &Value) {
        let Some((path, name)) = text(opened, "path").zip(text(opened, "name")) else {
            return;
        };
        // Said again to every relay.
        if std::mem::replace(&mut self.is_in_worktree, true) {
            return;
        }
        let branch = text(opened, "branch").map(str::to_owned);
        let launch = self.config.launch.worktree.as_ref();
        if launch.is_some_and(|launch| launch.name.is_none()) {
            self.config.opens_again(SessionWorktree {
                path: path.to_owned(),
                name: name.to_owned(),
                branch: branch.clone(),
            });
        }
        let change = match text(opened, "change") {
            Some("created") => WorktreeChange::Created,
            _ => WorktreeChange::Opened,
        };
        let fact = AgyFact::StartedInWorktree {
            path: path.to_owned(),
            change,
            name: name.to_owned(),
            branch,
        };
        self.feed(AgyInput::Fact(fact)).await;
    }

    /// The name of the one the conversation works in; none where that is the tab's own folder.
    pub(super) fn worktree(&self) -> Option<String> {
        let folder = self.folder.as_deref()?;
        let cwd = self.conversation.cwd();
        let found = launched_worktree(cwd, folder, None).filter(|_| cwd != folder);
        found.map(|(_, name)| name)
    }
}
