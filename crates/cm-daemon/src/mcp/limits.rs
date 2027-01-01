//! How much one account, and all of them together, may ask of this computer through their MCP
//! bridges.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cm_model::InstanceId;
use tokio::time::Instant;

/// Connections open at once per account, for 64 conversations with eight servers each: six from
/// Claude Manager (`host`, `ssh`, `cm-feedback`, `cm-pages`, `cm-plugins`, and in a crew `crew`
/// or `task`) and two of the person's own.
pub(crate) const MAX_CONNECTIONS: usize = 512;
/// Connections open at once per conversation (the Claude Code session the hub names), so one
/// that goes wrong cannot take all of its account's places.
pub(crate) const MAX_CONVERSATION_CONNECTIONS: usize = 16;
/// The same per server, of those that do not say which conversation is theirs (forwarded ports).
/// Whatever goes wrong with one, 64 conversations keep room for the six servers each has.
pub(crate) const MAX_SERVER_CONNECTIONS: usize = 128;
/// New connections of an account in a burst: as many as it may hold, so conversations that
/// start together all connect. Afterwards one per [`REFILL`]: 64 conversations with six servers
/// each may all come back once more within half a minute.
const BURST: u32 = 512;
const REFILL: Duration = Duration::from_millis(100);
/// The same for one conversation, or one server where they name none, so that whatever keeps
/// reconnecting leaves the others most of their account's rate.
const HOLDER_BURST: u32 = 128;
const HOLDER_REFILL: Duration = Duration::from_millis(250);
/// MCP programs running on this computer at once, for every account together: each connection
/// to a server that runs as a program here holds one, while forwarded ports and the servers the
/// daemon answers itself hold none. Whatever one account runs leaves 128 to the others.
pub(crate) const MAX_PROGRAMS: usize = 384;
/// Those of one account: 64 conversations with three each, `host` and the person's own two,
/// leave the crew room to start one more session.
pub(crate) const MAX_ACCOUNT_PROGRAMS: usize = 256;

/// Whom a connection counts for besides its account.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Holder {
    /// The Claude Code session or conversation with Codex that asked, as the hub names it.
    Conversation(String),
    /// The server it is for, where the hub names no conversation.
    Server(String),
}

#[derive(Debug)]
pub(crate) struct Limits {
    state: Arc<Mutex<State>>,
}

#[derive(Debug)]
struct State {
    rate: Rate,
    open: usize,
    /// One that holds no place stays until its rate is whole again, or reconnecting would make
    /// it so.
    holders: HashMap<Holder, Held>,
}

#[derive(Debug)]
struct Held {
    rate: Rate,
    open: usize,
}

/// A connection's place among the account's and its holder's, given back when it drops.
#[derive(Debug)]
pub(crate) struct Place {
    holder: Holder,
    state: Arc<Mutex<State>>,
}

