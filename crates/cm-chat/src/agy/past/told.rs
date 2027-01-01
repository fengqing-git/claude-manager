//! The past of a conversation that no engine has: whoever has `agy` tell it (`session/load`) reads
//! it here, as an engine would.

use std::collections::HashSet;

use serde_json::Value;

use super::reader::{Known, Reader};
use super::times::AgyTimes;
use super::{AgyPast, AgyTurn};
use crate::agy::kept::AgySaid;
use crate::agy::wire::Update;

/// Gathers what `agy` tells of a conversation until its answer says that this was all.
#[derive(Debug)]
pub struct AgyPastReader(Reader);

/// A conversation's past as it was told, with what was kept of it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgyPastRead {
    pub past: AgyPast,
    /// Those of what was kept that are in it, and what is to be kept of messages that nobody knew
    /// of: those that were sent in a terminal.
    pub said: Vec<AgySaid>,
}

impl AgyPastReader {
    /// `servers`: the names of those the conversation has.
    pub fn new(servers: &[String]) -> Self {
        Self(Reader::new(servers))
    }

    /// Takes the `params` of a `session/update`; what is not of the past is let go.
    pub fn take(&mut self, params: &Value) {
        if let Some(update) = params.get("update").and_then(Update::of) {
            self.0.take(update);
        }
    }

    /// About how much it holds so far.
    pub fn bytes(&self) -> usize {
        self.0.bytes()
    }

    /// `said`: what was kept of its messages, oldest first.
    pub fn finish(self, said: &[AgySaid], times: AgyTimes) -> AgyPastRead {
        let read = self.0.finish(&Known {
            said,
            unanswered: &HashSet::new(),
            is_cut: false,
            times,
        });
        let turns = read.turns.iter();
        AgyPastRead {
            past: AgyPast {
                turns: turns.map(|turn| AgyTurn::of(turn.iter())).collect(),
            },
            said: read.said,
        }
    }
}
