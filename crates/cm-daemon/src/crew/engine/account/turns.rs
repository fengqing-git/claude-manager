//! What a conversation's events say of its turn: the calls under way, the last words, how it
//! ended, and what it asks.

use std::collections::{BTreeMap, HashMap};

use cm_model::Provider;
use cm_proto::chat::{
    Card, CardAsk, ChatEventBody, ChatItem, ItemBody, ToolCall, ToolState, TurnEndReason, notice,
};
use cm_proto::{CrewActivityKind, CrewQuestionKind, TeamQuotaWindow};
use jiff::Timestamp;

use super::super::steps::{self, Activity, Steps};
use super::run::is_turn;
use super::{asks_the_person, program, tells_past_on_opening};

const MAX_WORDS_BYTES: usize = 256 * 1024;
const MAX_OPTIONS: usize = 20;

/// A question dialog of Claude Code's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Question {
    /// The card's id.
    pub(super) card: String,
    /// How many questions it has; one answer goes to each.
    pub(super) count: usize,
    pub(super) text: String,
    pub(super) options: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Happened {
    Activity(Activity),
    /// A row someone wrote; `is_cut`: only its start.
    Row {
        text: String,
        is_cut: bool,
        /// Nobody's words.
        is_automatic: bool,
    },
    Asked(Question),
    /// It waits for what only the person gives, in the app: an approval, a plan's review, or
    /// the answer to a question that is the person's alone.
    Waits {
        card: String,
        kind: CrewQuestionKind,
        text: String,
    },
    /// The question was answered, or is not asked any more.
    Answered(String),
    TurnEnded(TurnEnded),
    Other,
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum TurnEnded {
    /// With its last words.
    Done(String),
    Failed(Failure),
    /// Stopped by someone.
    Stopped,
    /// Over before it was through, though nobody stopped it.
    CutShort(CutShort),
}

/// What cut a turn of Antigravity's short.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum CutShort {
    /// A no to what it asked for, which its program ends the whole turn with.
    Denied,
    /// Its program was gone. Another one goes on with the conversation, not with the turn.
    BrokenOff,
    /// The same before anybody heard a word of it: the next one has its message in the past. Of a
    /// stop meanwhile nobody is told.
    Unheard,
}

/// Why a turn failed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::crew) struct Failure {
    /// What its program said.
    pub(in crate::crew) words: String,
    /// Its notice says beside them that a limit is used up.
    pub(in crate::crew) limit: Option<UsedUp>,
    /// The models that limit is about, by their provider's word (`notice::GROUP`).
    pub(in crate::crew) group: Option<String>,
    /// Its notice says beside them what only a person ends.
    pub(in crate::crew) trouble: Option<Trouble>,
}

/// Why a turn failed, where another try would only fail as well.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::crew) enum Trouble {
    /// The provider switched its service off for whoever is signed in.
    Suspended,
    KeyRefused,
    SignedOut,
    /// Its program asked again and again for an answer it could make nothing of, and was stopped.
    KeptRetrying,
}

/// A used-up limit, as far as the notice knows it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::crew) struct UsedUp {
    pub(in crate::crew) until: Option<Timestamp>,
    pub(in crate::crew) window: Option<TeamQuotaWindow>,
}

impl CutShort {
    /// As the notice of a turn's end says it by its `code`.
    fn of(code: &str) -> Option<Self> {
        match code {
            notice::TURN_STOPPED_BY_DENIAL => Some(Self::Denied),
            notice::TURN_INTERRUPTED => Some(Self::BrokenOff),
            _ => None,
        }
    }
}