impl Drop for Place {
    fn drop(&mut self) {
        let mut state = lock(&self.state);
        state.open = state.open.saturating_sub(1);
        if let Some(held) = state.holders.get_mut(&self.holder) {
            held.open = held.open.saturating_sub(1);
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
    /// Its server holds [`MAX_SERVER_CONNECTIONS`] already that name no conversation.
    ServerFull,
    /// The account holds [`MAX_CONNECTIONS`] already.
    AccountFull,
    ConversationTooFast,
    ServerTooFast,
    TooFast,
    /// The account runs [`MAX_ACCOUNT_PROGRAMS`] on this computer already.
    AccountPrograms,
    /// This computer runs [`MAX_PROGRAMS`] already.
    ComputerFull,
}

impl Refusal {
    pub(crate) fn reason(self) -> &'static str {
        match self {
            Self::ConversationFull => "this conversation has too many MCP connections open",
            Self::ServerFull => "this server has too many connections open from this account",
            Self::AccountFull => "this account has too many MCP connections open",
            Self::ConversationTooFast => {
                "this conversation opens MCP connections too quickly; try again"
            }
            Self::ServerTooFast => {
                "this account opens connections to this server too quickly; try again"
            }
            Self::TooFast => "this account opens MCP connections too quickly; try again",
            Self::AccountPrograms => "this account has too many MCP programs running",
            Self::ComputerFull => "this computer has too many MCP programs running",
        }
    }

    /// Which limit refused it, for the log.
    pub(crate) fn limit(self) -> &'static str {
        match self {
            Self::ConversationFull => "conversation",
            Self::ServerFull => "server",
            Self::AccountFull => "account",
            Self::ConversationTooFast => "conversation_rate",
            Self::ServerTooFast => "server_rate",
            Self::TooFast => "rate",
            Self::AccountPrograms => "account_programs",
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

impl Holder {
    /// The places it may hold at once.
    fn places(&self) -> usize {
        match self {
            Self::Conversation(_) => MAX_CONVERSATION_CONNECTIONS,
            Self::Server(_) => MAX_SERVER_CONNECTIONS,
        }
    }

    fn full(&self) -> Refusal {
        match self {
            Self::Conversation(_) => Refusal::ConversationFull,
            Self::Server(_) => Refusal::ServerFull,
        }
    }

    fn too_fast(&self) -> Refusal {
        match self {
            Self::Conversation(_) => Refusal::ConversationTooFast,
            Self::Server(_) => Refusal::ServerTooFast,
        }
    }

    fn is_conversation(&self) -> bool {
        matches!(self, Self::Conversation(_))
    }
}

impl Limits {
    pub(crate) fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                rate: Rate::new(BURST, REFILL),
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
    pub(crate) fn held(&self, holder: &Holder) -> usize {
        lock(&self.state).held(holder)
    }

    /// A place for one more connection of `holder`'s, held until it drops. Only an admitted
    /// connection spends from the rates.
    pub(crate) fn admit(&self, holder: Holder) -> Result<Place, Refused> {
        let mut state = lock(&self.state);
        state.refill();
        let held = state.held(&holder);
        let holders = &state.holders;
        let is_too_fast = holders.get(&holder).is_some_and(|it| it.rate.tokens == 0);
        let refusal = if held >= holder.places() {
            Some(holder.full())
        } else if state.open >= MAX_CONNECTIONS {
            Some(Refusal::AccountFull)
        } else if is_too_fast {
            Some(holder.too_fast())
        } else if state.rate.tokens == 0 {
            Some(Refusal::TooFast)
        } else {
            None
        };
        if let Some(refusal) = refusal {
            return Err(Refused {
                refusal,
                taken: state.taken(),
                held: holder.is_conversation().then_some(held),
            });
        }
        state.rate.tokens -= 1;
        state.open += 1;
        let held = state.holders.entry(holder.clone()).or_insert_with(|| Held {
            rate: Rate::new(HOLDER_BURST, HOLDER_REFILL),
            open: 0,
        });
        held.rate.tokens -= 1;
        held.open += 1;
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
            callers: self
                .holders
                .iter()
                .filter(|(holder, held)| holder.is_conversation() && held.open > 0)
                .count(),
        }
    }

    fn held(&self, holder: &Holder) -> usize {
        self.holders.get(holder).map_or(0, |held| held.open)
    }

    fn refill(&mut self) {
        let now = Instant::now();
        self.rate.refill(now);
        self.holders.retain(|_, held| {
            held.rate.refill(now);
            held.open > 0 || held.rate.tokens < held.rate.burst
        });
    }
}

/// How many new connections may come at once, and how soon after them one more.
#[derive(Debug)]
struct Rate {
    burst: u32,
    every: Duration,
    tokens: u32,
    updated: Instant,
}

impl Rate {
    fn new(burst: u32, every: Duration) -> Self {
        Self {
            burst,
            every,
            tokens: burst,
            updated: Instant::now(),
        }
    }

    fn refill(&mut self, now: Instant) {
        let earned = (now - self.updated).as_millis() / self.every.as_millis();
        if earned == 0 {
            return;
        }
        let earned = u32::try_from(earned).unwrap_or(u32::MAX);
        self.tokens = self.tokens.saturating_add(earned).min(self.burst);
        self.updated += self.every * earned.min(self.burst);
        if self.tokens == self.burst {
            self.updated = now;
        }
    }
}

/// This computer's places for MCP programs, shared by every account.
#[derive(Debug, Default)]
pub(crate) struct Programs {
    running: Arc<Mutex<HashMap<InstanceId, usize>>>,
}

/// A program's place on this computer, given back when it drops.
#[derive(Debug)]
pub(crate) struct ProgramPlace {
    account: InstanceId,
    running: Arc<Mutex<HashMap<InstanceId, usize>>>,
}

impl Drop for ProgramPlace {
    fn drop(&mut self) {
        let mut running = lock(&self.running);
        if let Some(count) = running.get_mut(&self.account) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                running.remove(&self.account);
            }
        }
    }
}

impl Programs {
    /// A place for one more program of `account`'s, held until it drops; or, when there is none,
    /// why, and how many programs run on this computer.
    pub(crate) fn start(&self, account: InstanceId) -> Result<ProgramPlace, (Refusal, usize)> {
        let mut running = lock(&self.running);
        let all: usize = running.values().sum();
        if all >= MAX_PROGRAMS {
            return Err((Refusal::ComputerFull, all));
        }
        let count = running.entry(account).or_default();
        if *count >= MAX_ACCOUNT_PROGRAMS {
            return Err((Refusal::AccountPrograms, all));
        }
        *count += 1;
        Ok(ProgramPlace {
            account,
            running: Arc::clone(&self.running),
        })
    }

    /// How many more programs may start for `account`.
    pub(crate) fn left(&self, account: InstanceId) -> usize {
        let running = lock(&self.running);
        let all: usize = running.values().sum();
        let own = running.get(&account).copied().unwrap_or(0);
        let of_all = MAX_PROGRAMS.saturating_sub(all);
        of_all.min(MAX_ACCOUNT_PROGRAMS.saturating_sub(own))
    }

    #[cfg(test)]
    pub(crate) fn running(&self) -> usize {
        lock(&self.running).values().sum()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
#[path = "limits_tests.rs"]
mod tests;
