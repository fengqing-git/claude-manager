use cm_proto::Event;
use tokio::sync::broadcast;

/// Room for bursts; a subscriber that falls further behind gets a fresh snapshot instead.
const CAPACITY: usize = 1024;

/// Fans events out to every subscribed connection.
#[derive(Debug, Clone)]
pub(crate) struct EventBus {
    sender: broadcast::Sender<Event>,
}

impl EventBus {
    pub(crate) fn new() -> Self {
        let (sender, _) = broadcast::channel(CAPACITY);
        Self { sender }
    }

    pub(crate) fn publish(&self, event: Event) {
        // Without subscribers there is nobody to tell; that is fine.
        let _ = self.sender.send(event);
    }

    pub(crate) fn subscribe(&self) -> broadcast::Receiver<Event> {
        self.sender.subscribe()
    }
}
