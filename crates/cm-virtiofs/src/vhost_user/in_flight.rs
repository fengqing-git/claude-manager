//! Counts the chains a queue has taken but not finished, and limits how many that can be.

use parking_lot::{Condvar, Mutex};

struct State {
    count: usize,
    is_stopping: bool,
}

pub(super) struct InFlight {
    limit: usize,
    state: Mutex<State>,
    changed: Condvar,
}

impl InFlight {
    pub(super) fn new(limit: usize) -> Self {
        Self {
            limit,
            state: Mutex::new(State {
                count: 0,
                is_stopping: false,
            }),
            changed: Condvar::new(),
        }
    }

    /// Waits for room for one more chain. Returns false when the queue is stopping instead.
    pub(super) fn acquire(&self) -> bool {
        let mut state = self.state.lock();
        while state.count >= self.limit && !state.is_stopping {
            self.changed.wait(&mut state);
        }
        if state.is_stopping {
            return false;
        }
        state.count += 1;
        true
    }

    pub(super) fn release(&self) {
        let mut state = self.state.lock();
        state.count -= 1;
        self.changed.notify_all();
    }

    pub(super) fn request_stop(&self) {
        self.state.lock().is_stopping = true;
        self.changed.notify_all();
    }

    pub(super) fn wait_until_idle(&self) {
        let mut state = self.state.lock();
        while state.count > 0 {
            self.changed.wait(&mut state);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::mpsc;
    use std::thread;

    use super::*;

    #[test]
    fn acquire_waits_for_room() {
        let in_flight = Arc::new(InFlight::new(1));
        assert!(in_flight.acquire());
        let (sender, receiver) = mpsc::channel();
        let waiter = {
            let in_flight = Arc::clone(&in_flight);
            thread::spawn(move || {
                let acquired = in_flight.acquire();
                sender.send(acquired).unwrap();
            })
        };
        assert!(receiver.try_recv().is_err());
        in_flight.release();
        assert!(receiver.recv().unwrap());
        waiter.join().unwrap();
    }

    #[test]
    fn stopping_wakes_a_waiter_and_refuses_new_chains() {
        let in_flight = Arc::new(InFlight::new(1));
        assert!(in_flight.acquire());
        let waiter = {
            let in_flight = Arc::clone(&in_flight);
            thread::spawn(move || in_flight.acquire())
        };
        in_flight.request_stop();
        assert!(!waiter.join().unwrap());
        assert!(!in_flight.acquire());
        in_flight.release();
        in_flight.wait_until_idle();
    }
}
