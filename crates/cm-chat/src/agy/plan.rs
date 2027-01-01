//! A plan the model came to, as the card that asks whether to carry it out. `agy` asks nobody: the
//! model writes the plan into a file among `agy`'s own, says that it wants to hear of it, and its
//! turn ends as any other. A yes is a message.

use std::collections::BTreeMap;

use cm_chat_proto::limits::bound_text;
use cm_chat_proto::{
    Card, CardAnswer, CardAsk, CardState, ItemBody, PermissionModeId, PlanDecision, Timestamp,
    ViewerKind, notice,
};
use serde_json::Value;

use super::wire::{list, text};
use crate::conversation::BlockKind;
use crate::conversation::items::Entry;

/// What the model is told of a yes: it is to begin only once the person said so in words.
pub(crate) const YES: &str = "I approve the plan. Implement it.";

/// What a yes reads as for a viewer that does not know its code.
const YES_WORDS: &str = "照这份计划做";

/// The modes the work may go on in. That nobody is asked at all is chosen for itself, never along
/// with a plan.
pub(crate) const THEN: [PermissionModeId; 2] =
    [PermissionModeId::AcceptEdits, PermissionModeId::Default];

/// `agy` sets this before every message in its mode for plans, but for one that begins with a
/// command of its own. It may be typed as well, and is told with the message in the past.
const PLAN: &str = "/plan";

/// Where the model's own files of a conversation are: plans, lists, what it did.
const FOLDER: &str = "/antigravity-cli/brain/";
const ID: &str = "plan-";

/// The row of the plan that the turn of the message `said` came to.
pub(crate) fn row_id(said: &str) -> String {
    format!("{ID}{said}")
}

/// Whether `path` is of `agy`'s own files, and none of the person's.
pub(crate) fn is_own_file(path: &str) -> bool {
    path.contains(FOLDER)
}

/// What a message says without the `/plan` before it; none where there is no such word.
pub(crate) fn behind_plan(words: &str) -> Option<&str> {
    let rest = words.trim_start().strip_prefix(PLAN)?;
    let is_word = rest.is_empty() || rest.starts_with(char::is_whitespace);
    is_word.then(|| rest.trim_start())
}

/// A file of `agy`'s own as a call left it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Change {
    path: String,
    /// All of it: `agy` tells that with every change.
    words: String,
    /// The model wants to hear of it, or not; none where it did not say.
    asks: Option<bool>,
}

impl Change {
    /// By what is told of a call that went through.
    pub(crate) fn read(told: &Value) -> Option<Self> {
        if text(told, "status") != Some("completed") {
            return None;
        }
        let mut parts = list(told, "content").iter();
        let file = parts.find(|part| text(part, "type") == Some("diff"))?;
        let path = text(file, "path").filter(|path| is_own_file(path))?;
        let args = told.get("rawInput").or_else(|| told.get("args"));
        let about = args.and_then(|args| args.get("ArtifactMetadata"));
        let asks = about.and_then(|about| about.get("RequestFeedback"));
        Some(Self {
            path: path.to_owned(),
            words: text(file, "newText").unwrap_or_default().to_owned(),
            asks: asks.and_then(Value::as_bool),
        })
    }

    pub(crate) fn bytes(&self) -> usize {
        self.path.len() + self.words.len()
    }
}

/// The plan a conversation works on.
#[derive(Debug, Default)]
pub(crate) struct Draft {
    /// The turn is one for plans.
    is_planning: bool,
    /// The file the model wrote the last one to.
    path: Option<String>,
    /// What that says, where the turn changed it.
    words: Option<String>,
}

impl Draft {
    /// A message begins a turn.
    pub(crate) fn begin(&mut self, is_planning: bool) {
        self.is_planning = is_planning;
        self.words = None;
    }

    pub(crate) fn note(&mut self, change: &Change) {
        let is_same = self.path.as_deref() == Some(change.path.as_str());
        if change.asks.unwrap_or(is_same) {
            self.path = Some(change.path.clone());
            self.words = Some(change.words.clone());
        } else if is_same {
            self.words = None;
        }
    }

    /// The turn is over: the plan it came to.
    pub(crate) fn take(&mut self) -> Option<String> {
        let words = self.words.take().filter(|_| self.is_planning)?;
        (!words.trim().is_empty()).then_some(words)
    }

    pub(crate) fn bytes(&self) -> usize {
        let held = [&self.path, &self.words];
        held.into_iter().flatten().map(String::len).sum()
    }
}

/// Whether `words` are a yes, whoever sent them.
pub(crate) fn is_yes(words: &str) -> bool {
    words.trim() == YES
}

/// What a yes shows as.
pub(crate) fn yes() -> ItemBody {
    ItemBody::Notice {
        code: notice::PLAN_GO_AHEAD.to_owned(),
        params: BTreeMap::new(),
    }
}

pub(crate) fn is_go_ahead(body: &ItemBody) -> bool {
    matches!(body, ItemBody::Notice { code, .. } if code == notice::PLAN_GO_AHEAD)
}

