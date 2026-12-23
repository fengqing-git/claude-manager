//! A fork (`--fork-session`) starts under a name the daemon made and takes the session id its
//! plugin's `hello`, or else its first turn, gives it in place: the same log goes on, nothing is
//! `Cleared`, and neither the stand-in nor the session it came from ever names it (`stage2.md`,
//! 服務與執行者).

mod support;

use cm_chat::conversation::{CommandOutcome, CommandRefused, Config, Fact, Input, ViewerCommand};
use cm_chat_proto::{
    Capability, ChatCommand, ChatEventBody, ChatOpened, OpenChat, ViewerKind, parse_request,
};
use pretty_assertions::assert_eq;
use proptest::prelude::*;
use serde_json::{Value, json};
use support::{Harness, NEXT_SESSION, chat_ref, config, event, ready, turn_end, user, viewer_of};

/// What the daemon names a fork until it knows its own id.
const STAND_IN: &str = "55555555-2222-4333-8444-555555555555";
/// The fork's own session, as its plugin says it.
const OWN: &str = "66666666-2222-4333-8444-555555555555";

fn fork() -> Config {
    Config {
        chat: chat_ref(STAND_IN),
        is_fork: true,
        ..config()
    }
}

fn hello_in(session: Option<&str>) -> Value {
    let mut hello = support::hello();
    hello["session"] = json!(session);
    hello
}

fn turn_start_in(turn: &str, session: &str) -> Value {
    event(json!({ "kind": "turn_start", "turn": turn, "session": session }))
}

fn clear() -> Value {
    event(json!({ "kind": "command_output", "name": "clear", "args": "", "text": "" }))
}

/// A `send` addressed to `session`, whatever the conversation is called now.
fn send_to(harness: &mut Harness, session: &str, key: &str) -> CommandOutcome {
    let command: ChatCommand = parse_request(
        &json!({ "chat": chat_ref(session), "key": key,
            "action": { "kind": "send", "text": key } })
        .to_string(),
    )
    .expect("a sound command");
    harness.input(Input::Command(ViewerCommand {
        viewer: viewer_of(ViewerKind::Desktop),
        kind: ViewerKind::Desktop,
        is_persons: true,
        capabilities: [Capability::V1, Capability::DESKTOP].concat(),
        command,
        images: Vec::new(),
        checked: None,
    }));
    harness.replies.pop().expect("a reply")
}

fn has_cleared(harness: &Harness) -> bool {
    harness
        .events
        .iter()
        .chain(harness.cleared.iter().flat_map(|(_, events)| events))
        .any(|event| matches!(event.body, ChatEventBody::Cleared { .. }))
}

#[test]
fn starts_as_any_conversation_does_once_hello_names_it() {
    let lines = vec![
        ready(),
        hello_in(Some(OWN)),
        turn_start_in("t1", OWN),
        user("on my own"),
        turn_end("t1", "answer"),
    ];
    let mut forked = Harness::with(fork());
    forked.lines(lines.clone());
    let mut plain = Harness::with(Config {
        chat: chat_ref(OWN),
        ..config()
    });
    plain.lines(lines);

    assert!(forked.cleared.is_empty(), "no conversation went before it");
    assert!(!has_cleared(&forked));
    assert_eq!(forked.conversation.chat(), &chat_ref(OWN));
    assert_eq!(forked.events, plain.events, "the very same log");
    assert_eq!(
        format!("{:?}", forked.requests),
        format!("{:?}", plain.requests)
    );
    assert_eq!(
        forked.conversation.snapshot(),
        plain.conversation.snapshot()
    );
    assert_eq!(
        forked.conversation.chat_desktop(),
        plain.conversation.chat_desktop()
    );
}

#[test]
fn answers_to_its_stand_in_until_named_and_keeps_what_waited() {
    let mut harness = Harness::with(fork());
    harness.line(ready());
    assert!(send_to(&mut harness, STAND_IN, "k1").is_ok());
    assert!(
        matches!(
            send_to(&mut harness, OWN, "k2"),
            Err(CommandRefused::OtherChat)
        ),
        "not named yet"
    );

    harness.line(hello_in(Some(OWN)));
    assert_eq!(harness.conversation.chat(), &chat_ref(OWN));
    assert!(
        matches!(
            send_to(&mut harness, STAND_IN, "k3"),
            Err(CommandRefused::OtherChat)
        ),
        "the stand-in names nothing once the fork has its own id"
    );
    assert!(send_to(&mut harness, OWN, "k4").is_ok());
    let went_in = harness.sent("fill_prompt").iter().any(|command| {
        command["text"]
            .as_str()
            .is_some_and(|text| text.contains("k1"))
    });
    let waits = harness
        .conversation
        .waiting()
        .iter()
        .any(|message| message.key == "k1");
    assert!(went_in || waits, "what waited before `hello` is not lost");
    assert!(!has_cleared(&harness));
}

#[test]
fn its_first_turn_names_it_when_hello_did_not() {
    let mut harness = Harness::with(fork());
    harness.lines(vec![ready(), hello_in(None)]);
    assert_eq!(harness.conversation.chat(), &chat_ref(STAND_IN));
    harness.lines(vec![turn_start_in("t1", OWN), user("hi")]);
    assert_eq!(harness.conversation.chat(), &chat_ref(OWN));
    assert!(harness.cleared.is_empty() && !has_cleared(&harness));
    assert_eq!(harness.kinds(), ["user"]);
}

