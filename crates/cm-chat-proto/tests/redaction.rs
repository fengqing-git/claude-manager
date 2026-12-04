//! What a viewer without `terminal` (a phone) is not given of the shared types: the desktop's
//! own parts of items, taken out of everything it is sent, and the pieces of thinking as they
//! stream. A permission card keeps what it asks to approve; the desktop is given everything.

mod common;

use cm_chat_proto::{
    Capability, Card, CardAsk, CardState, ChatEvent, ChatEventBody, ChatItem, ChatOpened,
    ChatSnapshot, ItemBody, StreamRedaction, TaskEnd, ToolCall, ToolCategory, ToolDetail,
    ToolState,
};
use common::{at, chat_json};
use serde_json::json;

fn item(id: &str, body: ItemBody) -> ChatItem {
    ChatItem {
        id: id.to_owned(),
        order: 1,
        at: at(),
        fallback: Some("plain".to_owned()),
        body,
    }
}

fn tool() -> ItemBody {
    ItemBody::Tool(Box::new(ToolCall {
        call: "toolu_1".to_owned(),
        name: "Bash".to_owned(),
        category: ToolCategory::Command,
        group: "g1".to_owned(),
        target: Some("cat secrets.txt".to_owned()),
        state: ToolState::Done,
        is_blocked: false,
        file_change: None,
        input: Some(json!({ "command": "cat secrets.txt" })),
        output: Some("the file".to_owned()),
        output_total: Some(9000),
        detail: Some(ToolDetail::Bash {
            stdout: "the file".to_owned(),
            stderr: String::new(),
            is_interrupted: false,
            note: String::new(),
            cut_chars: 0,
        }),
        ended_at: Some(at()),
        crew: None,
    }))
}

fn thinking(text: &str, is_streaming: bool) -> ItemBody {
    ItemBody::Thinking {
        text: text.to_owned(),
        text_total: Some(70_000),
        is_streaming,
        ended_at: (!is_streaming).then(at),
    }
}

fn assistant(text: &str, is_streaming: bool) -> ItemBody {
    ItemBody::Assistant {
        text: text.to_owned(),
        text_total: None,
        is_streaming,
    }
}

fn card(ask: CardAsk) -> ItemBody {
    ItemBody::Card(Box::new(Card {
        ask,
        state: CardState::Pending,
    }))
}

fn permission() -> CardAsk {
    CardAsk::Permission {
        tool: "Bash".to_owned(),
        subject: "rm -rf build".to_owned(),
        description: None,
        options: Vec::new(),
        detail: Some("rm -rf build\n# and then".to_owned()),
        detail_total: None,
    }
}

fn phone() -> &'static [Capability] {
    Capability::V1
}

fn desktop() -> Vec<Capability> {
    [Capability::V1, Capability::DESKTOP].concat()
}

#[test]
fn a_phone_gets_no_tool_input_output_or_detail_and_no_thinking() {
    let mut call = item("c1", tool());
    call.redact_for(phone());
    let ItemBody::Tool(call) = &call.body else {
        panic!("still a tool call");
    };
    assert_eq!(
        (&call.input, &call.output, call.output_total, &call.detail),
        (&None, &None, None, &None)
    );
    assert_eq!(
        call.target.as_deref(),
        Some("cat secrets.txt"),
        "its summary stays"
    );
    assert_eq!(call.state, ToolState::Done);
    assert!(call.ended_at.is_some());

    let mut thought = item("t1", thinking("secret plan", false));
    thought.redact_for(phone());
    assert_eq!(
        thought.body,
        ItemBody::Thinking {
            text: String::new(),
            text_total: None,
            is_streaming: false,
            ended_at: Some(at()),
        }
    );
    assert_eq!(thought.fallback, None, "nor its plain text");
}

#[test]
fn a_phone_gets_no_command_output_task_summary_or_sub_session_prompt() {
    let mut command = item(
        "x1",
        ItemBody::Command {
            name: "cost".to_owned(),
            text: "Total cost: $1.20".to_owned(),
        },
    );
    command.redact_for(phone());
    assert_eq!(
        command.body,
        ItemBody::Command {
            name: "cost".to_owned(),
            text: String::new(),
        }
    );
    let mut task = item(
        "r1",
        ItemBody::TaskResult {
            task: "b1".to_owned(),
            title: "tests".to_owned(),
            state: TaskEnd::Done,
            summary: "all 40 passed in src/".to_owned(),
        },
    );
    task.redact_for(phone());
    assert!(
        matches!(&task.body, ItemBody::TaskResult { summary, title, .. }
        if summary.is_empty() && title == "tests")
    );
    let mut sub = item(
        "s1",
        card(CardAsk::SubSession {
            title: "Fix the login".to_owned(),
            prompt: "Read auth.rs and …".to_owned(),
        }),
    );
    sub.redact_for(phone());
    let ItemBody::Card(sub) = &sub.body else {
        panic!("a card");
    };
    assert_eq!(
        sub.ask,
        CardAsk::SubSession {
            title: "Fix the login".to_owned(),
            prompt: String::new(),
        }
    );
}

