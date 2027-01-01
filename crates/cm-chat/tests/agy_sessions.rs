//! A conversation with `agy` starts a sub-session: the call of the app's own tool is the card the
//! person answers, `agy` asks nobody besides, and what came of it is there again later.

mod agy_support;

use agy_support::{Lab, Player, Program, Sample, Talk, at, config};
use cm_chat::agy::{AgyInput, AgyStart, with_outcome};
use cm_chat::conversation::{OwnCard, PersonMessages};
use cm_chat::translate::{SubSessionOutcome, is_starting, starting};
use cm_chat_proto::{
    Card, CardAnswer, CardAsk, CardState, ConversationState, ItemBody, PermissionModeId, Provider,
    SubSessionRefusal,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

const SERVER: &str = "claude-manager_cm";
const SESSION: &str = "1f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const START: &str = "call-1";

fn lab_in(mode: Option<PermissionModeId>) -> Lab {
    let mut config = config(AgyStart::New);
    config.person = PersonMessages::AfterTurn;
    config.eager_servers = vec![SERVER.to_owned(), "notes".to_owned()];
    config.mode = mode;
    let lab = Lab {
        talk: Talk::new(config),
        agy: Program::default(),
    };
    lab.with(|talk| talk)
}

fn asks_of(server: &str, tool: &str) -> Value {
    json!({
        "ServerName": server,
        "ToolName": tool,
        "Arguments": {
            "title": "Fix the login",
            "prompt": "Find out why it fails.",
            "context": "Read AGENTS.md first.",
            "agent": "codex",
        },
    })
}

fn asking() -> Lab {
    let mut lab = lab_in(None);
    lab.send("Split it off.");
    let args = asks_of(SERVER, "start_session");
    lab.agy.calls_tool(&mut lab.talk, &args);
    lab
}

fn card(lab: &mut Lab) -> Card {
    let mut items = lab.talk.everything().into_iter();
    match items.find(|item| item.id == START).expect("its row").body {
        ItemBody::Card(card) => *card,
        other => panic!("no card: {other:?}"),
    }
}

fn is_being_started(lab: &mut Lab) {
    let id = START.to_owned();
    let card = starting(&card(lab), at(0)).expect("it waits");
    lab.talk.input(AgyInput::OwnCard(OwnCard { id, card }));
}

fn outcome(refusal: Option<SubSessionRefusal>) -> SubSessionOutcome {
    let is_started = refusal.is_none();
    SubSessionOutcome {
        is_started,
        session: is_started.then(|| SESSION.to_owned()),
        refusal,
        limit: None,
        resets_at: None,
    }
}

fn answers(lab: &mut Lab, outcome: &SubSessionOutcome) {
    let words = with_outcome("Words for the model.", &outcome.label().expect("a label"));
    lab.agy.tool_is_done(&mut lab.talk, &words);
}

#[test]
fn the_card_waits_as_long_as_the_call() {
    let mut lab = asking();
    let asked = card(&mut lab);
    assert_eq!(asked.state, CardState::Pending);
    let CardAsk::SubSession {
        title,
        prompt,
        provider,
        ..
    } = &asked.ask
    else {
        panic!("another card: {asked:?}");
    };
    assert_eq!(title, "Fix the login");
    assert_eq!(prompt, "Find out why it fails.");
    assert_eq!(*provider, Some(Provider::Codex));
    assert_eq!(lab.talk.waiting_cards(), [START]);
    // The person is away.
    lab.talk.advance(3_600_000);
    assert_eq!(card(&mut lab).state, CardState::Pending);
    assert_eq!(lab.talk.state(), ConversationState::Replying);
}

#[test]
fn what_came_of_it_stands_on_the_card_now_and_later() {
    for refusal in [None, Some(SubSessionRefusal::Suspended)] {
        let mut lab = asking();
        is_being_started(&mut lab);
        assert!(is_starting(&card(&mut lab)));
        // It says once more that it runs.
        let args = asks_of(SERVER, "start_session");
        lab.talk.call(START, "call_mcp_tool", &args, "in_progress");
        assert!(is_starting(&card(&mut lab)), "that says nothing new");

        let came = outcome(refusal);
        answers(&mut lab, &came);
        lab.reply("I told you.");
        for is_later in [false, true] {
            if is_later {
                lab = lab.taken_up();
            }
            let card = card(&mut lab);
            assert!(!is_starting(&card), "{card:?}");
            let CardAsk::SubSession {
                title,
                session,
                refusal,
                ..
            } = &card.ask
            else {
                panic!("another card: {card:?}");
            };
            assert_eq!(title, "Fix the login");
            assert_eq!((session, refusal), (&came.session, &came.refusal));
            let CardState::Answered { answer, .. } = &card.state else {
                panic!("not answered: {card:?}");
            };
            let is_started = came.is_started;
            assert_eq!(*answer, CardAnswer::SubSession { is_started });
        }
    }
}

/// The turn was stopped, or the program is gone: nobody waits for an answer any more.
#[test]
fn it_goes_with_its_turn() {
    for (is_stopped, starts) in [(true, false), (true, true), (false, false), (false, true)] {
        let mut lab = asking();
        if starts {
            is_being_started(&mut lab);
        }
        if is_stopped {
            lab.talk.stop().expect("a stop");
            lab.agy.serve(&mut lab.talk);
        } else {
            lab = lab.taken_up();
        }
        assert_eq!(card(&mut lab).state, CardState::Cancelled);
        assert_eq!(lab.talk.waiting_cards(), [""; 0]);
    }
}

/// The app's own tools ask by themselves where the person is to be asked, whatever the mode. Those
/// of anybody else's servers ask as ever.
#[test]
fn agy_asks_nobody_besides() {
    for (server, tool, cards) in [
        (SERVER, "start_session", 1),
        (SERVER, "send_to_session", 0),
        (SERVER, "list_sessions", 0),
        ("notes", "start_session", 1),
    ] {
        let mut lab = lab_in(Some(PermissionModeId::Plan));
        lab.send("Go on.");
        let args = asks_of(server, tool);
        lab.agy.calls_tool(&mut lab.talk, &args);
        lab.talk.asks_for("ask-1", START, "call_mcp_tool", &args);
        assert_eq!(lab.talk.waiting_cards().len(), cards, "{server} {tool}");
        let answer = lab.talk.answered("ask-1");
        let is_allowed = answer.is_some_and(|answer| answer["outcome"]["optionId"] == "allow");
        assert_eq!(is_allowed, server == SERVER, "{server} {tool}");
    }
}

/// Where nobody is asked for anything else, a start is still a card that waits.
#[test]
fn a_mode_that_asks_nobody_does_not_say_yes_to_it() {
    let mut lab = lab_in(Some(PermissionModeId::Bypass));
    lab.send("Split it off.");
    let args = asks_of(SERVER, "start_session");
    lab.agy.calls_tool(&mut lab.talk, &args);
    assert_eq!(card(&mut lab).state, CardState::Pending);
}

/// Each start's title, whether one began, and why not.
fn starts_of(talk: &mut Talk) -> Vec<(String, Option<bool>, Option<SubSessionRefusal>)> {
    let items = talk.everything().into_iter();
    let cards = items.filter_map(|item| match item.body {
        ItemBody::Card(card) => Some(*card),
        _ => None,
    });
    let starts = cards.filter_map(|card| {
        let CardAsk::SubSession { title, refusal, .. } = card.ask else {
            return None;
        };
        let is_started = match card.state {
            CardState::Answered {
                answer: CardAnswer::SubSession { is_started },
                ..
            } => Some(is_started),
            _ => None,
        };
        Some((title, is_started, refusal))
    });
    starts.collect()
}

/// What the official one told of such calls while they ran, and once more when it was opened again.
#[test]
fn the_official_one_passes_on_what_came_of_them() {
    let mut talk = Player::new(Sample::read("starts").of("a")).play();
    let expected = [
        ("Yes", true, None),
        ("No", false, Some(SubSessionRefusal::SignedOut)),
        ("One", true, None),
        ("Two", true, None),
    ];
    let expected =
        expected.map(|(title, is_started, why)| (title.to_owned(), Some(is_started), why));
    assert_eq!(starts_of(&mut talk), expected);
    let later = Player::on(Sample::read("starts").of("b"), talk.taken_up());
    assert_eq!(starts_of(&mut later.play()), expected);
}
