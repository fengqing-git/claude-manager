//! What the held conversations tell the rest of the daemon beside their own record: the usage
//! their Claude Code reported through the plugin, and that what runs in an account changed. The
//! phones' overview follows both (`remote/accounts/`); nobody listening costs nothing.

use cm_chat::wire::RateLimit;
use cm_model::InstanceId;
use tokio::sync::broadcast;

/// Room for bursts; a listener that falls behind reads everything again.
const CAPACITY: usize = 256;

#[derive(Debug, Clone)]
pub(crate) enum HostSignal {
    /// The rate limits a conversation's `usage` event carried.
    Usage {
        instance: InstanceId,
        limits: Vec<RateLimit>,
    },
    /// A conversation began or ended a turn, or began or stopped waiting on the person.
    Work,
}

#[derive(Debug, Clone)]
pub(crate) struct Signals(broadcast::Sender<HostSignal>);

impl Signals {
    pub(crate) fn new() -> Self {
        Self(broadcast::channel(CAPACITY).0)
    }

    pub(crate) fn send(&self, signal: HostSignal) {
        // Without listeners there is nobody to tell; that is fine.
        let _ = self.0.send(signal);
    }

    pub(crate) fn subscribe(&self) -> broadcast::Receiver<HostSignal> {
        self.0.subscribe()
    }
}
