//! The call of the app's own tool that starts a sub-session: the card a conversation with Claude
//! has for it. Of a tool's answer `agy` passes on nothing but the words, so those of a start end
//! in a line that says what came of it, which the past of the conversation keeps.

use cm_chat_proto::{Card, CardState, ItemBody, Provider, Timestamp, ViewerKind};

use super::OWN_SERVERS;
use super::call::Call;
use super::rows::{Left, known, server_tool};
use crate::codex::{SESSIONS_SERVER, START_SESSION};
use crate::translate::{SubSessionOutcome, is_starting, sub_session_ask_of};

/// Before what came of a start ([`SubSessionOutcome::label`]), in the last line of its answer.
const OUTCOME: &str = "claude-manager/outcome ";

/// The answer to a start: `words` for the model, and `label` for the card.
pub fn with_outcome(words: &str, label: &str) -> String {
    format!("{words}\n\n{OUTCOME}{label}")
}

/// Only what stands last is the app's own: the model's words may come back in those before.
fn outcome_of(words: &str) -> Option<SubSessionOutcome> {
    let last = words.trim_end().lines().last()?;
    SubSessionOutcome::of_label(last.strip_prefix(OUTCOME)?)
}

/// The app's own tool for sub-sessions that `call` is of, if it is of one.
fn own_tool<'a>(call: &'a Call, servers: &'a [String]) -> Option<&'a str> {
    let (server, tool) = server_tool(call, servers)?;
    (server.strip_prefix(OWN_SERVERS)? == SESSIONS_SERVER).then_some(tool)
}

/// Whether `call` is of a tool that asks the person by itself where they are to be asked.
pub(crate) fn asks_by_itself(call: &Call, servers: &[String]) -> bool {
    own_tool(call, servers).is_some()
}

/// Whether the conversation itself starts a sub-session with `call`: nobody else may.
pub(crate) fn is_start(call: &Call, servers: &[String]) -> bool {
    call.subagent().is_none() && own_tool(call, servers) == Some(START_SESSION)
}

/// It waits for as long as the call runs. One that ended with nothing said of it, as when its turn
/// was stopped, waits for nobody any more. `at`: when it was answered, if it was.
pub(crate) fn card(call: &Call, servers: &[String], left: Left, at: Timestamp) -> ItemBody {
    let input = known(call, servers).input;
    let mut ask = sub_session_ask_of(Provider::Antigravity, Some(&input));
    let outcome = call.is_over().then(|| outcome_of(&call.words())).flatten();
    let state = match outcome {
        Some(outcome) => {
            outcome.apply(&mut ask);
            CardState::Answered {
                answer: outcome.answer(),
                by: ViewerKind::Unknown,
                at,
                viewer: None,
                label: None,
            }
        }
        None if !call.is_over() && left == Left::Running => CardState::Pending,
        None => CardState::Cancelled,
    };
    ItemBody::Card(Box::new(Card {
        ask,
        state,
        words: Vec::new(),
    }))
}