#[test]
fn a_phone_keeps_what_it_is_asked_to_approve_and_the_words() {
    for body in [
        card(permission()),
        assistant("Done.", false),
        ItemBody::User {
            text: "go".to_owned(),
            text_total: None,
            images: Vec::new(),
            from_queue: false,
            is_automatic: false,
            reference: None,
        },
    ] {
        let mut kept = item("k", body.clone());
        kept.redact_for(phone());
        assert_eq!(kept.body, body);
        assert_eq!(kept.fallback.as_deref(), Some("plain"));
        assert!(kept.body.is_text_for(phone()), "{body:?}");
    }
    assert!(!tool().is_text_for(phone()));
    assert!(!thinking("t", false).is_text_for(phone()));
    assert!(tool().is_text_for(&desktop()));
    assert!(thinking("t", false).is_text_for(&desktop()));
}

#[test]
fn the_desktop_is_given_everything() {
    for body in [tool(), thinking("hmm", true), card(permission())] {
        let mut kept = item("k", body.clone());
        kept.redact_for(&desktop());
        assert_eq!(kept.body, body);
    }
    let mut stream = StreamRedaction::new(&desktop());
    let mut piece = event(
        2,
        ChatEventBody::TextAppended {
            id: "t1".to_owned(),
            text: "more".to_owned(),
        },
    );
    let before = piece.clone();
    stream.event(&mut piece);
    assert_eq!(piece, before);
}

fn event(seq: u64, body: ChatEventBody) -> ChatEvent {
    ChatEvent {
        seq,
        at: at(),
        body,
    }
}

fn piece(seq: u64, id: &str) -> ChatEvent {
    event(
        seq,
        ChatEventBody::TextAppended {
            id: id.to_owned(),
            text: "words".to_owned(),
        },
    )
}

fn text_of(event: &ChatEvent) -> &str {
    match &event.body {
        ChatEventBody::TextAppended { text, .. } => text,
        _ => panic!("a piece"),
    }
}

#[test]
fn streamed_thinking_goes_blank_and_keeps_its_seq() {
    let mut stream = StreamRedaction::new(phone());
    let mut events = vec![
        event(
            1,
            ChatEventBody::ItemAdded {
                item: item("t1", thinking("I should", true)),
            },
        ),
        piece(2, "t1"),
        event(
            3,
            ChatEventBody::ItemAdded {
                item: item("a1", assistant("Hi", true)),
            },
        ),
        piece(4, "a1"),
        piece(5, "elsewhere"),
        event(
            6,
            ChatEventBody::ItemChanged {
                item: item("a1", assistant("Hi words", false)),
            },
        ),
        piece(7, "a1"),
    ];
    stream.events(&mut events);
    let seqs: Vec<u64> = events.iter().map(|event| event.seq).collect();
    assert_eq!(seqs, [1, 2, 3, 4, 5, 6, 7], "nothing goes missing");
    assert_eq!(text_of(&events[1]), "", "thinking");
    assert_eq!(text_of(&events[3]), "words", "Claude's words");
    assert_eq!(text_of(&events[4]), "", "an item it was not shown");
    assert_eq!(text_of(&events[6]), "", "a block that is over");
    let ChatEventBody::ItemAdded { item } = &events[0].body else {
        panic!("an item");
    };
    assert!(matches!(&item.body, ItemBody::Thinking { text, .. } if text.is_empty()));
}

#[test]
fn a_snapshot_says_which_items_stream_words() {
    let snapshot: ChatSnapshot = serde_json::from_value(json!({
        "chat": chat_json(), "epoch": "e", "next": 9, "title": "", "cwd": "/w",
        "status": { "state": "replying" },
        "items": [
            serde_json::to_value(item("t1", thinking("so", true))).expect("an item"),
            serde_json::to_value(item("a1", assistant("He", true))).expect("an item"),
        ],
    }))
    .expect("a snapshot");
    let mut stream = StreamRedaction::new(phone());
    let mut opened = ChatOpened::Snapshot(Box::new(snapshot));
    stream.opened(&mut opened);
    let ChatOpened::Snapshot(snapshot) = &opened else {
        panic!("a snapshot");
    };
    assert!(matches!(&snapshot.items[0].body, ItemBody::Thinking { text, .. } if text.is_empty()));
    let mut pieces = vec![piece(9, "a1"), piece(10, "t1")];
    stream.events(&mut pieces);
    assert_eq!(text_of(&pieces[0]), "words");
    assert_eq!(text_of(&pieces[1]), "");
}