impl Failure {
    /// As the notice of a failed turn says it.
    pub(in crate::crew) fn of(params: &BTreeMap<String, String>) -> Self {
        let has = |key: &str| params.get(key).map(String::as_str);
        let is_limit = has(notice::KIND) == Some(notice::USAGE_LIMIT);
        let trouble = match has(notice::KIND) {
            Some(notice::SUSPENDED) => Some(Trouble::Suspended),
            Some(notice::KEY_REFUSED) => Some(Trouble::KeyRefused),
            Some(notice::SIGNED_OUT) => Some(Trouble::SignedOut),
            Some(notice::KEPT_RETRYING) => Some(Trouble::KeptRetrying),
            _ => None,
        };
        Self {
            words: has(notice::DETAIL).unwrap_or_default().to_owned(),
            limit: is_limit.then(|| UsedUp {
                until: has(notice::RESETS_AT).and_then(|at| at.parse().ok()),
                window: match has(notice::WINDOW) {
                    Some("five_hour") => Some(TeamQuotaWindow::FiveHour),
                    Some("seven_day") => Some(TeamQuotaWindow::Weekly),
                    _ => None,
                },
            }),
            group: has(notice::GROUP).filter(|_| is_limit).map(str::to_owned),
            trouble,
        }
    }
}

#[derive(Default)]
pub(super) struct Turns {
    provider: Provider,
    /// A turn is under way, or was as the conversation ended.
    pub(super) is_on: bool,
    pub(super) steps: Steps,
    /// The reply being written, or written last.
    reply: Option<(String, String)>,
    /// Where the last end stands: a row before it is of a turn that is over.
    over: u64,
    /// What the notice of the turn under way says of its failure.
    failure: Option<Failure>,
    /// The same says that nobody stopped it.
    cut_short: Option<CutShort>,
    /// The past says so of the turn it tells.
    was_broken_off: bool,
    /// It told that of the turn under way.
    is_unheard: bool,
    /// Calls by their item, to know when one ends.
    calls: HashMap<String, ()>,
}

impl Turns {
    pub(super) fn new(provider: Provider) -> Self {
        Self {
            provider,
            ..Self::default()
        }
    }

    /// The conversation as it begins to be followed, or followed anew: a log of its own numbers
    /// its rows from the start.
    pub(super) fn past(&mut self, items: &[ChatItem]) {
        let is_end = |item: &&ChatItem| matches!(item.body, ItemBody::TurnEnd { .. });
        let last = items.iter().filter(is_end).map(|item| item.order).max();
        self.over = last.unwrap_or(0);
    }

    pub(super) fn event(&mut self, body: &ChatEventBody) -> Happened {
        match body {
            ChatEventBody::ItemAdded { item } | ChatEventBody::ItemChanged { item } => {
                self.item(item, matches!(body, ChatEventBody::ItemAdded { .. }))
            }
            ChatEventBody::TextAppended { id, text } => {
                if let Some((reply, words)) = &mut self.reply
                    && reply == id
                    && words.len() + text.len() <= MAX_WORDS_BYTES
                {
                    words.push_str(text);
                }
                Happened::Other
            }
            ChatEventBody::StatusChanged { status } if status.is_live => {
                self.is_on = is_turn(self.provider, status.state);
                if std::mem::take(&mut self.is_unheard) && !self.is_on {
                    self.cut_short = Some(CutShort::Unheard);
                    return self.ended(TurnEndReason::Stopped);
                }
                Happened::Other
            }
            _ => Happened::Other,
        }
    }

    fn item(&mut self, item: &ChatItem, is_new: bool) -> Happened {
        match &item.body {
            ItemBody::User {
                text,
                text_total,
                is_automatic,
                ..
            } if is_new => Happened::Row {
                text: text.clone(),
                is_cut: text_total.is_some(),
                is_automatic: *is_automatic,
            },
            // Words of the past, as Antigravity's opens: a turn that was cut off has no end that
            // would tell them from the next one's.
            ItemBody::Assistant { .. }
                if self.provider == Provider::Antigravity && !is_new && !self.is_on =>
            {
                Happened::Other
            }
            // What a turn that is over said, told anew: a question asked in passing is words
            // again once the next message goes past it.
            ItemBody::Assistant { .. }
                if self.provider == Provider::Codex && item.order < self.over =>
            {
                Happened::Other
            }
            ItemBody::Assistant { text, .. } => {
                self.reply = Some((item.id.clone(), text.clone()));
                self.thinks()
            }
            ItemBody::Thinking { .. } => self.thinks(),
            ItemBody::Tool(call) => self.call(&item.id, call),
            ItemBody::Card(card) => self.card(&item.id, card),
            ItemBody::Notice { code, params } if code == notice::TURN_ERROR && is_new => {
                self.failure = Some(Failure::of(params));
                Happened::Other
            }
            ItemBody::Notice { code, .. } if self.provider == Provider::Antigravity => {
                let by = CutShort::of(code);
                if is_new {
                    self.cut_short = by.or(self.cut_short);
                } else {
                    self.was_broken_off |= by == Some(CutShort::BrokenOff);
                }
                Happened::Other
            }
            ItemBody::TurnEnd { reason, .. } if is_new => {
                self.over = item.order;
                self.ended(*reason)
            }
            // One of the past, told as the conversation is taken up again: its words are not the
            // next turn's.
            ItemBody::TurnEnd { .. } if tells_past_on_opening(self.provider) => {
                self.over = self.over.max(item.order);
                self.reply = None;
                self.is_unheard = std::mem::take(&mut self.was_broken_off) && self.is_on;
                Happened::Other
            }
            _ => Happened::Other,
        }
    }