#[test]
fn a_viewer_opens_the_same_log_before_and_after_it_was_named() {
    let mut harness = Harness::with(fork());
    harness.line(ready());
    let before = OpenChat {
        chat: chat_ref(STAND_IN),
        epoch: None,
        after: None,
    };
    let (ChatOpened::Snapshot(snapshot), _) = harness.conversation.open(support::at(0), &before)
    else {
        panic!("a snapshot");
    };
    assert_eq!(snapshot.chat, chat_ref(STAND_IN));
    harness.lines(vec![hello_in(Some(OWN)), user("hi")]);
    let after = OpenChat {
        chat: chat_ref(OWN),
        epoch: Some(snapshot.epoch.clone()),
        after: Some(snapshot.next - 1),
    };
    let (ChatOpened::Events { events, .. }, _) = harness.conversation.open(support::at(0), &after)
    else {
        panic!("the events after the snapshot, the epoch going on");
    };
    assert_eq!(events.first().map(|event| event.seq), Some(snapshot.next));
    assert_eq!(harness.conversation.snapshot().chat, chat_ref(OWN));
}

#[test]
fn a_clear_once_named_ends_its_own_session_never_the_stand_in() {
    let mut harness = Harness::with(fork());
    harness.lines(vec![
        ready(),
        hello_in(Some(OWN)),
        turn_start_in("t1", OWN),
        turn_end("t1", "answer"),
        clear(),
        turn_start_in("t2", NEXT_SESSION),
    ]);
    let (ended, events) = harness.cleared.pop().expect("a cleared conversation");
    assert!(harness.cleared.is_empty(), "only the one it named");
    assert_eq!(ended.chat(), &chat_ref(OWN));
    assert_eq!(
        events.last().map(|event| event.body.clone()),
        Some(ChatEventBody::Cleared {
            next: chat_ref(NEXT_SESSION)
        })
    );
    assert_eq!(harness.conversation.chat(), &chat_ref(NEXT_SESSION));
}

#[derive(Debug, Clone)]
enum Step {
    Line(Value),
    Send { to_stand_in: bool },
    Fact(Fact),
    Wait(i64),
}

fn session() -> impl Strategy<Value = Option<&'static str>> {
    prop::option::of(prop::sample::select(vec![OWN, NEXT_SESSION]))
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        1 => Just(Step::Line(ready())),
        2 => session().prop_map(|session| Step::Line(hello_in(session))),
        2 => (0..3u8, session()).prop_map(|(turn, session)| {
            let turn = format!("t{turn}");
            Step::Line(match session {
                Some(session) => turn_start_in(&turn, session),
                None => support::turn_start(&turn),
            })
        }),
        1 => (0..3u8).prop_map(|turn| Step::Line(turn_end(&format!("t{turn}"), "answer"))),
        1 => Just(Step::Line(user("words"))),
        1 => Just(Step::Line(clear())),
        2 => any::<bool>().prop_map(|to_stand_in| Step::Send { to_stand_in }),
        1 => prop_oneof![
            any::<bool>().prop_map(|is_failure| Fact::ProgramExited { is_failure }),
            Just(Fact::BridgeOpened),
            Just(Fact::BridgeExited),
        ]
        .prop_map(Step::Fact),
        1 => prop_oneof![Just(100i64), Just(10_000), Just(200_000)].prop_map(Step::Wait),
    ]
}

#[derive(Debug, PartialEq)]
struct Run {
    events: Vec<cm_chat_proto::ChatEvent>,
    cleared: Vec<(cm_chat_proto::ChatRef, Vec<cm_chat_proto::ChatEvent>)>,
    requests: String,
    replies: Vec<String>,
    chat: cm_chat_proto::ChatRef,
}

fn play(steps: &[Step]) -> Run {
    let mut harness = Harness::with(fork());
    let mut replies = Vec::new();
    for (index, step) in steps.iter().enumerate() {
        match step {
            Step::Line(line) => harness.line(line.clone()),
            Step::Send { to_stand_in } => {
                let session = if *to_stand_in {
                    STAND_IN.to_owned()
                } else {
                    harness.conversation.chat().session.clone()
                };
                let reply = send_to(&mut harness, &session, &format!("k{index}"));
                replies.push(format!("{reply:?}"));
            }
            Step::Fact(fact) => harness.fact(fact.clone()),
            Step::Wait(ms) => harness.advance(*ms),
        }
    }
    Run {
        events: harness.events.clone(),
        cleared: harness
            .cleared
            .iter()
            .map(|(ended, events)| (ended.chat().clone(), events.clone()))
            .collect(),
        requests: format!("{:?}", harness.requests),
        replies,
        chat: harness.conversation.chat().clone(),
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    #[test]
    fn a_fork_never_panics_plays_the_same_twice_and_never_ends_its_stand_in(
        steps in prop::collection::vec(step(), 1..40)
    ) {
        let first = play(&steps);
        let second = play(&steps);
        prop_assert_eq!(&first, &second);
        for (ended, events) in &first.cleared {
            prop_assert_ne!(ended.session.as_str(), STAND_IN);
            for event in events {
                if let ChatEventBody::Cleared { next } = &event.body {
                    prop_assert_ne!(next.session.as_str(), STAND_IN);
                }
            }
        }
    }
}
