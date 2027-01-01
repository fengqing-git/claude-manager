//! Plays a recording to the engine: what the recorded client did the person does here, and what
//! `agy` said to that client it says to the engine, under the engine's numbers. The engine tells
//! it more than that client did, modes above all: that it takes.

use std::collections::BTreeMap;

use cm_chat::agy::{AgyConfig, AgyFact, AgyStart};
use cm_chat_proto::{CardAsk, ItemBody};
use serde_json::{Value, json};

use super::sample::{Line, Sample};
use super::{Talk, config, image};

pub struct Player {
    pub talk: Talk,
    /// The engine's number for each of the recorded client's.
    numbers: BTreeMap<u64, Value>,
    /// What the engine asked and the recording has no word of yet.
    asked: Vec<(String, Value)>,
    lines: std::vec::IntoIter<Line>,
}

/// As the recorded client opened its conversation.
fn start_of(lines: &[Line]) -> AgyStart {
    let named = |line: &Line| {
        line.message["params"]["sessionId"]
            .as_str()
            .map(str::to_owned)
    };
    let mut ours = lines.iter().filter(|line| line.is_ours);
    let opening = ours.find(|line| {
        let method = line.message["method"].as_str().unwrap_or_default();
        ["session/new", "session/load"].contains(&method)
    });
    match opening.and_then(named) {
        Some(session) => AgyStart::Resume { session },
        None => AgyStart::New,
    }
}

/// What says yes to a plan.
const YES: &str = "I approve the plan. Implement it.";

impl Player {
    pub fn new(sample: Sample) -> Self {
        let config = config(start_of(&sample.0));
        Self::with(sample, config)
    }

    pub fn with(sample: Sample, config: AgyConfig) -> Self {
        Self::on(sample, Talk::new(config))
    }

    pub fn on(sample: Sample, mut talk: Talk) -> Self {
        talk.take_sent();
        talk.fact(AgyFact::RelayOpened);
        let mut player = Self {
            talk,
            numbers: BTreeMap::new(),
            asked: Vec::new(),
            lines: sample.0.into_iter(),
        };
        player.gather();
        player
    }

    /// Takes in what the engine asked; `agy` takes any setting that the recording has none of.
    fn gather(&mut self) {
        for line in self.talk.take_sent() {
            let method = line["method"].as_str().unwrap_or_default().to_owned();
            if ["session/set_mode", "session/set_config_option"].contains(&method.as_str()) {
                self.talk.answer(&line["id"], json!({}));
                self.gather();
            } else {
                self.asked.push((method, line));
            }
        }
    }

    /// The engine's own next `method`.
    fn next_asked(&mut self, method: &str) -> Value {
        self.gather();
        let at = self.asked.iter().position(|(one, _)| one == method);
        let at = at.unwrap_or_else(|| panic!("no {method} was sent, but {:?}", self.asked));
        self.asked.remove(at).1
    }

    /// Goes on for one line; false behind the last.
    pub fn step(&mut self) -> bool {
        let Some(Line {
            is_ours, message, ..
        }) = self.lines.next()
        else {
            return false;
        };
        self.talk.now += 5;
        if is_ours {
            self.do_as(&message);
        } else {
            self.hear(message);
        }
        self.gather();
        true
    }

    pub fn play(mut self) -> Talk {
        while self.step() {}
        self.talk
    }

    /// The same, with nothing said for a while before each line that `is_late`.
    pub fn play_with_waits(mut self, is_late: impl Fn(&Line) -> bool) -> Talk {
        while let Some(line) = self.lines.as_slice().first() {
            if is_late(line) {
                self.talk.advance(2_000);
            }
            self.step();
        }
        self.talk.advance(2_000);
        self.talk
    }

    /// Up to and with the recorded client's first message that `is_it`.
    pub fn play_to(&mut self, is_it: impl Fn(&Line) -> bool) {
        while let Some(line) = self.lines.as_slice().first() {
            let is_there = is_it(line);
            self.step();
            if is_there {
                return;
            }
        }
        panic!("the recording has no such line");
    }

    fn hear(&mut self, mut message: Value) {
        if message.get("method").is_none() {
            let number = message["id"].as_u64();
            let Some(own) = number.and_then(|number| self.numbers.get(&number)) else {
                return;
            };
            message["id"] = own.clone();
        }
        self.talk.feed(message);
    }

