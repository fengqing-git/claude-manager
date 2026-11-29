//! Clears a page's stored console history before the server enables the domain that would
//! replay it: Runtime replays up to 1,000 console messages, Log up to 1,000 entries such as
//! failed loads, all at once, and the browser core ends a DevTools connection that has more
//! than 128 messages waiting. The official server keeps no replayed message, so only the
//! page's history is lost: a DevTools window opened later starts empty.
//!
//! An enable waits for the browser's answer; later commands for the same session wait
//! behind it, so the browser still sees them in order. Other sessions are not touched.

use std::collections::HashMap;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::time::Instant;

/// Enables that replay a stored history, and the command that clears it first.
const CLEARS: [(&str, &str); 2] = [
    ("Runtime.enable", "Runtime.discardConsoleEntries"),
    ("Log.enable", "Log.clear"),
];
/// How long an enable waits for the history to be cleared before it goes anyway.
const WAIT: Duration = Duration::from_secs(5);
/// Commands kept behind one enable; past this they all go at once, still in order.
const HELD_LIMIT: usize = 1024;
/// Sessions waiting at once; past this an enable goes without clearing first.
const SESSIONS_LIMIT: usize = 256;

struct Held {
    id: i64,
    deadline: Instant,
    messages: Vec<Value>,
}

/// What an answer from the browser meant.
pub(super) struct Released {
    pub(super) messages: Vec<Value>,
    /// The browser's error for the clearing, when it refused it.
    pub(super) error: Option<String>,
}

pub(super) struct ConsoleReset {
    /// Counts down from the largest id the browser accepts; clients count up from 1.
    next: i64,
    held: HashMap<String, Held>,
}

impl Default for ConsoleReset {
    fn default() -> Self {
        Self {
            next: i64::from(i32::MAX),
            held: HashMap::new(),
        }
    }
}

impl ConsoleReset {
    /// What to send the browser for a client's message, in order; empty while it waits.
    pub(super) fn outgoing(&mut self, message: Value, now: Instant) -> Vec<Value> {
        let Some(session) = message
            .get("sessionId")
            .and_then(Value::as_str)
            .map(str::to_owned)
        else {
            return vec![message];
        };
        if let Some(held) = self.held.get_mut(&session) {
            held.messages.push(message);
            if held.messages.len() > HELD_LIMIT {
                return self
                    .held
                    .remove(&session)
                    .map(|held| held.messages)
                    .unwrap_or_default();
            }
            return Vec::new();
        }
        let method = message.get("method").and_then(Value::as_str);
        let Some((_, clearing)) = CLEARS.iter().find(|(enable, _)| Some(*enable) == method) else {
            return vec![message];
        };
        if self.held.len() >= SESSIONS_LIMIT || self.next <= 0 {
            return vec![message];
        }
        let id = self.next;
        self.next -= 1;
        let clear = json!({"id":id,"method":clearing,"sessionId":session});
        self.held.insert(
            session,
            Held {
                id,
                deadline: now + WAIT,
                messages: vec![message],
            },
        );
        vec![clear]
    }

    /// Takes the browser's answer to a clearing; it is not for the client.
    pub(super) fn answer(&mut self, message: &Value, now: Instant) -> Option<Released> {
        let id = message.get("id").and_then(Value::as_i64)?;
        let session = message.get("sessionId").and_then(Value::as_str)?;
        if self.held.get(session)?.id != id {
            return None;
        }
        let held = self.held.remove(session)?;
        let error = message.get("error").map(|error| {
            error
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("no message")
                .chars()
                .take(200)
                .collect()
        });
        Some(Released {
            messages: self.release(held.messages, now),
            error,
        })
    }

    pub(super) fn deadline(&self) -> Option<Instant> {
        self.held.values().map(|held| held.deadline).min()
    }

    /// Enables whose clearing was not answered in time, with what waited behind them.
    pub(super) fn expired(&mut self, now: Instant) -> Vec<Vec<Value>> {
        let late: Vec<String> = self
            .held
            .iter()
            .filter(|(_, held)| held.deadline <= now)
            .map(|(session, _)| session.clone())
            .collect();
        let mut released = Vec::new();
        for session in late {
            if let Some(held) = self.held.remove(&session) {
                released.push(self.release(held.messages, now));
            }
        }
        released
    }

    /// The connection is gone; what waited belonged to it.
    pub(super) fn clear(&mut self) {
        self.held.clear();
    }

    /// The enable that waited goes first; another enable behind it waits for its own
    /// clearing in turn.
    fn release(&mut self, messages: Vec<Value>, now: Instant) -> Vec<Value> {
        let mut messages = messages.into_iter();
        let mut sent: Vec<Value> = messages.next().into_iter().collect();
        for message in messages {
            sent.extend(self.outgoing(message, now));
        }
        sent
    }
}

#[cfg(test)]
#[path = "console_reset_tests.rs"]
mod tests;
