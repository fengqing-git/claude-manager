//! How much one account, and all of them together, may ask of this computer through their MCP
//! bridges.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::time::Instant;

/// Connections open at once per account, each a program or a TCP connection on this computer.
pub(crate) const MAX_CONNECTIONS: usize = 128;
/// Connections open at once per conversation (the Claude Code session the hub names), so one
/// that goes wrong cannot take all of its account's places.
pub(crate) const MAX_CONVERSATION_CONNECTIONS: usize = 16;
/// New connections in a burst: as many as the account may hold, so conversations that start
/// together all connect. Afterwards one per [`REFILL`].
const BURST: u32 = 128;
const REFILL: Duration = Duration::from_millis(250);
/// MCP programs running on this computer at once, for every account together: each connection
/// to a server that runs as a program here holds one, while forwarded ports and the servers the
/// daemon answers itself hold none.
pub(crate) const MAX_PROGRAMS: usize = 256;

#[derive(Debug)]
pub(crate) struct Limits {
    state: Arc<Mutex<State>>,
}

#[derive(Debug)]
struct State {
    tokens: u32,
    updated: Instant,
    open: usize,
    /// Places held, by the Claude Code that asked for them, as far as the hub said which.
    holders: HashMap<String, usize>,
}

/// A connection's place among the account's and its conversation's, given back when it drops.
#[derive(Debug)]
pub(crate) struct Place {
    holder: Option<String>,
    state: Arc<Mutex<State>>,
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut state = lock(&self.state);
        state.open = state.open.saturating_sub(1);
        let Some(holder) = self.holder.take() else {
            return;
        };
        if let Some(count) = state.holders.get_mut(&holder) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                state.holders.remove(&holder);
            }
        }
    }
}

/// How the account's places stand: for the log when one is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Taken {
    pub(crate) open: usize,
    /// The Claude Codes that hold them, of those the hub named.
    pub(crate) callers: usize,
}

/// Why a connection was refused, as the hub shows it to Claude Code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// Its conversation holds [`MAX_CONVERSATION_CONNECTIONS`] already.
    ConversationFull,
    /// The account holds [`MAX_CONNECTIONS`] already.
    AccountFull,
    TooFast,
    /// This computer runs [`MAX_PROGRAMS`] already.
    ComputerFull,
}

impl Refusal {
    pub(crate) fn reason(self) -> &'static str {
        match self {
            Self::ConversationFull => "this conversation has too many MCP connections open",
            Self::AccountFull => "this account has too many MCP connections open",
            Self::TooFast => "this account opens MCP connections too quickly; try again",
            Self::ComputerFull => "this computer has too many MCP programs running",
        }
    }

    /// Which limit refused it, for the log.
    pub(crate) fn limit(self) -> &'static str {
        match self {
            Self::ConversationFull => "conversation",
            Self::AccountFull => "account",
            Self::TooFast => "rate",
            Self::ComputerFull => "computer",
        }
    }
}

/// A refused connection, with how the places stood when it was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Refused {
    pub(crate) refusal: Refusal,
    pub(crate) taken: Taken,
    /// The places its conversation held; `None` when the hub named none.
    pub(crate) held: Option<usize>,
}

impl Limits {
    pub(crate) fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                tokens: BURST,
                updated: Instant::now(),
                open: 0,
                holders: HashMap::new(),
            })),
        }
    }

    pub(crate) fn taken(&self) -> Taken {
        lock(&self.state).taken()
    }

    /// The places `holder` holds.
    #[cfg(test)]
    pub(crate) fn held(&self, holder: &str) -> usize {
        lock(&self.state).holders.get(holder).copied().unwrap_or(0)
    }

    /// A place for one more connection of `holder`'s (a Claude Code session, as the hub names
    /// it), held until it drops. A connection the hub names no holder for counts toward the
    /// account alone. Only an admitted connection spends from the rate.
    pub(crate) fn admit(&self, holder: Option<String>) -> Result<Place, Refused> {
        let mut state = lock(&self.state);
        state.refill(Instant::now());
        let held = holder
            .as_ref()
            .map(|holder| state.holders.get(holder).copied().unwrap_or(0));
        let refusal = if held.is_some_and(|held| held >= MAX_CONVERSATION_CONNECTIONS) {
            Some(Refusal::ConversationFull)
        } else if state.open >= MAX_CONNECTIONS {
            Some(Refusal::AccountFull)
        } else if state.tokens == 0 {
            Some(Refusal::TooFast)
        } else {
            None
        };
        if let Some(refusal) = refusal {
            return Err(Refused {
                refusal,
                taken: state.taken(),
                held,
            });
        }
        state.tokens -= 1;
        state.open += 1;
        if let Some(holder) = &holder {
            *state.holders.entry(holder.clone()).or_default() += 1;
        }
        Ok(Place {
            holder,
            state: Arc::clone(&self.state),
        })
    }
}

impl State {
    fn taken(&self) -> Taken {
        Taken {
            open: self.open,
            callers: self.holders.len(),
        }
    }

    fn refill(&mut self, now: Instant) {
        let earned = (now - self.updated).as_millis() / REFILL.as_millis();
        if earned == 0 {
            return;
        }
        let earned = u32::try_from(earned).unwrap_or(u32::MAX);
        self.tokens = self.tokens.saturating_add(earned).min(BURST);
        self.updated += REFILL * earned.min(BURST);
        if self.tokens == BURST {
            self.updated = now;
        }
    }
}

/// This computer's places for MCP programs, shared by every account.
#[derive(Debug, Default)]
pub(crate) struct Programs {
    running: Arc<Mutex<usize>>,
}

/// A program's place on this computer, given back when it drops.
#[derive(Debug)]
pub(crate) struct ProgramPlace {
    running: Arc<Mutex<usize>>,
}

impl Drop for ProgramPlace {
    fn drop(&mut self) {
        let mut running = lock(&self.running);
        *running = running.saturating_sub(1);
    }
}

impl Programs {
    /// A place for one more program, held until it drops; or how many run when there is none.
    pub(crate) fn start(&self) -> Result<ProgramPlace, usize> {
        let mut running = lock(&self.running);
        if *running >= MAX_PROGRAMS {
            return Err(*running);
        }
        *running += 1;
        Ok(ProgramPlace {
            running: Arc::clone(&self.running),
        })
    }

    #[cfg(test)]
    pub(crate) fn running(&self) -> usize {
        *lock(&self.running)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
#[path = "limits_tests.rs"]
mod tests;