    fn thinks(&mut self) -> Happened {
        self.steps.now().map_or(Happened::Other, Happened::Activity)
    }

    fn call(&mut self, id: &str, call: &ToolCall) -> Happened {
        if call.state == ToolState::Running {
            if self.calls.insert(id.to_owned(), ()).is_none() {
                let activity = match (&call.input, &call.target) {
                    (Some(input), _) => steps::call(&call.name, input),
                    (None, target) => (CrewActivityKind::Tool, target.clone()),
                };
                self.steps.began(id, activity);
            }
        } else {
            self.calls.remove(id);
            self.steps.ended(id);
        }
        self.thinks()
    }

    fn ended(&mut self, reason: TurnEndReason) -> Happened {
        self.is_unheard = false;
        self.steps.clear();
        self.calls.clear();
        let words = self.reply.take().map(|(_, words)| words);
        let words = words.unwrap_or_default();
        let failure = self.failure.take();
        let cut_short = self.cut_short.take();
        Happened::TurnEnded(match reason {
            TurnEndReason::Error => TurnEnded::Failed(failure.unwrap_or(Failure {
                words,
                ..Failure::default()
            })),
            TurnEndReason::Stopped => cut_short.map_or(TurnEnded::Stopped, TurnEnded::CutShort),
            TurnEndReason::Done | TurnEndReason::Unknown => TurnEnded::Done(words),
        })
    }

    fn card(&self, id: &str, card: &Card) -> Happened {
        if !card.is_waited_for() {
            return Happened::Answered(id.to_owned());
        }
        let asks = program(self.provider);
        let waits = |kind, text| Happened::Waits {
            card: id.to_owned(),
            kind,
            text,
        };
        match &card.ask {
            CardAsk::Question { questions, .. } => {
                let texts: Vec<&str> = questions
                    .iter()
                    .map(|question| question.text.trim())
                    .filter(|text| !text.is_empty())
                    .collect();
                let text = texts.join("\n");
                if asks_the_person(self.provider) {
                    return waits(CrewQuestionKind::Question, text);
                }
                // One answer goes to all of it: the options of several would be mixed up.
                let options = match &questions[..] {
                    [question] => question
                        .options
                        .iter()
                        .take(MAX_OPTIONS)
                        .map(|option| option.label.clone())
                        .collect(),
                    _ => Vec::new(),
                };
                Happened::Asked(Question {
                    card: id.to_owned(),
                    count: questions.len(),
                    text,
                    options,
                })
            }
            CardAsk::Permission { tool, subject, .. } => waits(
                CrewQuestionKind::Permission,
                format!(
                    "{asks} asks whether {tool} may run: {subject}. Answer it in the conversation."
                ),
            ),
            CardAsk::PlanReview { .. } => waits(
                CrewQuestionKind::Plan,
                format!("{asks} asks for its plan to be reviewed. Answer it in the conversation."),
            ),
            CardAsk::SubSession { .. } | CardAsk::Unknown => Happened::Other,
        }
    }
}

#[cfg(test)]
#[path = "turns_tests.rs"]
mod tests;
