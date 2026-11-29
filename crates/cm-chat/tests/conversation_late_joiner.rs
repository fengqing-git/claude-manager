//! A viewer that joins late, at any point of a conversation, with a snapshot and the events
//! after it, sees what a viewer that read the whole log sees; one that comes back with the
//! `seq` it had gets the events it missed and sees the same.

mod support;

use cm_chat_proto::{ChatEvent, ChatOpened, ChatSnapshot, OpenChat, ViewerKind};
use pretty_assertions::assert_eq;
use proptest::prelude::*;
use serde_json::{Value, json};
use support::{
    Harness, Viewer, event, image, permission, text, tool_end, tool_start, turn_end, turn_start,
    user,
};

/// One thing that happens in a conversation, as the bridge or a viewer says it.
#[derive(Debug, Clone)]
enum Step {
    TurnStart,
    Text { block: u8, piece: String },
    Thinking { block: u8, piece: String },
    ToolStart { call: u8, tool: &'static str },
    ToolEnd { call: u8, is_error: bool },
    Permission { card: u8 },
    Answer { card: u8, is_phone: bool },
    Cancel { card: u8, is_aborted: bool },
    TurnEnd { reason: &'static str },
    User { words: String },
    Send { words: String, has_image: bool },
    Filled { refusal: Option<&'static str> },
    Notice,
    Gap,
    Tokens(u16),
    Wait(u32),
}

fn step() -> impl Strategy<Value = Step> {
    let words = "[a-z ]{0,12}";
    prop_oneof![
        Just(Step::TurnStart),
        (0..3u8, words).prop_map(|(block, piece)| Step::Text { block, piece }),
        (0..2u8, words).prop_map(|(block, piece)| Step::Thinking { block, piece }),
        (
            0..6u8,
            prop::sample::select(vec!["Read", "Edit", "Bash", "Agent", "EnterWorktree"])
        )
            .prop_map(|(call, tool)| Step::ToolStart { call, tool }),
        (0..6u8, any::<bool>()).prop_map(|(call, is_error)| Step::ToolEnd { call, is_error }),
        (0..3u8).prop_map(|card| Step::Permission { card }),
        (0..3u8, any::<bool>()).prop_map(|(card, is_phone)| Step::Answer { card, is_phone }),
        (0..3u8, any::<bool>()).prop_map(|(card, is_aborted)| Step::Cancel { card, is_aborted }),
        prop::sample::select(vec!["answer", "aborted", "error"])
            .prop_map(|reason| Step::TurnEnd { reason }),
        words.prop_map(|words| Step::User { words }),
        ("[a-z]{1,8}", any::<bool>())
            .prop_map(|(words, has_image)| Step::Send { words, has_image }),
        prop::option::of(prop::sample::select(vec!["dialog", "draft"]))
            .prop_map(|refusal| Step::Filled { refusal }),
        Just(Step::Notice),
        Just(Step::Gap),
        (0..500u16).prop_map(Step::Tokens),
        (0..25_000u32).prop_map(Step::Wait),
    ]
}

struct Script {
    harness: Harness,
    turn: u32,
    keys: u32,
}

impl Script {
    fn new() -> Self {
        Self {
            harness: Harness::started(),
            turn: 0,
            keys: 0,
        }
    }

    fn turn(&self) -> String {
        format!("t{}", self.turn)
    }

    fn key(&mut self) -> String {
        self.keys += 1;
        format!("k{}", self.keys)
    }

    fn play(&mut self, step: &Step) {
        let turn = format!("t{}", self.turn);
        let line: Option<Value> = match step {
            Step::TurnStart => {
                self.turn += 1;
                Some(turn_start(&self.turn()))
            }
            Step::Text { block, piece } => Some(text(&turn, &block.to_string(), piece)),
            Step::Thinking { block, piece } => Some(event(
                json!({ "kind": "thinking", "turn": turn, "block": format!("th{block}"), "text": piece }),
            )),
            Step::ToolStart { call, tool } => Some(tool_start(
                &format!("c{call}"),
                tool,
                json!({ "file_path": "/w/a.rs", "name": "w" }),
            )),
            Step::ToolEnd { call, is_error } => Some(tool_end(
                &format!("c{call}"),
                json!({ "isError": is_error, "text": "out", "detail": { "kind": "patch", "path": "/w/a.rs", "hunks": [] } }),
            )),
            Step::Permission { card } => Some(permission(&card.to_string())),
            Step::Cancel { card, is_aborted } => Some(if *is_aborted {
                json!({ "type": "permission_cancel", "id": card.to_string(), "reason": "aborted" })
            } else {
                json!({ "type": "permission_cancel", "id": card.to_string() })
            }),
            Step::TurnEnd { reason } => Some(turn_end(&turn, reason)),
            Step::User { words } => Some(user(words)),
            Step::Notice => Some(event(
                json!({ "kind": "notice", "code": "submit_failed", "detail": "x" }),
            )),
            Step::Gap => Some(event(json!({ "kind": "gap", "lost": 2 }))),
            Step::Tokens(output) => Some(event(json!({ "kind": "tokens", "output": output }))),
            Step::Filled { refusal } => {
                let fills = self.harness.sent("fill_prompt");
                fills.last().map(|fill| {
                    event(
                        json!({ "kind": "prompt_filled", "requestId": fill["requestId"],
                        "isFilled": refusal.is_none(), "refusal": refusal }),
                    )
                })
            }
            Step::Answer { .. } | Step::Send { .. } | Step::Wait(_) => None,
        };
        if let Some(line) = line {
            self.harness.line(line);
            return;
        }
        match step {
            Step::Answer { card, is_phone } => {
                let kind = if *is_phone {
                    ViewerKind::Phone
                } else {
                    ViewerKind::Desktop
                };
                let key = self.key();
                let answer = json!({ "kind": "answer", "card": format!("request-{card}"),
                    "answer": { "kind": "permission", "decision": "allow" } });
                self.harness
                    .command_from(kind, &key, answer, Vec::new())
                    .ok();
            }
            Step::Send { words, has_image } => {
                let key = self.key();
                let images = if *has_image {
                    vec![image(&key)]
                } else {
                    Vec::new()
                };
                let ids: Vec<&str> = images.iter().map(|image| image.id.as_str()).collect();
                let action = json!({ "kind": "send", "text": words, "images": ids });
                self.harness
                    .command_from(ViewerKind::Desktop, &key, action, images)
                    .ok();
            }
            Step::Wait(ms) => self.harness.advance(i64::from(*ms)),
            _ => {}
        }
    }

    /// A late joiner's snapshot now, and how many of the log's events it covers.
    fn join(&mut self) -> (ChatSnapshot, usize) {
        let opened = self.open(None);
        let ChatOpened::Snapshot(snapshot) = opened else {
            panic!("not a snapshot");
        };
        (*snapshot, self.harness.events.len())
    }

    fn open(&mut self, after: Option<u64>) -> ChatOpened {
        let request = OpenChat {
            chat: self.harness.conversation.chat().clone(),
            epoch: after.map(|_| self.harness.conversation.log().epoch().to_owned()),
            after,
        };
        let (opened, effects) = self
            .harness
            .conversation
            .open(support::at(self.harness.now), &request);
        self.harness.events.extend(effects.events);
        opened
    }
}

fn replayed(events: &[ChatEvent]) -> Viewer {
    let mut viewer = Viewer::default();
    for event in events {
        viewer.apply(event);
    }
    viewer
}

/// Plays `steps`, and checks every cut point against the whole log.
fn check_every_cut(steps: &[Step]) {
    let mut script = Script::new();
    let mut joins = vec![script.join()];
    for step in steps {
        script.play(step);
        joins.push(script.join());
    }
    let events = script.harness.events.clone();
    let whole = replayed(&events).seen();
    for (cut, (snapshot, covered)) in joins.iter().enumerate() {
        assert_eq!(
            snapshot.next,
            events.get(*covered - 1).map_or(1, |event| event.seq + 1),
            "cut {cut}"
        );
        let mut late = Viewer::from_snapshot(snapshot);
        for event in &events[*covered..] {
            late.apply(event);
        }
        assert_eq!(late.seen(), whole, "cut {cut}");
        // A viewer that read up to here and comes back with its seq.
        let mut back = replayed(&events[..*covered]);
        let seq = snapshot.next - 1;
        if let ChatOpened::Events { events: missed, .. } = script.open(Some(seq)) {
            for event in &missed {
                back.apply(event);
            }
            assert_eq!(back.seen(), whole, "cut {cut}, back from {seq}");
        }
    }
}

#[test]
fn a_late_joiner_sees_what_the_whole_log_says_at_every_cut_of_a_long_conversation() {
    let mut steps = Vec::new();
    for round in 0..12u8 {
        steps.extend([
            Step::User {
                words: format!("round {round}"),
            },
            Step::TurnStart,
            Step::Thinking {
                block: 0,
                piece: "hm".to_owned(),
            },
            Step::Text {
                block: 0,
                piece: "Let ".to_owned(),
            },
            Step::Text {
                block: 0,
                piece: "me".to_owned(),
            },
            Step::ToolStart {
                call: round % 6,
                tool: "Edit",
            },
            Step::Permission { card: round % 3 },
            Step::Send {
                words: "more".to_owned(),
                has_image: round % 4 == 0,
            },
            Step::Answer {
                card: round % 3,
                is_phone: round % 2 == 0,
            },
            Step::Answer {
                card: round % 3,
                is_phone: round % 2 == 1,
            },
            Step::ToolEnd {
                call: round % 6,
                is_error: round % 5 == 0,
            },
            Step::Text {
                block: 1,
                piece: "Done.".to_owned(),
            },
            Step::Tokens(40),
            Step::TurnEnd {
                reason: ["answer", "aborted", "error"][usize::from(round % 3)],
            },
            Step::Filled { refusal: None },
            Step::Wait(150),
        ]);
    }
    check_every_cut(&steps);
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, ..ProptestConfig::default() })]

    #[test]
    fn a_late_joiner_sees_what_the_whole_log_says_at_every_cut(steps in prop::collection::vec(step(), 1..90)) {
        check_every_cut(&steps);
    }
}