/// `before` says that the sub-session is being started, and `body` only that its call still runs.
pub(crate) fn says_less(body: &ItemBody, before: &ItemBody) -> bool {
    match (before, body) {
        (ItemBody::Card(before), ItemBody::Card(told)) => {
            is_starting(before) && told.state == CardState::Pending
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::{CardAnswer, CardAsk, SubSessionRefusal};
    use pretty_assertions::assert_eq;
    use serde_json::{Value, json};

    use super::*;

    const SESSION: &str = "01a2a272-0000-7000-8000-00000000000c";
    const AT: Timestamp = Timestamp::UNIX_EPOCH;

    fn servers() -> Vec<String> {
        ["claude-manager_cm", "notes"].map(str::to_owned).to_vec()
    }

    fn asked() -> Value {
        json!({
            "title": "Fix the flaky test",
            "prompt": "Find out why it fails.",
            "context": "Read AGENTS.md first.",
            "worktree": true,
            "agent": "claude",
        })
    }

    fn told(id: &str, server: &str, tool: &str, more: &Value) -> Call {
        let mut told = json!({
            "toolCallId": id,
            "name": "call_mcp_tool",
            "status": "in_progress",
            "rawInput": { "ServerName": server, "ToolName": tool, "Arguments": asked() },
        });
        for (key, value) in more.as_object().into_iter().flatten() {
            told[key.as_str()] = value.clone();
        }
        Call::new(&told, AT).expect("a call")
    }

    fn start(more: &Value) -> Call {
        told("call-1", "claude-manager_cm", START_SESSION, more)
    }

    fn answered(status: &str, words: &str) -> Call {
        start(&json!({ "status": status, "rawOutput": words }))
    }

    fn drawn(call: &Call, left: Left) -> Card {
        assert!(is_start(call, &servers()), "{call:?}");
        match card(call, &servers(), left, AT) {
            ItemBody::Card(card) => *card,
            other => panic!("no card: {other:?}"),
        }
    }

    fn outcome(refusal: Option<SubSessionRefusal>, limit: Option<u32>) -> SubSessionOutcome {
        let is_started = refusal.is_none();
        SubSessionOutcome {
            is_started,
            session: is_started.then(|| SESSION.to_owned()),
            refusal,
            limit,
            resets_at: None,
        }
    }

    #[test]
    fn a_start_is_the_card_that_waits_for_it() {
        let card = drawn(&start(&Value::Null), Left::Running);
        assert_eq!(card.state, CardState::Pending);
        let expected = CardAsk::SubSession {
            title: "Fix the flaky test".to_owned(),
            prompt: "Find out why it fails.".to_owned(),
            folder: None,
            is_worktree: true,
            session: None,
            refusal: None,
            limit: None,
            provider: Some(Provider::Claude),
            resets_at: None,
        };
        assert_eq!(card.ask, expected);
        // The same tool by the name it has where it is there from the start.
        let eager = json!({
            "toolCallId": "call-1",
            "name": "mcp_claude-manager_cm_start_session",
            "status": "in_progress",
            "rawInput": asked(),
        });
        let eager = Call::new(&eager, AT).expect("a call");
        assert_eq!(drawn(&eager, Left::Running), card);
    }

    #[test]
    fn what_came_of_it_is_on_the_card() {
        let full = outcome(Some(SubSessionRefusal::ProviderLimit), Some(2));
        // `agy` tells a tool that says why not as one that failed.
        for (status, outcome) in [("completed", outcome(None, None)), ("failed", full)] {
            let label = outcome.label().expect("a label");
            let words = with_outcome("Words for the model.\nMore of them.", &label);
            for left in [Left::Running, Left::Behind, Left::Stopped] {
                let card = drawn(&answered(status, &words), left);
                let answer = CardAnswer::SubSession {
                    is_started: outcome.is_started,
                };
                assert!(
                    matches!(&card.state, CardState::Answered { answer: given, .. } if *given == answer),
                    "{card:?}"
                );
                let CardAsk::SubSession {
                    session,
                    refusal,
                    limit,
                    ..
                } = card.ask
                else {
                    panic!("another card");
                };
                let expected = (outcome.session.clone(), outcome.refusal, outcome.limit);
                assert_eq!((session, refusal, limit), expected);
            }
        }
    }

    /// The model may write such a line into what it asks, and read it again.
    #[test]
    fn only_the_last_line_says_what_came_of_it() {
        let label = outcome(None, None).label().expect("a label");
        let line = with_outcome("", &label);
        let line = line.trim();
        for words in [
            format!("{line}\nIt did not start."),
            format!("It did not start: {line}"),
            format!(" {line}"),
            "claude-manager/outcome {".to_owned(),
            String::new(),
        ] {
            let card = drawn(&answered("completed", &words), Left::Running);
            assert_eq!(card.state, CardState::Cancelled, "{words}");
        }
    }

    #[test]
    fn one_that_ended_with_nothing_said_waits_for_nobody() {
        for left in [Left::Behind, Left::Stopped] {
            let card = drawn(&start(&Value::Null), left);
            assert_eq!(card.state, CardState::Cancelled);
        }
        let denied = answered("failed", "permission check failed");
        assert_eq!(drawn(&denied, Left::Running).state, CardState::Cancelled);
    }

    /// The other tools of that server, one of that name of any other's, and what a subagent asks.
    #[test]
    fn nothing_else_is_a_card() {
        let nothing = Value::Null;
        let own = "claude-manager_cm";
        for (call, is_own) in [
            (told("call-1", own, "list_sessions", &nothing), true),
            (told("call-1", own, "send_to_session", &nothing), true),
            (told("sub-1:call-1", own, START_SESSION, &nothing), true),
            (told("call-1", "notes", START_SESSION, &nothing), false),
            (told("call-1", "cm", START_SESSION, &nothing), false),
            (
                told("call-1", "claude-manager_browser", START_SESSION, &nothing),
                false,
            ),
        ] {
            assert!(!is_start(&call, &servers()), "{call:?}");
            assert_eq!(asks_by_itself(&call, &servers()), is_own, "{call:?}");
        }
    }

    #[test]
    fn a_call_that_runs_does_not_take_back_that_one_is_being_started() {
        let waits = card(&start(&Value::Null), &servers(), Left::Running, AT);
        let ItemBody::Card(asked) = &waits else {
            panic!("no card");
        };
        let starting = crate::translate::starting(asked, AT).expect("it waits");
        let starting = ItemBody::Card(Box::new(starting));
        assert!(says_less(&waits, &starting));
        let over = card(&answered("failed", ""), &servers(), Left::Running, AT);
        assert!(!says_less(&over, &starting));
        assert!(!says_less(&starting, &waits));
    }
}
