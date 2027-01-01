//! What a conversation with `agy` answers with.

use std::time::Duration;

use cm_chat_proto::{ChatEvent, ChatImage, ChatRef, ModelChoice};
use serde_json::Value;

use super::kept::AgySaid;
use super::past::{AgyPast, AgyTurn};
use crate::conversation::{CommandOutcome, TimerId};

/// To be carried out in this order: `named` and `said` are written down before anybody is given
/// `events`, and `requests` go one after the other.
#[derive(Debug, Default)]
pub struct AgyEffects {
    pub events: Vec<ChatEvent>,
    pub requests: Vec<AgyRequest>,
    pub reply: Option<CommandOutcome>,
    /// `agy` named the conversation: it is this one from now on.
    pub named: Option<ChatRef>,
    /// The title `agy` gave it. The daemon decides what it is called, and says so
    /// ([`super::AgyFact::Title`]).
    pub titled: Option<String>,
    /// To be kept with the conversation, for the next engine: `agy` keeps none of it. One whose id
    /// was kept before takes its place.
    pub said: Vec<AgySaid>,
    /// The whole past of a conversation that was taken up, once: what is older than memory's
    /// items ([`super::AgyConversation::history_boundary`]) is read from it.
    pub past: Option<AgyPast>,
    /// Turns that are over, or changed after they were, and single items of older ones that did:
    /// to be added to that ([`AgyPast::take`]).
    pub over: Vec<AgyTurn>,
    pub news: Vec<AgyNews>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AgyRequest {
    /// One line for the program's standard input.
    Send(Value),
    /// The same, after the bytes of `images` were put into it, in base64: into the empty `data` of
    /// its `params.prompt` blocks of type `image`, in their order. With one of them unreadable
    /// nothing is written, and `ImageFailed` says so.
    SendWithImages { line: Value, images: Vec<ChatImage> },
    /// Feed back [`super::AgyInput::Timer`] with `id` after this long.
    StartTimer { id: TimerId, after: Duration },
    /// Nothing is left to stop: end the program.
    Close,
}

/// What the conversation heard of the account it runs with.
#[derive(Debug, Clone, PartialEq)]
pub enum AgyNews {
    /// Google switched the service off for whoever is signed in: its own sentence, whole.
    Suspended {
        words: String,
        appeal_page: Option<String>,
    },
    KeyRefused {
        words: String,
    },
    QuotaReached {
        words: String,
        /// The models that share it, `gemini` or `other`, where it is known on which one the turn
        /// ran.
        group: Option<String>,
        /// Seconds until it may go on, where that was said.
        retry_after: Option<u64>,
    },
    SignedOut,
    /// A turn got its answer.
    Worked,
    Models {
        models: Vec<ModelChoice>,
        default_model: Option<String>,
    },
}

/// Why `agy` did not open the conversation, for the caller to word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgyRefusal {
    SignedOut,
    /// It does not have the conversation, or not any more.
    Missing,
    /// It would not go into the mode the person chose, with its own sentence: rather no
    /// conversation than one that asks less.
    ModeRefused(String),
    /// With its own sentence, where it said one.
    Failed(String),
}
