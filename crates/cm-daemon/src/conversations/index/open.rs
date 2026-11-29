//! Which conversations Claude Code has open in an account's Linux, for the list: asked at most
//! every few seconds, waited for briefly, and otherwise the last answer. A slow answer still
//! arrives for the next list.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::runtime::Account;

/// How long a list waits for Linux to say.
const WAIT: Duration = Duration::from_millis(1500);

#[derive(Debug, Default)]
pub(super) struct OpenState {
    answer: Mutex<Answer>,
    /// Held while Linux is asked, so it is asked once at a time.
    asking: Arc<tokio::sync::Mutex<()>>,
}

#[derive(Debug, Default)]
struct Answer {
    sessions: HashSet<String>,
    asked_at: Option<Instant>,
}

impl OpenState {
    fn lock(&self) -> std::sync::MutexGuard<'_, Answer> {
        self.answer.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The sessions open in the account's Linux; none while it is stopped (`account` is then
    /// `None`). Linux is asked again once `every` has passed.
    pub(super) async fn sessions(
        self: &Arc<Self>,
        account: Option<Account>,
        every: Duration,
    ) -> HashSet<String> {
        let Some(account) = account else {
            *self.lock() = Answer::default();
            return HashSet::new();
        };
        let is_fresh = self.lock().asked_at.is_some_and(|at| at.elapsed() < every);
        if !is_fresh && let Ok(asking) = Arc::clone(&self.asking).try_lock_owned() {
            let state = Arc::clone(self);
            let ask = tokio::spawn(async move {
                let _asking = asking;
                let open = account.checked_open_conversations().await;
                let mut answer = state.lock();
                answer.asked_at = Some(Instant::now());
                // Without an answer the last one stands.
                if let Ok(open) = open {
                    answer.sessions = open
                        .into_iter()
                        .map(|open| open.session.to_ascii_lowercase())
                        .collect();
                }
            });
            let _ = tokio::time::timeout(WAIT, ask).await;
        }
        self.lock().sessions.clone()
    }
}
