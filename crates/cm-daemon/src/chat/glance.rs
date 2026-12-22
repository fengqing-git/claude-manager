//! What the app's own notice window says of a live conversation (`crate::desk_notices`): what
//! waits in it and how its last turn ended, in one look. In process only, and not redacted.

use std::collections::HashSet;

use cm_proto::ApiError;
use cm_proto::chat::{
    CardState, ChatControls, ChatItem, ChatOpened, ChatRef, ChatStatus, ItemBody, OpenChat, notice,
};

use super::current::{WaitingCard, waiting_cards};
use super::last_line::last_lines;
use super::service::{ChatService, gone};

/// Lines of the end of a reply.
const LINES: usize = cm_proto::MAX_DESK_NOTICE_REPLY_LINES;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Glance {
    /// The conversation it is now: after a `/clear` or a fork's naming, the one that goes on.
    pub(crate) chat: ChatRef,
    pub(crate) status: ChatStatus,
    pub(crate) controls: ChatControls,
    /// Cards waiting for an answer, in the order they came.
    pub(crate) cards: Vec<WaitingCard>,
    /// The cards among its newest items that were answered, wherever that was.
    pub(crate) answered: HashSet<String>,
    /// The end of Claude's newest words, plain.
    pub(crate) last_lines: Option<String>,
    /// What Claude Code said of the last turn, when that failed.
    pub(crate) failure: Option<String>,
}

impl ChatService {
    pub(crate) async fn glance(&self, chat: &ChatRef) -> Result<Glance, ApiError> {
        let chat = self.resolve(chat);
        let live = self.live(&chat)?;
        let request = OpenChat {
            chat,
            epoch: None,
            after: None,
        };
        let opened = live.runner.open(request).await.map_err(gone)?;
        let ChatOpened::Snapshot(snapshot) = opened.opened else {
            return Err(ApiError::internal("the conversation gave no snapshot"));
        };
        Ok(Glance {
            cards: waiting_cards(&snapshot.items),
            answered: answered_cards(&snapshot.items),
            last_lines: last_lines(&snapshot.items, LINES),
            failure: failure(&snapshot.items),
            chat: snapshot.chat,
            status: snapshot.status,
            controls: snapshot.controls,
        })
    }
}

fn answered_cards(items: &[ChatItem]) -> HashSet<String> {
    items
        .iter()
        .filter(|item| match &item.body {
            ItemBody::Card(card) => matches!(
                card.state,
                CardState::Answered { .. } | CardState::Settled { .. }
            ),
            _ => false,
        })
        .map(|item| item.id.clone())
        .collect()
}

/// The CLI's words for the error that ended the newest turn.
fn failure(items: &[ChatItem]) -> Option<String> {
    items
        .iter()
        .rev()
        .take_while(|item| !matches!(item.body, ItemBody::User { .. }))
        .find_map(|item| match &item.body {
            ItemBody::Notice { code, params } if code == notice::TURN_ERROR => {
                params.get(notice::DETAIL).cloned()
            }
            _ => None,
        })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn item(id: &str, body: serde_json::Value) -> ChatItem {
        serde_json::from_value(json!({
            "id": id, "order": 1, "at": "2026-12-22T08:00:00Z", "body": body,
        }))
        .unwrap()
    }

    fn said(id: &str, text: &str) -> ChatItem {
        item(id, json!({"kind": "assistant", "text": text}))
    }

    fn failed(id: &str, detail: &str) -> ChatItem {
        item(
            id,
            json!({"kind": "notice", "code": "turn_error", "params": {"detail": detail}}),
        )
    }

    #[test]
    fn a_reply_ends_in_its_last_three_lines() {
        let items = [
            said("a", "Before."),
            said(
                "b",
                "# Done\n\n- **One** thing\n\n---\n- Two\n\n```\n```\nThree.",
            ),
            failed("n", "x"),
        ];
        assert_eq!(
            last_lines(&items, LINES).as_deref(),
            Some("One thing\nTwo\nThree.")
        );
        assert_eq!(last_lines(&items[..1], LINES).as_deref(), Some("Before."));
        assert_eq!(last_lines(&[], LINES), None);
    }

    #[test]
    fn only_the_newest_turn_s_error_counts() {
        let asked = item("u", json!({"kind": "user", "text": "Again"}));
        let old = failed("n", "API Error: 500");
        assert_eq!(
            failure(&[said("a", "Hm."), old.clone()]).as_deref(),
            Some("API Error: 500")
        );
        assert_eq!(failure(&[old, asked, said("b", "Done.")]), None);
    }

    #[test]
    fn answered_cards_are_told_from_those_that_went() {
        let card = |id: &str, state: serde_json::Value| {
            item(
                id,
                json!({"kind": "card", "ask": {"kind": "question", "questions": []}, "state": state}),
            )
        };
        let items = [
            card("waiting", json!({"state": "pending"})),
            card("gone", json!({"state": "cancelled"})),
            card(
                "answered",
                json!({
                    "state": "answered",
                    "answer": {"kind": "question", "answers": []},
                    "by": "desktop",
                    "at": "2026-12-22T08:00:00Z",
                }),
            ),
        ];
        assert_eq!(
            answered_cards(&items),
            HashSet::from(["answered".to_owned()])
        );
        assert_eq!(waiting_cards(&items).len(), 1);
    }
}
