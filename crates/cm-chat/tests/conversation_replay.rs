//! Any sequence of inputs, the desktop's commands, every kind of screen reading and the
//! service's own calls among them, never panics the conversation; and the same sequence played
//! into a new conversation gives the very same events, requests, answers and desktop state.

mod support;

use cm_chat::conversation::{
    DialogOption, Fact, Input, Observation, TerminalDialog, UltracodeOutcome, WaitingMessage,
};
use cm_chat_proto::{ModelChoice, PermissionModeId, ViewerKind, ViewerRef};
use proptest::prelude::*;
use serde_json::{Map, Value, json};
use support::{Harness, image};

#[derive(Debug, Clone)]
enum Step {
    Line(Value),
    Command { action: Value, is_phone: bool },
    Desktop(Value),
    Screen(Observation),
    Models(Vec<ModelChoice>),
    Fact(Fact),
    Wait(u32),
    Restore(String),
    DropTexts,
    Seen,
    SeenNow,
}

fn kinds() -> impl Strategy<Value = String> {
    prop::sample::select(vec![
        "ultracode",
        "fast",
        "output_style",
        "task_stop",
        "company_announcements",
        "attention",
        "turn_start",
        "turn_end",
        "text",
        "thinking",
        "tool_start",
        "tool_end",
        "user",
        "user_ref",
        "command_output",
        "suggestion",
        "plan",
        "usage",
        "mcp",
        "modes",
        "gap",
        "task_output",
        "tasks_inflight",
        "prompt_filled",
        "model",
        "effort",
        "agent_start",
        "agent_end",
    ])
    .prop_map(str::to_owned)
}

fn leaf() -> impl Strategy<Value = Value> {
    prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::Bool),
        (0..50u32).prop_map(Value::from),
        prop::sample::select(vec![
            "t1",
            "b",
            "bash_7",
            "0",
            "ultracode on",
            "clear",
            "effort",
            "Fast mode ON",
            "Ultracode on (this session only)",
            "Concise",
            "tx-1",
            "tf-2",
            "ts-3",
            "tx-4",
            "00000000-0000-4000-8000-000000000001",
            "answer",
            "aborted",
            "connected",
        ])
        .prop_map(|text| Value::String(text.to_owned())),
    ]
}

fn fields() -> impl Strategy<Value = Map<String, Value>> {
    let names = prop::sample::select(vec![
        "turn",
        "block",
        "text",
        "id",
        "tool",
        "requestId",
        "isOn",
        "setting",
        "current",
        "name",
        "ok",
        "task",
        "texts",
        "reason",
        "message",
        "ref",
        "args",
        "isError",
        "agent",
        "session",
        "detail",
        "lost",
        "isFilled",
        "level",
        "model",
        "isFromOrganization",
        "servers",
    ]);
    prop::collection::vec((names, leaf()), 0..7).prop_map(|pairs| {
        pairs
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value))
            .collect()
    })
}

fn bridge_line() -> impl Strategy<Value = Value> {
    prop_oneof![
        4 => (kinds(), fields()).prop_map(|(kind, mut fields)| {
            fields.insert("kind".to_owned(), Value::String(kind));
            json!({ "type": "event", "event": fields })
        }),
        1 => (0..3u8).prop_map(|card| json!({ "type": "permission", "id": card.to_string(), "kind": "permission", "tool": "Bash", "input": {} })),
        1 => (0..3u8, prop::sample::select(vec!["allow", "deny", "terminal", "allow_session"]))
            .prop_map(|(card, decision)| json!({ "type": "answered", "id": card.to_string(), "decision": decision })),
        1 => Just(json!({ "type": "permission_cancel", "id": "1", "reason": "aborted" })),
        1 => Just(json!({ "type": "permission", "id": "q", "kind": "question", "tool": "AskUserQuestion",
            "input": { "questions": [{ "question": "Which?", "options": [{ "label": "A" }, { "label": "B" }] }] } })),
        1 => prop::sample::select(vec![
            r#"{"kind":"question","answers":[{"labels":["A"]}]}"#,
            r#"{"kind":"question","answers":[],"isSkipped":true}"#,
            r#"{"kind":"permission","decision":"allow","option":0}"#,
            "Yes, and remember",
        ])
        .prop_map(|label| json!({ "type": "answered", "id": "q", "decision": "allow", "label": label })),
        1 => Just(json!({ "type": "event", "event": { "kind": "user_ref", "ref": "00000000-0000-4000-8000-000000000001", "text": "" } })),
        1 => Just(support::hello()),
        1 => Just(json!({ "type": "image_saved", "id": "p", "path": "/cache/p.png" })),
        1 => Just(json!({ "type": "event", "event": { "kind": "tool_end", "id": "b", "isError": false, "text": "", "agent": null, "task": { "id": "bash_7", "name": "make" }, "worktree": null } })),
        1 => Just(json!({ "type": "event", "event": { "kind": "tool_start", "id": "b", "tool": "Bash", "input": { "command": "make", "run_in_background": true }, "agent": null } })),
    ]
}

