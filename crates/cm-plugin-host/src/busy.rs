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
        self.hook_at(hook, Instant::now());
    }

    fn hook_at(&self, hook: CallHook, now: Instant) {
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
        self.spent_at(Instant::now())
    }

    fn spent_at(&self, now: Instant) -> Duration {
        let state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let running = state
            .since
            .map_or(Duration::ZERO, |since| now.saturating_duration_since(since));
        state.spent + running
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: Duration = Duration::from_millis(20);

    #[test]
    fn running_counts_until_the_plugin_returns_to_the_host() {
        let (busy, start) = (Busy::default(), Instant::now());
        busy.hook_at(CallHook::CallingWasm, start);
        assert_eq!(busy.spent_at(start), Duration::ZERO);
        assert_eq!(busy.spent_at(start + STEP), STEP);
        busy.hook_at(CallHook::ReturningFromWasm, start + STEP);
        assert_eq!(busy.spent_at(start + STEP * 2), Duration::ZERO);
    }

    #[test]
    fn quick_host_calls_neither_count_nor_reset() {
        let (busy, start) = (Busy::default(), Instant::now());
        busy.hook_at(CallHook::CallingWasm, start);
        busy.hook_at(CallHook::CallingHost, start + STEP);
        // The host allocates in the plugin while it answers.
        busy.hook_at(CallHook::CallingWasm, start + STEP);
        busy.hook_at(CallHook::ReturningFromWasm, start + STEP);
        assert_eq!(busy.spent_at(start + STEP * 2), STEP);
        busy.hook_at(CallHook::ReturningFromHost, start + STEP * 2);
        assert_eq!(busy.spent_at(start + STEP * 2), STEP);
        assert_eq!(busy.spent_at(start + STEP * 3), STEP * 2);
    }

    #[test]
    fn waiting_starts_the_count_again() {
        let (busy, start) = (Busy::default(), Instant::now());
        busy.hook_at(CallHook::CallingWasm, start);
        busy.hook_at(CallHook::CallingHost, start + STEP);
        busy.waited();
        busy.hook_at(CallHook::ReturningFromHost, start + STEP * 5);
        assert_eq!(busy.spent_at(start + STEP * 5), Duration::ZERO);
        assert_eq!(busy.spent_at(start + STEP * 6), STEP);
    }
}
