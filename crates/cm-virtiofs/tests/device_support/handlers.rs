//! Handlers for tests to plug into the device.

use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use cm_virtiofs::{Handler, ReplyBody, RequestBody};

use super::TIMEOUT;

/// A handler written as a closure.
pub struct FnHandler<F>(pub F);

impl<F> Handler for FnHandler<F>
where
    F: Fn(&mut dyn RequestBody, &mut dyn ReplyBody) -> bool + Send + Sync,
{
    fn handle(&self, request: &mut dyn RequestBody, reply: &mut dyn ReplyBody) -> bool {
        (self.0)(request, reply)
    }
}

/// Reads the whole request and writes it back reversed.
pub fn reversing_handler() -> Arc<dyn Handler> {
    Arc::new(FnHandler(
        |request: &mut dyn RequestBody, reply: &mut dyn ReplyBody| {
            let mut bytes = vec![0; request.remaining()];
            request.read_exact(&mut bytes).unwrap();
            bytes.reverse();
            reply.write_all(&bytes).unwrap();
            true
        },
    ))
}

/// Lets requests in only when a test opens it, and counts who is inside.
#[derive(Default)]
pub struct Gate {
    state: Mutex<GateState>,
    changed: Condvar,
}

#[derive(Default)]
struct GateState {
    is_open: bool,
    entered: usize,
    inside: usize,
    most_inside: usize,
}

impl Gate {
    pub fn pass(&self) {
        let mut state = self.state.lock().unwrap();
        state.entered += 1;
        state.inside += 1;
        state.most_inside = state.most_inside.max(state.inside);
        self.changed.notify_all();
        while !state.is_open {
            state = self.changed.wait(state).unwrap();
        }
        state.inside -= 1;
        self.changed.notify_all();
    }

    pub fn open(&self) {
        self.state.lock().unwrap().is_open = true;
        self.changed.notify_all();
    }

    /// Whether `count` requests have arrived within `timeout`.
    pub fn wait_entered(&self, count: usize, timeout: Duration) -> bool {
        let state = self.state.lock().unwrap();
        let (_state, result) = self
            .changed
            .wait_timeout_while(state, timeout, |state| state.entered < count)
            .unwrap();
        !result.timed_out()
    }

    pub fn expect_entered(&self, count: usize) {
        assert!(
            self.wait_entered(count, TIMEOUT),
            "{count} requests did not arrive"
        );
    }

    pub fn entered(&self) -> usize {
        self.state.lock().unwrap().entered
    }

    pub fn most_inside(&self) -> usize {
        self.state.lock().unwrap().most_inside
    }
}

/// A handler that waits at `gate` and reports no reply.
pub fn gated_handler(gate: &Arc<Gate>) -> Arc<dyn Handler> {
    let gate = Arc::clone(gate);
    Arc::new(FnHandler(
        move |_: &mut dyn RequestBody, _: &mut dyn ReplyBody| {
            gate.pass();
            false
        },
    ))
}