fn command() -> impl Strategy<Value = Value> {
    prop_oneof![
        "[a-z /]{0,8}".prop_map(|text| json!({ "kind": "send", "text": text })),
        Just(json!({ "kind": "send", "text": "photo", "images": ["p"] })),
        Just(json!({ "kind": "send", "text": "now", "when": "now" })),
        (0..3u8).prop_map(
            |card| json!({ "kind": "answer", "card": format!("request-{card}"),
            "answer": { "kind": "permission", "decision": "allow" } })
        ),
        prop::sample::select(vec!["bypass", "plan", "default", "auto"])
            .prop_map(|mode| json!({ "kind": "setMode", "mode": mode, "confirmDangerous": true })),
        Just(json!({ "kind": "setModel", "model": "opus" })),
        Just(json!({ "kind": "setEffort", "level": "low" })),
        Just(json!({ "kind": "stop" })),
        Just(json!({ "kind": "answer", "card": "request-q",
            "answer": { "kind": "question", "answers": [], "isSkipped": true } })),
        (0..4u8, any::<bool>()).prop_map(|(entry, is_back)| json!({ "kind": "unqueue",
            "entry": format!("queued-{entry}"), "isBackToBox": is_back })),
    ]
}

fn desktop() -> impl Strategy<Value = Value> {
    prop_oneof![
        any::<bool>().prop_map(|is_on| json!({ "kind": "setUltracode", "isOn": is_on })),
        any::<bool>().prop_map(|is_on| json!({ "kind": "setFast", "isOn": is_on })),
        prop::sample::select(vec!["Concise", "default"])
            .prop_map(|name| json!({ "kind": "setOutputStyle", "name": name })),
        prop::sample::select(vec!["b", "nothing"])
            .prop_map(|task| json!({ "kind": "stopTask", "task": task })),
        Just(json!({ "kind": "refresh", "what": "usage" })),
    ]
}

fn observation() -> impl Strategy<Value = Observation> {
    let dialog = TerminalDialog {
        title: "Change effort level?".to_owned(),
        options: vec![DialogOption {
            number: 1,
            text: "Yes, switch to low".to_owned(),
        }],
    };
    prop_oneof![
        prop::option::of(prop::sample::select(vec![
            PermissionModeId::Default,
            PermissionModeId::Plan,
            PermissionModeId::AcceptEdits,
        ]))
        .prop_map(Observation::Mode),
        prop::option::of(Just(dialog)).prop_map(Observation::Dialog),
        (0..3u32).prop_map(Observation::ImageMarkers),
        any::<bool>().prop_map(Observation::Fast),
        Just(Observation::FastRefused(
            "Fast mode requires credits.".to_owned()
        )),
        prop_oneof![
            Just(UltracodeOutcome::On),
            Just(UltracodeOutcome::Off),
            Just(UltracodeOutcome::Refused("No.".to_owned())),
        ]
        .prop_map(Observation::Ultracode),
    ]
}

fn models() -> impl Strategy<Value = Vec<ModelChoice>> {
    let row = (
        "[a-z]{0,5}",
        prop::option::of(prop::collection::vec("low|high|ultra", 0..3)),
    );
    let row = row.prop_map(|(id, efforts)| ModelChoice {
        label: id.clone(),
        model: Some(format!("claude-{id}-5")),
        id,
        efforts,
        ..ModelChoice::default()
    });
    prop::collection::vec(row, 0..3)
}

fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        8 => bridge_line().prop_map(Step::Line),
        3 => (command(), any::<bool>()).prop_map(|(action, is_phone)| Step::Command { action, is_phone }),
        3 => desktop().prop_map(Step::Desktop),
        3 => observation().prop_map(Step::Screen),
        1 => models().prop_map(Step::Models),
        1 => prop_oneof![
            any::<bool>().prop_map(|is_failure| Fact::ProgramExited { is_failure }),
            Just(Fact::Title("t".to_owned())),
            Just(Fact::BridgeOpened),
            Just(Fact::StartedInWorktree {
                change: cm_chat_proto::WorktreeChange::Created,
                name: "w".to_owned(),
                branch: None,
                base: Some(cm_chat_proto::desktop::DesktopWorktreeBase::Fresh),
                default_branch: Some("main".to_owned()),
            }),
        ]
        .prop_map(Step::Fact),
        2 => prop_oneof![Just(100u32), Just(3_000), Just(10_000), Just(130_000)].prop_map(Step::Wait),
        1 => "[a-z/]{0,6}".prop_map(Step::Restore),
        1 => Just(Step::DropTexts),
        1 => Just(Step::Seen),
        1 => Just(Step::SeenNow),
    ]
}

