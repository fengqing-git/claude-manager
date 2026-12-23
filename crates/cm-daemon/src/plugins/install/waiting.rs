//! Automatic updates that wait. Switching over ends the session a plugin hosts and every
//! conversation it opened, so an update nobody asked for waits for the session to end, and for
//! the conversations to finish what they are at: for them a day at most, as one may wait for
//! the person, or its plugin never let it rest.

use std::sync::Arc;

use cm_proto::PluginLogLevel;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::service::{Installer, guard};

/// What an automatic update waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Awaited {
    /// The end of the session the plugin hosts, however long the person wants it.
    Session,
    /// The conversations the plugin opened to finish what they are at.
    Conversation,
}

impl Awaited {
    /// The plugin's log line as its update begins to wait.
    fn words(self) -> &'static str {
        match self {
            Self::Session => "the update waits for the session it hosts to end",
            Self::Conversation => "the update waits for a conversation it opened to finish",
        }
    }
}

/// An automatic update held back.
#[derive(Debug, Clone, Copy)]
pub(super) struct Wait {
    awaited: Awaited,
    /// When it goes on whatever still runs; never for a session.
    ends_at: Option<Instant>,
    /// It is not tried again before.
    rests_until: Option<Instant>,
}

impl Wait {
    fn is_over(&self) -> bool {
        self.ends_at.is_some_and(|end| end <= Instant::now())
    }

    fn is_resting(&self) -> bool {
        self.rests_until.is_some_and(|end| end > Instant::now())
    }
}

impl Installer {
    /// What switching `id` to another release would cut short now.
    fn awaited(&self, id: &str) -> Option<Awaited> {
        if self.runner.hosts_session(id) {
            return Some(Awaited::Session);
        }
        self.runner
            .has_busy_conversation(id)
            .then_some(Awaited::Conversation)
    }

    /// Whether the automatic update of `id` waits, and is held until it need not.
    pub(super) fn waits(&self, id: &str) -> bool {
        while let Some(awaited) = self.awaited(id) {
            let (wait, is_new) = self.hold(id, awaited);
            if wait.is_over() {
                return false;
            }
            // Looked at again once it is held: a session that ended in between told nobody of it.
            if self.awaited(id) == Some(awaited) {
                if is_new {
                    self.note(id, PluginLogLevel::Info, awaited.words());
                    self.held_anew.notify_one();
                }
                return true;
            }
            if is_new {
                self.let_go(id);
            }
        }
        false
    }

    /// Holds the update of `id` for `awaited`, and whether it was not held for it before.
    fn hold(&self, id: &str, awaited: Awaited) -> (Wait, bool) {
        let mut held = guard(&self.held);
        if let Some(wait) = held.get(id).filter(|wait| wait.awaited == awaited) {
            return (*wait, false);
        }
        let ends_at = match awaited {
            Awaited::Session => None,
            Awaited::Conversation => Some(Instant::now() + self.timing.longest_wait),
        };
        let wait = Wait {
            awaited,
            ends_at,
            rests_until: None,
        };
        held.insert(id.to_owned(), wait);
        (wait, true)
    }

    /// The update of `id` is not held any more.
    pub(super) fn let_go(&self, id: &str) {
        guard(&self.held).remove(id);
    }

    /// Leaves the update of `id` alone for a while once a conversation began as it downloaded:
    /// a plugin that keeps starting them would have it downloaded over and over.
    pub(super) fn rest(&self, id: &str) {
        let mut held = guard(&self.held);
        if let Some(wait) = held.get_mut(id)
            && wait.awaited == Awaited::Conversation
        {
            wait.rests_until = Some(Instant::now() + self.timing.wait_rest);
        }
    }

    /// The updates held now: none while nobody is signed in, for signing out ends what they
    /// wait for, and signing in checks again.
    fn held_now(&self) -> Vec<(String, Wait)> {
        let mut held = guard(&self.held);
        if !self.may_run() {
            held.clear();
        }
        held.iter().map(|(id, wait)| (id.clone(), *wait)).collect()
    }

    /// Installs the updates that waited once they need not, while auto-update stays on, until
    /// the daemon stops (`stopping`).
    pub(crate) async fn follow_waiting(self: Arc<Self>, stopping: CancellationToken) {
        let mut sessions = self.runner.session_changes();
        loop {
            // A session tells when it ends; conversations are looked at every so often.
            let is_looking = guard(&self.held)
                .values()
                .any(|wait| wait.awaited == Awaited::Conversation);
            tokio::select! {
                () = stopping.cancelled() => return,
                changed = sessions.changed() => {
                    if changed.is_err() {
                        return;
                    }
                }
                () = self.held_anew.notified() => {}
                () = tokio::time::sleep(self.timing.wait_look), if is_looking => {}
            }
            for (id, wait) in self.held_now() {
                // Stopping and signing out end what they wait for too: they go on with the next
                // start or sign-in.
                if stopping.is_cancelled() || !self.may_run() {
                    break;
                }
                self.go_on(&id, wait).await;
            }
        }
    }

    /// Installs the update of `id`, held as `wait` says, once it need not wait any more.
    async fn go_on(&self, id: &str, wait: Wait) {
        let still_waits = wait.is_resting() || self.awaited(id) == Some(wait.awaited);
        if still_waits && !wait.is_over() {
            return;
        }
        let is_due = self.read(|state| {
            state.auto_update
                && state
                    .record(id)
                    .is_some_and(|record| record.update.is_some())
        });
        if !is_due {
            self.let_go(id);
            return;
        }
        if wait.is_over() {
            self.note(
                id,
                PluginLogLevel::Info,
                "the update no longer waits for a conversation it opened",
            );
        }
        self.update_on_its_own(id).await;
    }
}

#[cfg(test)]
#[path = "waiting_tests.rs"]
mod tests;
