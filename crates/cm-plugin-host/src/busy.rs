//! How long the plugin has kept the processor without letting go: the time it ran
//! since it last waited for something outside it (an event, a timer, an answer of the daemon)
//! or handed control back to the host. A quick call of the host's own, such as the clock or the
//! log, is not waiting; neither is the host briefly calling back into the plugin to allocate.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use wasmtime::CallHook;

#[derive(Debug, Default)]
pub(crate) struct Busy(Mutex<State>);

#[derive(Debug, Default)]
struct State {
    /// Time run before the current stretch.
    spent: Duration,
    /// When the plugin's code began running, while it runs.
    since: Option<Instant>,
    /// Calls into the host not yet returned from.
    in_host: u32,
}

impl State {
    fn pause(&mut self, now: Instant) {
        if let Some(since) = self.since.take() {
            self.spent += now.saturating_duration_since(since);
        }
    }
}

impl Busy {
    pub(crate) fn hook(&self, hook: CallHook) {
        let now = Instant::now();
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match hook {
            CallHook::CallingWasm => {
                state.since.get_or_insert(now);
            }
            CallHook::ReturningFromHost => {
                state.in_host = state.in_host.saturating_sub(1);
                state.since.get_or_insert(now);
            }
            CallHook::CallingHost => {
                state.pause(now);
                state.in_host += 1;
            }
            CallHook::ReturningFromWasm => {
                state.pause(now);
                if state.in_host == 0 {
                    state.spent = Duration::ZERO;
                }
            }
        }
    }

    /// The plugin waited for something outside it.
    pub(crate) fn waited(&self) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).spent = Duration::ZERO;
    }

    /// How long the plugin has run since it last let go.
    pub(crate) fn spent(&self) -> Duration {
        let state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let running = state.since.map_or(Duration::ZERO, |since| since.elapsed());
        state.spent + running
    }
}

#[cfg(test)]
mod tests {
    use std::thread::sleep;

    use super::*;

    const STEP: Duration = Duration::from_millis(20);

    #[test]
    fn running_counts_until_the_plugin_returns_to_the_host() {
        let busy = Busy::default();
        busy.hook(CallHook::CallingWasm);
        sleep(STEP);
        assert!(busy.spent() >= STEP);
        busy.hook(CallHook::ReturningFromWasm);
        assert_eq!(busy.spent(), Duration::ZERO);
    }

    #[test]
    fn quick_host_calls_neither_count_nor_reset() {
        let busy = Busy::default();
        busy.hook(CallHook::CallingWasm);
        sleep(STEP);
        busy.hook(CallHook::CallingHost);
        // The host allocates in the plugin while it answers.
        busy.hook(CallHook::CallingWasm);
        busy.hook(CallHook::ReturningFromWasm);
        sleep(STEP);
        busy.hook(CallHook::ReturningFromHost);
        let spent = busy.spent();
        assert!(spent >= STEP && spent < STEP * 2, "{spent:?}");
    }

    #[test]
    fn waiting_starts_the_count_again() {
        let busy = Busy::default();
        busy.hook(CallHook::CallingWasm);
        sleep(STEP);
        busy.hook(CallHook::CallingHost);
        busy.waited();
        busy.hook(CallHook::ReturningFromHost);
        assert!(busy.spent() < STEP);
    }
}