    fn do_as(&mut self, message: &Value) {
        let Some(method) = message["method"].as_str() else {
            self.answer(&message["result"]);
            return;
        };
        match method {
            "session/cancel" => {
                self.talk.stop().expect("a stop");
                self.next_asked(method);
                return;
            }
            "session/prompt" => self.say(message),
            "session/set_mode" => {
                let mode = match message["params"]["modeId"].as_str() {
                    Some("accept-edits") => "acceptEdits",
                    Some("plan") => "plan",
                    _ => "default",
                };
                self.talk.set_mode(mode).expect("a mode");
                return;
            }
            "initialize" | "session/new" | "session/load" => {}
            _ => return,
        }
        let own = self.next_asked(method);
        if method == "session/prompt" {
            assert_eq!(own["params"]["prompt"], message["params"]["prompt"]);
        }
        let number = message["id"].as_u64().expect("a number");
        self.numbers.insert(number, own["id"].clone());
    }

    fn say(&mut self, message: &Value) {
        let blocks = message["params"]["prompt"].as_array().expect("blocks");
        let words = blocks[0]["text"].as_str().unwrap_or_default();
        let images = blocks.iter().filter(|block| block["type"] == "image");
        let images: Vec<_> = (0..images.count())
            .map(|index| image(&format!("img-{}-{index}", message["id"])))
            .collect();
        if words == YES && self.talk.asked_plan().is_some() {
            let yes = json!({ "kind": "approve", "then": "acceptEdits" });
            self.talk.answers_plan(yes).expect("a yes");
            return;
        }
        // Nobody writes the character that keeps a command from being one, and only what comes from
        // another conversation has it before its first word.
        let said = words.replace('\u{200b}', "");
        let is_others = said.starts_with('/') && !words.starts_with('/');
        let by = if is_others {
            "sub-session-brief"
        } else {
            "played"
        };
        let key = format!("{by}-{}", message["id"]);
        // What the app says by itself waits while a plan asks.
        let is_persons = said.starts_with('/') || self.talk.asked_plan().is_some();
        let outcome = if is_persons {
            self.talk.send_as(&key, &said, images)
        } else {
            self.talk.next_step(&key, &said, images)
        };
        outcome.expect("the message is taken");
    }

    /// The person answers the card as the recorded client did.
    fn answer(&mut self, result: &Value) {
        // Of a start `agy` asks nobody: that card is the app's to answer.
        let items = self.talk.items();
        let is_start = |id: &String| {
            items.iter().any(|item| match &item.body {
                ItemBody::Card(card) => {
                    item.id == *id && matches!(card.ask, CardAsk::SubSession { .. })
                }
                _ => false,
            })
        };
        let mut cards = self.talk.waiting_cards().into_iter();
        let Some(card) = cards.find(|id| !is_start(id)) else {
            return;
        };
        if let Some(questions) = self.talk.asked_questions() {
            self.answer_form(questions.len(), result);
            return;
        }
        let decision = match result["outcome"]["optionId"].as_str() {
            Some("allow") => "allow",
            Some("deny") => "deny",
            _ => return,
        };
        let answer = json!({ "kind": "permission", "decision": decision });
        self.talk.answer_card(&card, answer).expect("an answer");
    }

    /// A form is filled in as it was then; one that was let go of as its turn was stopped the
    /// engine lets go of by itself.
    fn answer_form(&mut self, count: usize, result: &Value) {
        let content = &result["content"];
        let place = |value: &Value| {
            let value: usize = value.as_str().expect("a value").parse().expect("a number");
            value - 1
        };
        let given: Vec<(Vec<usize>, &str)> = (1..=count)
            .map(|number| {
                let picked = match &content[format!("q{number}")] {
                    Value::Array(values) => values.iter().map(place).collect(),
                    Value::Null => Vec::new(),
                    value => vec![place(value)],
                };
                let other = content[format!("q{number}_other")].as_str();
                (picked, other.unwrap_or_default())
            })
            .collect();
        let given: Vec<(&[usize], &str)> = given
            .iter()
            .map(|(picked, other)| (picked.as_slice(), *other))
            .collect();
        let outcome = match result["action"].as_str() {
            Some("accept") => self.talk.answers_questions(&given),
            Some("decline") => self.talk.answers_questions(&[]),
            _ => return,
        };
        outcome.expect("answers");
    }
}
