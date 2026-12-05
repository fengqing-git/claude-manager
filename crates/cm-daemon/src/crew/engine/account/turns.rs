//! What a conversation's events say of its turn: the calls under way, the last words, how it
//! ended, and what it asks.

use std::collections::HashMap;

use cm_proto::chat::{
    Card, CardAsk, CardState, ChatEventBody, ChatItem, ItemBody, ToolCall, ToolState,
    TurnEndReason, notice,
};
use cm_proto::{CrewActivityKind, CrewQuestionKind};

use super::super::steps::{self, Activity, Steps};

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
    /// It waits for an approval or a plan's review, which only the person gives, in the app.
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
    /// With what Claude Code said.
    Failed(String),
    /// Stopped by someone.
    Stopped,
}

#[derive(Default)]
pub(super) struct Turns {
    pub(super) steps: Steps,
    /// The reply being written, or written last.
    reply: Option<(String, String)>,
    error: Option<String>,
    /// Calls by their item, to know when one ends.
    calls: HashMap<String, ()>,
}

impl Turns {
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
            ItemBody::Assistant { text, .. } => {
                self.reply = Some((item.id.clone(), text.clone()));
                self.thinks()
            }
            ItemBody::Thinking { .. } => self.thinks(),
            ItemBody::Tool(call) => self.call(&item.id, call),
            ItemBody::Card(card) => card_asks(&item.id, card),
            ItemBody::Notice { code, params } if code == notice::TURN_ERROR && is_new => {
                self.error = params.get(notice::DETAIL).cloned();
                Happened::Other
            }
            ItemBody::TurnEnd { reason, .. } if is_new => self.ended(*reason),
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
        self.steps.clear();
        self.calls.clear();
        let words = self.reply.take().map(|(_, words)| words);
        let error = self.error.take();
        Happened::TurnEnded(match reason {
            TurnEndReason::Error => TurnEnded::Failed(error.or(words).unwrap_or_default()),
            TurnEndReason::Stopped => TurnEnded::Stopped,
            TurnEndReason::Done | TurnEndReason::Unknown => {
                TurnEnded::Done(words.unwrap_or_default())
            }
        })
    }
}

fn card_asks(id: &str, card: &Card) -> Happened {
    if card.state != CardState::Pending {
        return Happened::Answered(id.to_owned());
    }
    match &card.ask {
        CardAsk::Question { questions } => {
            let texts: Vec<&str> = questions
                .iter()
                .map(|question| question.text.trim())
                .filter(|text| !text.is_empty())
                .collect();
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
                text: texts.join("\n"),
                options,
            })
        }
        CardAsk::Permission { tool, subject, .. } => Happened::Waits {
            card: id.to_owned(),
            kind: CrewQuestionKind::Permission,
            text: format!(
                "Claude Code asks whether {tool} may run: {subject}. Answer it in the conversation."
            ),
        },
        CardAsk::PlanReview { .. } => Happened::Waits {
            card: id.to_owned(),
            kind: CrewQuestionKind::Plan,
            text: "Claude Code asks for its plan to be reviewed. Answer it in the conversation."
                .into(),
        },
        CardAsk::SubSession { .. } | CardAsk::Unknown => Happened::Other,
    }
}
