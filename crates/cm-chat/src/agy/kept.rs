//! What `agy` keeps nothing of, and this app therefore does: when a message was sent, its images,
//! and how its turn went. A conversation's past is told by its words alone, so that is what a
//! message is known again by. What the model did by itself is known by where it began.

use std::collections::BTreeMap;

use cm_chat_proto::{ChatImage, Timestamp, TurnEndReason, TurnTokens};
use serde::{Deserialize, Serialize};

/// A message of the person's, by its item's id; or what the model did with no message, `woken` by
/// something that went on behind the conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgySaid {
    pub id: String,
    pub at: Timestamp,
    /// Knows its words again; empty where `agy` has nothing of it.
    pub print: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ChatImage>,
    /// Of every `send` it is made of.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<String>,
    /// It went into a turn that ran, and began none.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_joined: bool,
    /// Pictures alone that `agy` tells no way: it had them in another mode than the one for plans,
    /// or never.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_untold: bool,
    /// `agy` was given it and never answered: it went once more, as another one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_unheard: bool,
    /// Its words, only where `agy` may have none of it: its program was gone, or turned it down.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
    /// The step or the call `agy` told last before it, if there was any. Those with `words`, and
    /// pictures alone, which `agy` does not tell again, stand behind it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// Nobody's message: the step or the call the model began with by itself. No item has its id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub woken: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<AgyTurnKept>,
    /// What the model said last in a turn that did not come to its own end: `agy` tells nothing of
    /// a step that was stopped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut: Option<AgyCut>,
}

impl AgySaid {
    pub(super) fn new(id: &str, words: &str, at: Timestamp, images: Vec<ChatImage>) -> Self {
        Self {
            id: id.to_owned(),
            at,
            print: print_of(words),
            images,
            keys: Vec::new(),
            is_joined: false,
            is_untold: false,
            is_unheard: false,
            words: None,
            after: None,
            woken: None,
            turn: None,
            cut: None,
        }
    }

    /// `agy` has nothing of it: the same words in its past are another message's.
    pub(super) fn never_read(&mut self) {
        if self.has_print() {
            self.print.clear();
        }
    }

    /// `agy` may tell its words. Pictures alone are told no way.
    pub(super) fn has_print(&self) -> bool {
        !self.print.is_empty() && self.print != print_of("")
    }

    /// What the model does by itself from `at` on.
    pub(super) fn unasked(id: &str, at: Timestamp) -> Self {
        Self {
            print: String::new(),
            ..Self::new(id, "", at, Vec::new())
        }
    }
}

/// FNV-1a: the same for the same words, whichever version of the app asks.
pub(super) fn print_of(words: &str) -> String {
    let hash = words
        .trim()
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325, |hash: u64, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    format!("{hash:016x}")
}

/// How the turn a message began went; none of it for one that joined a turn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgyTurnKept {
    pub ended_at: Timestamp,
    pub reason: TurnEndReason,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<TurnTokens>,
    /// What was said of its end, but that it went well.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<AgyNotice>,
}

/// A step of the model's, as far as it was shown. Only for whoever reads the conversation: `agy`
/// goes on without it, and is not told.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgyCut {
    /// As `agy` calls it.
    pub step: String,
    /// The step or the call that `agy` told last before it, if there was any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub thought: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
}

/// A notice's code and its values ([`cm_chat_proto::notice`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgyNotice {
    pub code: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, String>,
}
