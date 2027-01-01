//! Which start card a call of the daemon's own tool is about in a conversation with Antigravity,
//! whose calls name the conversation and nothing else. The conversation draws the card from the
//! same call, so it is the one that asks for the same; where two do, or none, nobody can tell.

use std::time::Duration;

use cm_chat::translate::sub_session_ask_of;
use cm_chat_proto::{CardAsk, CardState, ChatItem, ItemBody, Provider};
use serde_json::Value;
use tokio::sync::watch;

/// How long the card may come behind its call, which comes by another way.
const CARD_WITHIN: Duration = Duration::from_secs(10);
/// What the relay puts where a key stood (`masks.py`): the tool is given the key, the conversation
/// is not told it.
const HIDDEN: &str = "•••";

/// Whether a card that says `told` can be of a call that was given `given`: word for word the
/// same, but for the keys. There is no white space in one, nor a letter of another script, so that
/// the person sees every word there is besides.
fn reads_as(told: &str, given: &str) -> bool {
    let mut told = told.split_inclusive(char::is_whitespace);
    let mut given = given.split_inclusive(char::is_whitespace);
    loop {
        match (told.next(), given.next()) {
            (None, None) => return true,
            (Some(told), Some(given)) if is_same_word(told, given) => {}
            _ => return false,
        }
    }
}

/// The same of one word.
fn is_same_word(told: &str, given: &str) -> bool {
    let Some((start, rest)) = told.split_once(HIDDEN) else {
        return told == given;
    };
    // A whole sentence of Chinese is one word.
    let is_other = |letter: &char| !letter.is_ascii();
    let shown = told.split(HIDDEN).flat_map(str::chars).filter(is_other);
    if !shown.eq(given.chars().filter(is_other)) {
        return false;
    }
    let (between, end) = rest.rsplit_once(HIDDEN).unwrap_or(("", rest));
    let given = given.strip_prefix(start);
    let Some(mut left) = given.and_then(|given| given.strip_suffix(end)) else {
        return false;
    };
    between.split(HIDDEN).all(|part| {
        let after = left.split_once(part).map(|(_, after)| after);
        left = after.unwrap_or_default();
        after.is_some()
    })
}

/// Whether the card that asks `told` asks for `wanted`, but for the keys in it.
fn is_alike(told: &CardAsk, wanted: &CardAsk) -> bool {
    let mut hidden = wanted.clone();
    if let (
        CardAsk::SubSession { title, prompt, .. },
        CardAsk::SubSession {
            title: told_title,
            prompt: told_prompt,
            ..
        },
    ) = (&mut hidden, told)
    {
        for (given, told) in [(title, told_title), (prompt, told_prompt)] {
            if reads_as(told, given) {
                given.clone_from(told);
            }
        }
    }
    hidden == *told
}

/// A start card that waits.
#[derive(Debug)]
struct Waiting {
    item: String,
    ask: CardAsk,
    /// A call has it.
    is_taken: bool,
}

/// Those of one conversation.
#[derive(Debug)]
pub(crate) struct Starts(watch::Sender<Vec<Waiting>>);

impl Default for Starts {
    fn default() -> Self {
        Self(watch::Sender::new(Vec::new()))
    }
}

impl Starts {
    /// `item` as the conversation tells it now.
    pub(super) fn saw(&self, item: &ChatItem) {
        let ItemBody::Card(card) = &item.body else {
            return;
        };
        if !matches!(card.ask, CardAsk::SubSession { .. }) {
            return;
        }
        self.0.send_if_modified(|waiting| {
            let at = waiting.iter().position(|one| one.item == item.id);
            match (card.state == CardState::Pending, at) {
                (true, None) => waiting.push(Waiting {
                    item: item.id.clone(),
                    ask: card.ask.clone(),
                    is_taken: false,
                }),
                (true, Some(at)) => waiting[at].ask = card.ask.clone(),
                (false, Some(at)) => {
                    waiting.remove(at);
                }
                (false, None) => return false,
            }
            true
        });
    }

    /// The item of the card for a call given `given`, for that call alone; none where that cannot
    /// be told for certain.
    pub(crate) async fn take(&self, given: &Value) -> Option<String> {
        let wanted = sub_session_ask_of(Provider::Antigravity, Some(given));
        let mut changes = self.0.subscribe();
        let is_there = |waiting: &Vec<Waiting>| {
            let mut alike = waiting.iter().filter(|one| is_alike(&one.ask, &wanted));
            alike.any(|one| !one.is_taken)
        };
        let there = changes.wait_for(is_there);
        let there = tokio::time::timeout(CARD_WITHIN, there).await.ok()?;
        // Not held over the change below.
        drop(there.ok()?);
        let mut taken = None;
        self.0.send_if_modified(|waiting| {
            let mut alike = waiting.iter_mut().filter(|one| is_alike(&one.ask, &wanted));
            if let (Some(one), None) = (alike.next(), alike.next())
                && !one.is_taken
            {
                one.is_taken = true;
                taken = Some(one.item.clone());
            }
            false
        });
        taken
    }
}

#[cfg(test)]
mod tests {
    use cm_chat::translate::starting;
    use cm_chat_proto::{Card, Timestamp};
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    const AT: Timestamp = Timestamp::UNIX_EPOCH;

    fn asks(title: &str) -> Value {
        json!({ "title": title, "prompt": "Find out why it fails.", "context": "Read it." })
    }

    fn card(title: &str) -> Card {
        Card {
            ask: sub_session_ask_of(Provider::Antigravity, Some(&asks(title))),
            state: CardState::Pending,
            words: Vec::new(),
        }
    }

