//! Which runners run a conversation: those of whom it is with, however it starts.

use std::sync::Arc;

use async_trait::async_trait;
use cm_model::{Instance, Provider};
use cm_proto::ApiError;

use super::runners::{Runner, RunnerConfig, Starter};
use crate::chat_host::Host;

/// Starts each conversation with the runners of its provider.
pub(crate) struct ByProvider {
    claude: Arc<dyn Starter>,
    codex: Arc<dyn Starter>,
    antigravity: Arc<dyn Starter>,
}

impl ByProvider {
    pub(crate) fn new(
        claude: Arc<dyn Starter>,
        codex: Arc<dyn Starter>,
        antigravity: Arc<dyn Starter>,
    ) -> Self {
        Self {
            claude,
            codex,
            antigravity,
        }
    }
}

#[async_trait]
impl Starter for ByProvider {
    fn start(&self, host: Arc<Host>, config: RunnerConfig) -> Result<Arc<dyn Runner>, ApiError> {
        match config.launch.provider {
            Provider::Claude => self.claude.start(host, config),
            Provider::Codex => self.codex.start(host, config),
            Provider::Antigravity => self.antigravity.start(host, config),
        }
    }

    async fn until_none_runs(&self, account: &Instance, provider: Provider) {
        let starter = match provider {
            Provider::Claude => &self.claude,
            Provider::Codex => &self.codex,
            Provider::Antigravity => &self.antigravity,
        };
        starter.until_none_runs(account, provider).await;
    }
}
