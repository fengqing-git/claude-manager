use cm_model::SessionId;
use tokio::sync::mpsc;

use super::command::Command;

/// Something that keeps an account from stopping when idle: a session, or a hold such as a
/// forwarded port in use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Activity {
    Session(SessionId),
    Hold(u64),
}

/// Holds an activity until dropped, then tells the account's actor.
#[derive(Debug)]
pub(crate) struct ActivityGuard {
    activity: Activity,
    commands: mpsc::UnboundedSender<Command>,
    /// For Linux VMs, which stop on their own when idle: their runtime's hold.
    _runtime: Option<cm_instance::ActivityGuard>,
}

impl ActivityGuard {
    pub(super) fn new(activity: Activity, commands: mpsc::UnboundedSender<Command>) -> Self {
        Self {
            activity,
            commands,
            _runtime: None,
        }
    }

    pub(super) fn with_runtime(mut self, hold: Option<cm_instance::ActivityGuard>) -> Self {
        self._runtime = hold;
        self
    }
}

impl Drop for ActivityGuard {
    fn drop(&mut self) {
        // A finished actor has nothing left to track.
        let _ = self.commands.send(Command::ActivityEnded(self.activity));
    }
}
