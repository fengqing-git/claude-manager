//! A member's conversation with the host it runs in, which goes whatever becomes of the run: told
//! to end, let go of midway, or never heard of again because it ended while it started.

use std::sync::Arc;
use std::time::Duration;

use cm_proto::ApiError;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

use crate::chat::{ChatService, Live, OwnedStart};

/// How long a start that is called off may take before its end is left to itself.
const CALL_OFF_WAIT: Duration = Duration::from_secs(5);

pub(super) type Starting = oneshot::Receiver<Result<(Hosted, Arc<Live>), ApiError>>;

pub(super) struct Hosted {
    chat: Arc<ChatService>,
    /// `None` once it ends.
    live: Option<Arc<Live>>,
}

impl Hosted {
    /// Starts the conversation in a task of its own; one nobody waits for any more ends again.
    pub(super) fn start(chat: Arc<ChatService>, start: OwnedStart) -> Starting {
        let (gives, given) = oneshot::channel();
        tokio::spawn(async move {
            let started = chat.start_owned(start).await.map(|live| {
                let hosted = Self {
                    chat,
                    live: Some(Arc::clone(&live)),
                };
                (hosted, live)
            });
            let _ = gives.send(started);
        });
        given
    }

    /// Ends what `starting` starts.
    pub(super) async fn call_off(starting: Starting) {
        if let Ok(Ok(Ok((hosted, _)))) = tokio::time::timeout(CALL_OFF_WAIT, starting).await {
            hosted.end().await;
        }
    }

    /// Ends its program and removes its host; its record stays. Goes on to the end should nobody
    /// wait for it.
    pub(super) async fn end(mut self) {
        if let Some(ending) = self.ending() {
            let _ = ending.await;
        }
    }

    fn ending(&mut self) -> Option<JoinHandle<()>> {
        let live = self.live.take()?;
        let runtime = tokio::runtime::Handle::try_current().ok()?;
        let chat = Arc::clone(&self.chat);
        Some(runtime.spawn(async move { chat.end_and_remove(&live).await }))
    }
}

impl Drop for Hosted {
    fn drop(&mut self) {
        if self.ending().is_some() {
            tracing::debug!("a member's conversation was let go of; it ends by itself");
        }
    }
}
