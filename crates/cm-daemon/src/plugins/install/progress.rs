//! `plugin.progress`: at most one event a quarter second for each plugin. Bytes received in
//! between are left out; a new phase waits its turn instead, so none is missed.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use cm_proto::{Event, PluginPhase, PluginProgress};
use tokio::time::Instant;

use super::service::guard;
use crate::events::EventBus;

#[derive(Debug)]
pub(crate) struct Progress {
    every: Duration,
    /// When each plugin's last event went out.
    sent: Mutex<HashMap<String, Instant>>,
}

impl Progress {
    pub(crate) fn new(every: Duration) -> Self {
        Self {
            every,
            sent: Mutex::new(HashMap::new()),
        }
    }

    /// Reports a new phase of `slug`, once its turn comes.
    pub(crate) async fn phase(
        &self,
        events: &EventBus,
        slug: &str,
        phase: PluginPhase,
        total: u64,
    ) {
        let wait = guard(&self.sent)
            .get(slug)
            .map(|sent| self.every.saturating_sub(sent.elapsed()))
            .unwrap_or_default();
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
        let received = if phase == PluginPhase::Downloading {
            0
        } else {
            total
        };
        self.send(events, slug, phase, received, total);
    }

    /// Reports bytes received, unless the last event of `slug` is too recent.
    pub(crate) fn bytes(&self, events: &EventBus, slug: &str, received: u64, total: u64) {
        let is_due = guard(&self.sent)
            .get(slug)
            .is_none_or(|sent| sent.elapsed() >= self.every);
        if is_due {
            self.send(events, slug, PluginPhase::Downloading, received, total);
        }
    }

    pub(crate) fn forget(&self, slug: &str) {
        guard(&self.sent).remove(slug);
    }

    fn send(&self, events: &EventBus, slug: &str, phase: PluginPhase, received: u64, total: u64) {
        guard(&self.sent).insert(slug.to_owned(), Instant::now());
        events.publish(Event::PluginProgress(PluginProgress {
            slug: slug.to_owned(),
            phase,
            received_bytes: received,
            total_bytes: total,
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn progress_of(event: Event) -> PluginProgress {
        match event {
            Event::PluginProgress(progress) => progress,
            other => panic!("not progress: {other:?}"),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn sends_at_most_four_a_second_and_every_phase() {
        let events = EventBus::new();
        let mut heard = events.subscribe();
        let progress = Progress::new(Duration::from_millis(250));
        progress
            .phase(&events, "weather", PluginPhase::Downloading, 100)
            .await;
        for received in 1..=50 {
            progress.bytes(&events, "weather", received, 100);
        }
        tokio::time::advance(Duration::from_millis(250)).await;
        progress.bytes(&events, "weather", 60, 100);
        progress.bytes(&events, "other", 1, 2);
        let started = Instant::now();
        progress
            .phase(&events, "weather", PluginPhase::Verifying, 100)
            .await;
        assert!(
            started.elapsed() >= Duration::from_millis(250),
            "the phase waited its turn"
        );
        let mut got = Vec::new();
        while let Ok(event) = heard.try_recv() {
            let event = progress_of(event);
            got.push((event.slug, event.phase, event.received_bytes));
        }
        assert_eq!(
            got,
            [
                ("weather".to_owned(), PluginPhase::Downloading, 0),
                ("weather".to_owned(), PluginPhase::Downloading, 60),
                ("other".to_owned(), PluginPhase::Downloading, 1),
                ("weather".to_owned(), PluginPhase::Verifying, 100),
            ]
        );
    }
}