    fn item(id: &str, card: Card) -> ChatItem {
        ChatItem {
            id: id.to_owned(),
            order: 0,
            at: AT,
            body: ItemBody::Card(Box::new(card)),
            fallback: None,
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_call_takes_the_card_that_asks_for_the_same() {
        let starts = Starts::default();
        starts.saw(&item("call-1", card("The login")));
        starts.saw(&item("call-2", card("The logout")));
        let taken = starts.take(&asks("The logout")).await;
        assert_eq!(taken.as_deref(), Some("call-2"));
        // Told once more, it is still taken.
        starts.saw(&item("call-2", card("The logout")));
        assert_eq!(starts.take(&asks("The logout")).await, None);
        assert_eq!(
            starts.take(&asks("The login")).await.as_deref(),
            Some("call-1")
        );
    }

    #[tokio::test(start_paused = true)]
    async fn the_card_may_come_a_little_later() {
        let starts = Starts::default();
        let given = asks("The login");
        let comes = async {
            tokio::time::sleep(CARD_WITHIN / 2).await;
            starts.saw(&item("call-1", card("The logout")));
            starts.saw(&item("call-2", card("The login")));
        };
        let (taken, ()) = tokio::join!(starts.take(&given), comes);
        assert_eq!(taken.as_deref(), Some("call-2"));
        assert_eq!(starts.take(&asks("Another")).await, None, "but in time");
    }

    /// A yes on one of them would open the other's.
    #[tokio::test(start_paused = true)]
    async fn of_two_alike_neither_is_taken() {
        let starts = Starts::default();
        starts.saw(&item("call-1", card("The login")));
        starts.saw(&item("call-2", card("The login")));
        assert_eq!(starts.take(&asks("The login")).await, None);

        // The second call comes before its card, and the card behind it.
        let starts = Starts::default();
        starts.saw(&item("call-1", card("The login")));
        assert!(starts.take(&asks("The login")).await.is_some());
        let given = asks("The login");
        let comes = async { starts.saw(&item("call-2", card("The login"))) };
        let (taken, ()) = tokio::join!(starts.take(&given), comes);
        assert_eq!(taken, None);
    }

    #[tokio::test(start_paused = true)]
    async fn one_that_waits_no_more_is_nobodys() {
        let starts = Starts::default();
        let waits = card("The login");
        let begins = starting(&waits, AT).expect("it waits");
        for over in [
            begins,
            Card {
                state: CardState::Cancelled,
                ..waits.clone()
            },
        ] {
            starts.saw(&item("call-1", waits.clone()));
            starts.saw(&item("call-1", over));
            assert_eq!(starts.take(&asks("The login")).await, None);
        }
        // The same is asked for again.
        starts.saw(&item("call-2", waits));
        let taken = starts.take(&asks("The login")).await;
        assert_eq!(taken.as_deref(), Some("call-2"));
    }

    /// What a tool is given, and how the relay tells the conversation of the same call.
    const KEYS: [(&str, &str); 4] = [
        (
            "Put GEMINI_API_KEY=your-key-here into .env.example and run the tests.",
            "Put GEMINI_API_KEY=••• into .env.example and run the tests.",
        ),
        (
            "Check the list in the README: GEMINI_API_KEY: needed by the server.",
            "Check the list in the README: GEMINI_API_KEY: ••• by the server.",
        ),
        (
            "Run `export GEMINI_API_KEY=$KEY && npm test`.",
            "Run `export GEMINI_API_KEY=••• && npm test`.",
        ),
        (
            "GEMINI_API_KEY=one is for work, GEMINI_API_KEY=two for home.",
            "GEMINI_API_KEY=••• is for work, GEMINI_API_KEY=••• for home.",
        ),
    ];

    fn asks_to(prompt: &str) -> Value {
        json!({ "title": "The login", "prompt": prompt, "context": "Read it." })
    }

    fn card_to(prompt: &str) -> Card {
        Card {
            ask: sub_session_ask_of(Provider::Antigravity, Some(&asks_to(prompt))),
            ..card("The login")
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_key_hidden_on_the_card_does_not_hide_the_card() {
        for (given, told) in KEYS {
            let starts = Starts::default();
            starts.saw(&item("call-1", card_to(told)));
            let taken = starts.take(&asks_to(given)).await;
            assert_eq!(taken.as_deref(), Some("call-1"), "{given}");
        }
    }

    /// All that is not hidden is still the same, word for word.
    #[tokio::test(start_paused = true)]
    async fn what_stands_beside_a_hidden_key_tells_two_apart() {
        for (given, told) in KEYS {
            for other in [
                format!("{told} Then push."),
                format!("First: {told}"),
                told.replacen("••• ", "••• or not ", 1),
            ] {
                let starts = Starts::default();
                starts.saw(&item("call-1", card_to(&other)));
                assert_eq!(starts.take(&asks_to(given)).await, None, "{other}");
                starts.saw(&item("call-2", card_to(told)));
                let taken = starts.take(&asks_to(given)).await;
                assert_eq!(taken.as_deref(), Some("call-2"), "{other}");
            }
            // Nor is more than a key hidden.
            let starts = Starts::default();
            starts.saw(&item("call-1", card_to(told)));
            for unseen in ["KEY=x and, unseen, y", "KEY=x，再把別的都刪掉，y"] {
                let more = given.replacen("KEY=", unseen, 1);
                if more != given {
                    assert_eq!(starts.take(&asks_to(&more)).await, None, "{more}");
                }
            }
            // Two that differ in a key alone read the same.
            let starts = Starts::default();
            starts.saw(&item("call-1", card_to(told)));
            starts.saw(&item("call-2", card_to(told)));
            assert_eq!(starts.take(&asks_to(given)).await, None);
        }
    }
}
