//! The platform's sleep controls as the subsystem uses them: holding the computer awake, and
//! hearing that it is about to sleep or woke. Tests and the simulated runtime use [`Simulated`]
//! so that nothing on the real system changes.

use std::sync::{Arc, Mutex, PoisonError};

use cm_platform::power::{AwakeGuard, KeepAwake, PowerError, PowerEvent, PowerEvents};
use tokio::sync::mpsc;

use crate::errors::Chain;

/// Holds sleep back while it lives; dropping it lets the system go.
pub(crate) type SleepHold = Box<dyn Send>;

pub(crate) enum PowerSignal {
    WillSleep(SleepHold),
    Woke,
}

pub(crate) trait Power: Send {
    /// Holds or releases the computer awake; returns whether it is held now.
    fn keep_awake(&mut self, hold: bool) -> bool;
    /// Starts hearing sleep and wake, or stops with `false`.
    fn watch(&mut self, watch: bool) -> Option<mpsc::Receiver<PowerSignal>>;
}

/// The real thing: an idle-sleep assertion and the system's sleep notifications.
#[derive(Default)]
pub(crate) struct Platform {
    keep_awake: Option<KeepAwake>,
    guard: Option<AwakeGuard>,
    forwarder: Option<tokio::task::JoinHandle<()>>,
}

impl Power for Platform {
    fn keep_awake(&mut self, hold: bool) -> bool {
        if !hold {
            if self.guard.take().is_some() {
                tracing::info!("letting the computer sleep again");
            }
            return false;
        }
        if self.guard.is_some() {
            return true;
        }
        let keep_awake = self.keep_awake.get_or_insert_with(KeepAwake::new);
        match keep_awake.hold() {
            Ok(guard) => {
                tracing::info!("keeping the computer awake for phone remote control");
                self.guard = Some(guard);
                true
            }
            Err(error) => {
                tracing::warn!(error = %Chain(&error), "could not keep the computer awake");
                false
            }
        }
    }

    fn watch(&mut self, watch: bool) -> Option<mpsc::Receiver<PowerSignal>> {
        if let Some(forwarder) = self.forwarder.take() {
            forwarder.abort();
        }
        if !watch {
            return None;
        }
        let events = match PowerEvents::start() {
            Ok(events) => events,
            Err(error @ (PowerError::Watch(_) | PowerError::StayAwake(_))) => {
                tracing::warn!(error = %Chain(&error), "could not hear when the computer sleeps");
                return None;
            }
        };
        let (sender, receiver) = mpsc::channel(4);
        self.forwarder = Some(tokio::spawn(forward(events, sender)));
        Some(receiver)
    }
}

impl Drop for Platform {
    fn drop(&mut self) {
        if let Some(forwarder) = self.forwarder.take() {
            forwarder.abort();
        }
    }
}

async fn forward(mut events: PowerEvents, signals: mpsc::Sender<PowerSignal>) {
    while let Some(event) = events.recv().await {
        let signal = match event {
            PowerEvent::WillSleep(notice) => PowerSignal::WillSleep(Box::new(notice)),
            PowerEvent::Woke => PowerSignal::Woke,
        };
        if signals.send(signal).await.is_err() {
            return;
        }
    }
}

/// Records instead of acting; [`SimulatedPower`] sends the signals.
#[derive(Clone, Default)]
pub(crate) struct Simulated {
    shared: Arc<Mutex<SimulatedState>>,
}

#[derive(Default)]
struct SimulatedState {
    is_held: bool,
    holds: usize,
    signals: Option<mpsc::Sender<PowerSignal>>,
}

impl Simulated {
    fn state(&self) -> std::sync::MutexGuard<'_, SimulatedState> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Whether the computer is held awake now, and how many times it was.
    #[cfg(test)]
    pub(crate) fn held(&self) -> (bool, usize) {
        let state = self.state();
        (state.is_held, state.holds)
    }

    /// Sends `signal` as the platform would; `false` while nothing listens.
    #[cfg(test)]
    pub(crate) async fn signal(&self, signal: PowerSignal) -> bool {
        let sender = self.state().signals.clone();
        match sender {
            Some(sender) => sender.send(signal).await.is_ok(),
            None => false,
        }
    }
}

impl Power for Simulated {
    fn keep_awake(&mut self, hold: bool) -> bool {
        let mut state = self.state();
        if hold && !state.is_held {
            state.holds += 1;
        }
        state.is_held = hold;
        hold
    }

    fn watch(&mut self, watch: bool) -> Option<mpsc::Receiver<PowerSignal>> {
        let mut state = self.state();
        if !watch {
            state.signals = None;
            return None;
        }
        let (sender, receiver) = mpsc::channel(4);
        state.signals = Some(sender);
        Some(receiver)
    }
}
