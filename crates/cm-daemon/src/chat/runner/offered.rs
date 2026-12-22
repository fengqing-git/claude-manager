//! The models and efforts the conversation offers: those of the sign-in its `claude` works with
//! (`crate::claude_models`), given as it begins, again when it turns out to work with another
//! one, and whenever Claude Code says something else.

use cm_chat::conversation::Input;
use cm_proto::chat::ModelChoice;
use tokio::sync::watch;

use super::config::LaunchChoice;
use super::{RoleOpener, Runner};
use crate::chat_host::Host;

pub(crate) struct Offered {
    /// What the conversation was last given.
    pub(super) models: Vec<ModelChoice>,
    changes: Option<watch::Receiver<u64>>,
}

impl Offered {
    pub(super) fn new(opener: &dyn RoleOpener, host: &Host, launch: &LaunchChoice) -> Self {
        // Before the list is read, so that no change is missed.
        let changes = opener.model_changes();
        Self {
            models: opener.models(host, launch.engine.or(launch.last_engine)),
            changes,
        }
    }

    pub(super) async fn changed(&mut self) {
        if let Some(changes) = &mut self.changes
            && changes.changed().await.is_ok()
        {
            return;
        }
        std::future::pending().await
    }
}

impl Runner {
    /// Gives the conversation what its `claude` offers now, when that is something else.
    pub(super) fn offer_models(&mut self) {
        let launch = &self.config.launch;
        let engine = self.engine.used.or(launch.engine).or(launch.last_engine);
        let models = self.opener.models(&self.host, engine);
        if models != self.offered.models {
            self.offered.models.clone_from(&models);
            self.pending.push_back(Input::Models(models));
        }
    }
}
