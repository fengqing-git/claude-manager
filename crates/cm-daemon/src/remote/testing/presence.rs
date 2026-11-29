//! A stand-in for the system's verification dialog: it answers as the test scripts it (yes when
//! nothing is scripted) and records what each dialog said and whether it closed unanswered.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;

use crate::remote::presence::{Presence, Verdict};

/// What the next dialog does.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Scripted {
    Say(Verdict),
    /// Shows and never answers, as when nobody is at the computer.
    Wait,
}

#[derive(Clone, Default)]
pub(crate) struct ScriptedPresence {
    state: Arc<Mutex<State>>,
}

#[derive(Default)]
struct State {
    script: VecDeque<Scripted>,
    reasons: Vec<String>,
    showing: usize,
    closed: usize,
}

impl ScriptedPresence {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The next dialog answers `verdict`.
    pub(crate) fn say(&self, verdict: Verdict) {
        self.state().script.push_back(Scripted::Say(verdict));
    }

    /// The next dialog shows until it is closed.
    pub(crate) fn wait(&self) {
        self.state().script.push_back(Scripted::Wait);
    }

    /// What every dialog so far said, in order.
    pub(crate) fn reasons(&self) -> Vec<String> {
        self.state().reasons.clone()
    }

    pub(crate) fn asked(&self) -> usize {
        self.state().reasons.len()
    }

    /// Dialogs showing now.
    pub(crate) fn showing(&self) -> usize {
        self.state().showing
    }

    /// Dialogs closed before they answered.
    pub(crate) fn closed(&self) -> usize {
        self.state().closed
    }
}

/// A dialog on screen; it closes when the future that waits on it is dropped.
struct Showing(Arc<Mutex<State>>);

impl Drop for Showing {
    fn drop(&mut self) {
        let mut state = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        state.showing -= 1;
        state.closed += 1;
    }
}

#[async_trait]
impl Presence for ScriptedPresence {
    async fn confirm(&self, reason: &str) -> Verdict {
        let next = {
            let mut state = self.state();
            state.reasons.push(reason.to_owned());
            state
                .script
                .pop_front()
                .unwrap_or(Scripted::Say(Verdict::Verified))
        };
        match next {
            Scripted::Say(verdict) => verdict,
            Scripted::Wait => {
                self.state().showing += 1;
                let _showing = Showing(Arc::clone(&self.state));
                std::future::pending().await
            }
        }
    }
}