/// What a run gives, in a form two runs compare by.
#[derive(Debug, PartialEq)]
struct Run {
    events: Vec<cm_chat_proto::ChatEvent>,
    requests: String,
    replies: Vec<String>,
    desktop: cm_chat_proto::desktop::ChatDesktop,
    bytes: usize,
}

fn play(steps: &[Step]) -> Run {
    let mut harness = Harness::started();
    let mut replies = Vec::new();
    for (index, step) in steps.iter().enumerate() {
        let key = format!("k{index}");
        match step {
            Step::Line(line) => {
                if let Ok(input) = Input::bridge_line(harness.line + 1, &line.to_string()) {
                    harness.line += 1;
                    harness.input(input);
                }
            }
            Step::Command { action, is_phone } => {
                let kind = if *is_phone {
                    ViewerKind::Phone
                } else {
                    ViewerKind::Desktop
                };
                let images = if action["images"].is_array() {
                    vec![image("p")]
                } else {
                    Vec::new()
                };
                let chat = harness.conversation.chat().clone();
                let parsed = cm_chat_proto::parse_request::<cm_chat_proto::ChatCommand>(
                    &json!({ "chat": chat, "key": key, "action": action }).to_string(),
                );
                if parsed.is_ok() {
                    let viewer = ViewerRef {
                        id: format!("{kind:?}"),
                        name: None,
                    };
                    replies.push(format!(
                        "{:?}",
                        harness.command_by(viewer, kind, &key, action.clone(), images)
                    ));
                }
            }
            Step::Desktop(action) => {
                replies.push(format!(
                    "{:?}",
                    harness.desktop_command(&key, action.clone())
                ));
            }
            Step::Screen(observation) => harness.screen(observation.clone()),
            Step::Models(models) => {
                harness.input(Input::Models(models.clone()));
            }
            Step::Fact(fact) => harness.fact(fact.clone()),
            Step::Wait(ms) => harness.advance(i64::from(*ms)),
            Step::Restore(text) => {
                let waiting = vec![WaitingMessage {
                    key: key.clone(),
                    text: text.clone(),
                    images: Vec::new(),
                    is_held: text.len() % 2 == 1,
                }];
                let effects =
                    harness
                        .conversation
                        .restore(support::at(harness.now), waiting, None, true);
                harness.events.extend(effects.events);
            }
            Step::DropTexts => {
                harness.conversation.drop_full_texts();
            }
            Step::Seen => harness.conversation.mark_seen(),
            Step::SeenNow => {
                let effects = harness.conversation.seen(support::at(harness.now));
                harness.events.extend(effects.events);
            }
        }
        let conversation = &harness.conversation;
        let _ = (
            conversation.screen_interest(),
            conversation.history_boundary(),
            conversation.desktop_revision(),
            conversation.snapshot(),
            conversation.waiting(),
            conversation.stopping_tasks(),
            conversation.chat_desktop(),
            conversation.is_clearing(),
        );
        assert!(conversation.approx_bytes() > 0);
    }
    Run {
        events: harness.events.clone(),
        requests: format!("{:?}", harness.requests),
        replies,
        desktop: harness.conversation.chat_desktop(),
        bytes: harness.conversation.approx_bytes(),
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 96, ..ProptestConfig::default() })]

    #[test]
    fn never_panics_and_plays_the_same_twice(steps in prop::collection::vec(step(), 1..70)) {
        let first = play(&steps);
        let second = play(&steps);
        prop_assert_eq!(first, second);
    }
}

#[test]
fn plays_a_long_mixed_conversation_the_same_twice() {
    let mut steps = Vec::new();
    for round in 0..20u32 {
        steps.extend([
            Step::Line(support::user(&format!("round {round}"))),
            Step::Line(support::turn_start(&format!("t{round}"))),
            Step::Line(support::text(&format!("t{round}"), "0", "words")),
            Step::Desktop(json!({ "kind": "setUltracode", "isOn": round % 2 == 0 })),
            Step::Desktop(json!({ "kind": "setFast", "isOn": true })),
            Step::Screen(Observation::Fast(true)),
            Step::Line(json!({ "type": "event", "event": { "kind": "ultracode", "isOn": round % 2 == 0, "text": "" } })),
            Step::Screen(Observation::Ultracode(UltracodeOutcome::On)),
            Step::Command { action: json!({ "kind": "send", "text": "more" }), is_phone: round % 3 == 0 },
            Step::Line(support::turn_end(&format!("t{round}"), "answer")),
            Step::Wait(3_000),
        ]);
    }
    assert_eq!(play(&steps), play(&steps));
}