/// Makes the row of a message whole that is a yes: plain words for a viewer that does not know
/// it, and that it begins a turn. Any other stays as it is.
pub(crate) fn finish_yes(entry: &mut Entry) {
    if !is_go_ahead(&entry.item.body) {
        return;
    }
    entry.item.fallback = Some(YES_WORDS.to_owned());
    if let (ItemBody::Notice { params, .. }, Some(reference)) =
        (&mut entry.item.body, &entry.reference)
    {
        params.insert(notice::REF.to_owned(), reference.clone());
    }
}

/// A plan as it was said.
pub(crate) fn said(words: &str) -> (ItemBody, Option<String>) {
    let (in_item, in_full) = BlockKind::Text.limits();
    let bounded = bound_text(words, in_item, in_full);
    let full = bounded.total.map(|_| words.to_owned());
    let body = ItemBody::Assistant {
        text: bounded.text,
        text_total: bounded.total,
        is_streaming: false,
    };
    (body, full)
}

/// The row of a plan as the card that asks about it; none of a row that is no plan.
pub(crate) fn card_of(row: &ItemBody, state: CardState) -> Option<ItemBody> {
    let ask = match row {
        ItemBody::Assistant {
            text, text_total, ..
        } => CardAsk::PlanReview {
            plan: text.clone(),
            plan_total: *text_total,
            then: THEN.to_vec(),
        },
        ItemBody::Card(card) if matches!(card.ask, CardAsk::PlanReview { .. }) => card.ask.clone(),
        _ => return None,
    };
    let words = Vec::new();
    Some(ItemBody::Card(Box::new(Card { ask, state, words })))
}

/// The plan of a card that waits, as it was said; none of anything else.
pub(crate) fn words_of(row: &ItemBody) -> Option<ItemBody> {
    let ItemBody::Card(card) = row else {
        return None;
    };
    match &card.ask {
        CardAsk::PlanReview {
            plan, plan_total, ..
        } if card.state == CardState::Pending => Some(ItemBody::Assistant {
            text: plan.clone(),
            text_total: *plan_total,
            is_streaming: false,
        }),
        _ => None,
    }
}

/// How a plan stands that a message said yes to: nobody tells who sent it, or in which mode the
/// work went on.
pub(crate) fn approved(at: Timestamp) -> CardState {
    CardState::Answered {
        answer: CardAnswer::Plan {
            decision: PlanDecision::Approve {
                then: PermissionModeId::Unknown,
            },
        },
        by: ViewerKind::Unknown,
        at,
        viewer: None,
        label: None,
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    const OWN: &str = "/home/me/.gemini/antigravity-cli/brain/1/plan.md";

    fn change(path: &str, words: &str, asks: Option<bool>) -> Option<Change> {
        let about = asks.map_or(json!({}), |asks| json!({ "RequestFeedback": asks }));
        Change::read(&json!({
            "toolCallId": "c1",
            "status": "completed",
            "rawInput": { "Path": path, "ArtifactMetadata": about },
            "content": [{ "type": "diff", "path": path, "newText": words }],
        }))
    }

    fn noted(draft: &mut Draft, words: &str, asks: Option<bool>) {
        draft.note(&change(OWN, words, asks).expect("a change"));
    }

    #[test]
    fn only_a_file_of_its_own_can_be_a_plan() {
        assert!(change(OWN, "# Do it", Some(true)).is_some());
        assert_eq!(change("/home/me/work/plan.md", "# Do it", Some(true)), None);
        let open = json!({ "status": "in_progress", "rawInput": { "Path": OWN } });
        assert_eq!(Change::read(&open), None);
    }

    #[test]
    fn a_turn_comes_to_the_last_that_the_model_wants_to_hear_of() {
        let mut draft = Draft::default();
        draft.begin(true);
        noted(&mut draft, "- [ ] a list", None);
        assert_eq!(draft.take(), None, "nobody was to look at it");
        noted(&mut draft, "# One", Some(true));
        noted(&mut draft, "# Two", None);
        assert_eq!(draft.take(), Some("# Two".to_owned()), "a change of it");
        assert_eq!(draft.take(), None);
        noted(&mut draft, "# Done", Some(false));
        assert_eq!(draft.take(), None);
        noted(&mut draft, " \n", Some(true));
        assert_eq!(draft.take(), None);
        draft.begin(false);
        noted(&mut draft, "# Three", Some(true));
        assert_eq!(draft.take(), None, "it works already");
    }

    #[test]
    fn the_word_before_a_message() {
        assert_eq!(behind_plan("/plan look\nhere"), Some("look\nhere"));
        assert_eq!(behind_plan("/plan"), Some(""));
        assert_eq!(behind_plan("/planner look"), None);
        assert_eq!(behind_plan("see /plan"), None);
    }

    #[test]
    fn the_card_of_a_plan_gives_its_words_back_while_it_waits() {
        let (words, full) = said("# Do it");
        assert_eq!(full, None);
        let card = card_of(&words, CardState::Pending).expect("a card");
        assert_eq!(words_of(&card), Some(words.clone()));
        let answered = card_of(&card, approved(Timestamp::UNIX_EPOCH)).expect("a card");
        assert_eq!(words_of(&answered), None, "it stays what it is");
        assert_eq!(words_of(&words), None);
        assert_eq!(card_of(&yes(), CardState::Pending), None);
    }
}
